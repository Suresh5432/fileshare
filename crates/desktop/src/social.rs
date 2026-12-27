//! Signing in with a password, friends, groups, chats and profiles: the commands the
//! screens call for them, and following the chats in the background.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use base64::{Engine, prelude::BASE64_STANDARD as BASE64};
use serde_json::{Value, json};
use sharely_ffi::{
    ChatInfo, ChatList, ChatMessage, ChatSettings, GroupMember, Looked, PersonInfo, PersonState,
    SharedGroup, SharelyClient, SharelyError, StickerPicture,
};

use crate::args::{Args, hex};
use crate::commands::CHUNK_SIZE;
use crate::json::list;
use crate::{Desktop, Failure, Reply, json as records};

/// After the server could not be reached.
const RETRY: Duration = Duration::from_secs(10);

fn done(result: Result<(), SharelyError>) -> Reply {
    result?;
    Ok(Value::Null)
}

/// Run a command of this file, or `None` if it is not one.
pub(crate) fn run(app: &Desktop, command: &str, args: &Args) -> Option<Reply> {
    login(&app.client, command, args)
        .or_else(|| people(&app.client, command, args))
        .or_else(|| chat(app, command, args))
        .or_else(|| profile(&app.client, command, args))
}

fn login(client: &SharelyClient, command: &str, args: &Args) -> Option<Reply> {
    let run = || -> Reply {
        let code = args.0["code"].as_str().map(str::to_owned);
        let password = || args.text("password");
        match command {
            "login" => Ok(json!(client.login_info()?.map(|login| json!({
                "username": login.username, "email": login.email,
            })))),
            "send_sign_up_code" => Ok(json!(client.send_sign_up_code(
                args.text("email")?,
                args.text("username")?,
                password()?,
            )?)),
            "sign_up" => Ok(records::account(&client.create_account_with_password(
                args.text("email")?,
                args.text("username")?,
                password()?,
                code,
            )?)),
            "sign_in" => {
                let replace = match &args.0["replace"] {
                    Value::Null => None,
                    _ => Some(args.id("replace")?),
                };
                let account =
                    client.sign_in_with_password(args.text("name")?, password()?, replace)?;
                Ok(records::account(&account))
            }
            "password_devices" => Ok(list(
                client.devices_with_password(args.text("name")?, password()?)?,
                |device| json!({ "id": hex(&device.device_id), "name": device.name }),
            )),
            "send_reset_code" => done(client.send_reset_code(args.text("name")?)),
            "reset_password" => Ok(records::account(&client.reset_password(
                args.text("name")?,
                code.unwrap_or_default(),
                password()?,
            )?)),
            "send_email_code" => Ok(json!(client.send_email_code(args.text("email")?)?)),
            "set_login" => done(client.set_login(
                args.text("email")?,
                args.text("username")?,
                password()?,
                code,
            )),
            "change_email" => done(client.change_email(args.text("email")?, password()?, code)),
            _ => done(client.sign_out(password()?)),
        }
    };
    matches!(
        command,
        "login"
            | "send_sign_up_code"
            | "sign_up"
            | "sign_in"
            | "password_devices"
            | "send_reset_code"
            | "reset_password"
            | "send_email_code"
            | "set_login"
            | "change_email"
            | "sign_out"
    )
    .then(run)
}

fn people(client: &SharelyClient, command: &str, args: &Args) -> Option<Reply> {
    let run = || -> Reply {
        let (user, group) = (|| args.text("user"), || args.text("group"));
        match command {
            "ask_person" => {
                let state =
                    client.ask_person(args.filled("name", "a username or email address")?)?;
                Ok(json!(state_name(state)))
            }
            "accept_person" => done(client.accept_person(user()?)),
            "remove_person" => done(client.remove_person(user()?)),
            "block_person" => done(client.set_blocked(user()?, args.flag("blocked")?)),
            "set_findable" => done(client.set_findable(args.flag("findable")?)),
            "create_shared_group" => Ok(json!(client.create_shared_group(
                args.filled("name", "a name")?,
                users(args)?,
                args.flag("public")?,
                args.flag("adminOnly")?,
            )?)),
            "change_shared_group" => done(client.change_shared_group(
                group()?,
                args.flag("public")?,
                args.flag("adminOnly")?,
            )),
            "invite_to_group" => done(client.invite_to_group(group()?, users(args)?)),
            "join_group" => done(client.join_group(group()?)),
            "leave_group" => {
                let user = args.0["user"].as_str().map(str::to_owned);
                done(client.leave_group(group()?, user))
            }
            "delete_shared_group" => done(client.delete_shared_group(group()?)),
            _ => Ok(list(client.public_groups(args.text("name")?)?, |group| {
                json!({
                    "id": group.group_id,
                    "name": group.name,
                    "admin": group.admin,
                    "members": group.members,
                    "adminOnly": group.admin_only,
                })
            })),
        }
    };
    matches!(
        command,
        "ask_person"
            | "accept_person"
            | "remove_person"
            | "block_person"
            | "set_findable"
            | "create_shared_group"
            | "change_shared_group"
            | "invite_to_group"
            | "join_group"
            | "leave_group"
            | "delete_shared_group"
            | "public_groups"
    )
    .then(run)
}

fn users(args: &Args) -> Result<Vec<String>, Failure> {
    args.0["users"]
        .as_array()
        .and_then(|users| {
            let each = users.iter().map(|user| user.as_str().map(str::to_owned));
            each.collect()
        })
        .ok_or_else(|| Failure::new("Choose who to invite."))
}

fn chat(app: &Desktop, command: &str, args: &Args) -> Option<Reply> {
    let client = &app.client;
    let run = || -> Reply {
        let (key, message) = (|| args.text("chat"), || args.text("message"));
        match command {
            "chats" => Ok(chats_json(&client.chats()?)),
            "messages" => {
                let page = client.chat_messages(key()?, args.0["before"].as_i64())?;
                Ok(json!({ "messages": list(page.messages, message_json), "more": page.more }))
            }
            "send_text" => done(client.send_chat_text(key()?, args.text("text")?)),
            "send_sticker" => {
                let picture = match args.0["picture"].as_str() {
                    Some(text) => Some(picture(text)?),
                    None => None,
                };
                done(client.send_chat_sticker(
                    key()?,
                    StickerPicture {
                        id: args.0["sticker"].as_str().map(str::to_owned),
                        picture,
                        words: args.0["words"].as_str().map(str::to_owned),
                    },
                ))
            }
            "send_chat_file" => {
                let path = crate::commands::source(args)?;
                done(
                    app.transfer_client
                        .send_chat_file(key()?, path, CHUNK_SIZE, None),
                )
            }
            "receive_chat_file" => {
                let (sender, share) = (args.text("sender")?, args.id("share")?);
                app.receive_share(share, &args.text("transfer")?, Some(sender))
            }
            "edit_message" => {
                done(client.edit_chat_message(key()?, message()?, args.text("text")?))
            }
            "delete_message" => {
                done(client.delete_chat_message(message()?, args.flag("everyone")?))
            }
            "react" => {
                let emoji = args.0["emoji"].as_str().map(str::to_owned);
                done(client.react_to_message(key()?, message()?, emoji))
            }
            "clear_chat" => done(client.clear_chat(key()?)),
            "read_chat" => {
                let id = args.0["id"].as_i64().unwrap_or_default();
                done(client.mark_chat_read(key()?, id))
            }
            "set_chat_shown" => {
                done(client.set_chat_shown(args.flag("seen")?, args.flag("online")?))
            }
            "here" => done(client.say_here(args.flag("here")?)),
            "chat_settings" => Ok(settings_json(&client.chat_settings()?)),
            "set_chat_settings" => {
                let mut settings = client.chat_settings()?;
                if let Some(on) = args.0["saveFiles"].as_bool() {
                    settings.save_files = on;
                }
                if let Some(on) = args.0["showWords"].as_bool() {
                    settings.show_words = on;
                }
                if let Some(muted) = args.0["muted"].as_bool() {
                    let key = key()?;
                    settings.muted.retain(|one| *one != key);
                    if muted {
                        settings.muted.push(key);
                    }
                }
                client.set_chat_settings(settings.clone())?;
                Ok(settings_json(&settings))
            }
            "chat_pictures" => Ok(json!({
                "stickers": list(sharely_ffi::stickers(), |one| json!({
                    "id": one.id, "words": one.words, "shows": one.shows,
                    "picture": sharely_ffi::sticker_picture(one.id.clone()).map(|bytes| BASE64.encode(bytes)),
                })),
                "emoji": list(sharely_ffi::chat_emoji(), |one| json!({ "name": one.name, "emoji": one.emoji })),
                "reactions": sharely_ffi::chat_reactions(),
            })),
            "own_stickers" => Ok(list(client.own_stickers()?, sticker_json)),
            "add_own_sticker" => {
                let words = args.0["words"].as_str().map(str::to_owned);
                let made = client.add_own_sticker(picture(&args.text("picture")?)?, words)?;
                Ok(sticker_json(&made))
            }
            _ => done(client.remove_own_sticker(picture(&args.text("picture")?)?)),
        }
    };
    matches!(
        command,
        "chats"
            | "messages"
            | "send_text"
            | "send_sticker"
            | "send_chat_file"
            | "receive_chat_file"
            | "edit_message"
            | "delete_message"
            | "react"
            | "clear_chat"
            | "read_chat"
            | "set_chat_shown"
            | "here"
            | "chat_settings"
            | "set_chat_settings"
            | "chat_pictures"
            | "own_stickers"
            | "add_own_sticker"
            | "remove_own_sticker"
    )
    .then(run)
}

fn profile(client: &SharelyClient, command: &str, args: &Args) -> Option<Reply> {
    let run = || -> Reply {
        match command {
            "profile" => {
                let profile = client.profile()?;
                let totals = |of: &sharely_ffi::ProfileTotals| json!({ "files": of.files, "size": of.size_bytes, "ms": of.duration_ms });
                Ok(json!({
                    "username": profile.username,
                    "email": profile.email,
                    "avatar": profile.avatar,
                    "since": profile.created_at,
                    "sent": totals(&profile.sent),
                    "received": totals(&profile.received),
                }))
            }
            "set_avatar" => {
                let number = args.number("avatar")?;
                done(client.set_avatar(number.and_then(|number| u16::try_from(number).ok())))
            }
            "avatars" => Ok(list(sharely_ffi::avatars(), |one| {
                let picture = sharely_ffi::avatar_picture(one.number);
                json!({ "label": one.label, "picture": picture.map(|bytes| BASE64.encode(bytes)) })
            })),
            _ => done(client.clear_profile_history()),
        }
    };
    matches!(
        command,
        "profile" | "set_avatar" | "avatars" | "clear_totals"
    )
    .then(run)
}

fn picture(text: &str) -> Result<Vec<u8>, Failure> {
    BASE64
        .decode(text)
        .map_err(|_| Failure::new("That picture cannot be read."))
}

fn state_name(state: PersonState) -> &'static str {
    match state {
        PersonState::Friend => "friend",
        PersonState::Asked => "asked",
        PersonState::Asks => "asks",
    }
}

fn person_json(person: &PersonInfo) -> Value {
    json!({
        "user": person.user_id,
        "name": person.name,
        "avatar": person.avatar,
        "state": state_name(person.state),
        "blocked": person.blocked,
    })
}

fn member_json(member: &GroupMember) -> Value {
    json!({
        "user": member.user_id,
        "name": member.name,
        "avatar": member.avatar,
        "accepted": member.accepted,
        "admin": member.is_admin,
        "me": member.is_me,
    })
}

fn group_json(group: &SharedGroup) -> Value {
    json!({
        "id": group.group_id,
        "name": group.name,
        "accepted": group.accepted,
        "admin": group.is_admin,
        "public": group.public,
        "adminOnly": group.admin_only,
        "canWrite": group.can_write,
        "members": list(&group.members, |one| member_json(one)),
    })
}

fn sticker_json(sticker: &StickerPicture) -> Value {
    json!({
        "id": sticker.id,
        "words": sticker.words,
        "picture": sticker.picture.as_ref().map(|bytes| BASE64.encode(bytes)),
    })
}

fn message_json(message: &ChatMessage) -> Value {
    json!({
        "id": message.id,
        "message": message.message_id,
        "sender": message.sender,
        "name": message.sender_name,
        "avatar": message.sender_avatar,
        "mine": message.mine,
        "at": message.at_unix,
        "edited": message.edited,
        "deleted": message.deleted,
        "text": message.text,
        "sticker": message.sticker.as_ref().map(sticker_json),
        "file": message.file.as_ref().map(|file| json!({
            "name": file.name,
            "size": file.size_bytes,
            "share": file.waiting_share.as_deref().map(hex),
            "path": file.saved_path,
        })),
        "reactions": list(&message.reactions, |one| json!({
            "name": one.name, "mine": one.mine, "emoji": one.emoji,
        })),
    })
}

fn chat_json(chat: &ChatInfo) -> Value {
    json!({
        "key": chat.key,
        "name": chat.name,
        "avatar": chat.avatar,
        "group": chat.group.as_ref().map(group_json),
        "canWrite": chat.can_write,
        "blocked": chat.blocked,
        "newest": chat.newest,
        "last": chat.last.as_ref().map(message_json),
        "unread": chat.unread,
        "seen": chat.seen,
        "online": chat.online,
        "lastOnline": chat.last_online,
        "muted": chat.muted,
    })
}

fn chats_json(chats: &ChatList) -> Value {
    json!({
        "chats": list(&chats.chats, |one| chat_json(one)),
        "people": list(&chats.people.people, |one| person_json(one)),
        "groups": list(&chats.people.groups, |one| group_json(one)),
        "blocked": list(&chats.people.blocked, |one| person_json(one)),
        "findable": chats.people.findable,
        "showsSeen": chats.shows_seen,
        "showsOnline": chats.shows_online,
    })
}

fn settings_json(settings: &ChatSettings) -> Value {
    json!({ "saveFiles": settings.save_files, "showWords": settings.show_words })
}

impl Desktop {
    /// Wait for news in the chats, tell the screens, and save files that come in them.
    pub(crate) fn follow_chats(self: &Arc<Self>) {
        let (mut after, mut mark) = (0, String::new());
        let mut given_up = HashSet::new();
        while !self.stopped() {
            if !self.online() {
                (after, mark) = (0, String::new());
                self.sleep(Duration::from_secs(1));
                continue;
            }
            // The server answers within 20 seconds, news or not. Requests are not news to
            // it, so they are looked for each time.
            let Ok(news) = self.client.chat_news(after, mark.clone()) else {
                self.sleep(RETRY);
                continue;
            };
            let changed = news.newest != after || news.mark != mark;
            let Ok(Looked { notices, .. }) = self.client.look_for_notices() else {
                self.sleep(RETRY);
                continue;
            };
            (after, mark) = (news.newest, news.mark);
            if changed || !notices.is_empty() {
                self.tell(json!({ "kind": "chats" }));
            }
            for one in notices {
                self.tell(json!({
                    "kind": "notice", "chat": one.chat, "title": one.title, "text": one.text,
                }));
            }
            self.save_chat_files(&mut given_up);
        }
    }

    fn save_chat_files(&self, given_up: &mut HashSet<Vec<u8>>) {
        let Ok(files) = self.client.chat_files_to_save() else {
            return;
        };
        for share in files {
            if self.stopped() || given_up.contains(&share) {
                continue;
            }
            match self.receive_mailbox(share.clone(), &hex(&share)) {
                Ok(file) => self.tell(json!({ "kind": "received", "file": file })),
                Err(failure) if matches!(failure.kind, "network" | "cancelled" | "busy") => {}
                // The chat still offers it.
                Err(_) => {
                    given_up.insert(share);
                }
            }
        }
    }
}
