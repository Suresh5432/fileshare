//! Messages between friends and in groups (ADR 0017), as in the web account. Each is
//! sealed like a file for a mailbox, to the devices of everyone in the chat, and signed by
//! the one that wrote it. A file goes through the mailbox; its message names it.
//!
//! A chat's key is a friend's user id in hex, or `group:` and the group's id.

use super::*;
use crypto::{Cipher, keys::DevicePublicKeys};
use login::unhex;
use people::{PeopleInfo, PersonState, SharedGroup, user_bytes};
use pictures::{StickerPicture, read_picture};
use proto::{CipherId, ShareHeader, ShareKind};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

const MOST_LETTERS: usize = 4000;
const MOST_BYTES: usize = 16 * 1024;
/// What the header calls every message, so that none passes for a file, or a file for one.
const NAME: &str = "sharely-chat";
const REACTIONS: [&str; 12] = [
    "👍", "❤️", "😂", "😮", "😢", "🙏", "🎉", "🔥", "👏", "😍", "🤔", "👎",
];
const SETTINGS: &str = "chat-settings";
/// Files that waited when saving them by itself was switched on. They still ask.
const ASIDE: &str = "chat-files-aside";
/// A file above this asks first, however the setting is.
const MOST_UNASKED: u64 = 1024 * 1024 * 1024;

#[derive(Debug, Clone, uniffi::Record)]
pub struct ChatFile {
    pub name: String,
    pub size_bytes: u64,
    /// The mailbox share to pass to `receive_chat_file`, while it waits for this device.
    pub waiting_share: Option<Vec<u8>>,
    /// Where this device saved it. It may since have been moved or deleted.
    pub saved_path: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct ChatReaction {
    pub name: String,
    pub mine: bool,
    pub emoji: String,
}

/// With no `text`, `sticker` or `file` it cannot be read here, as when it was written
/// before this device joined the account.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ChatMessage {
    /// Grows with every message; `mark_chat_read` and `chat_messages` take it.
    pub id: i64,
    pub message_id: String,
    /// The user id of who wrote it; `receive_chat_file` takes it.
    pub sender: String,
    pub sender_name: String,
    pub sender_avatar: Option<u16>,
    pub mine: bool,
    /// Seconds since 1970.
    pub at_unix: i64,
    pub edited: bool,
    /// Deleted for everyone.
    pub deleted: bool,
    pub text: Option<String>,
    pub sticker: Option<StickerPicture>,
    pub file: Option<ChatFile>,
    pub reactions: Vec<ChatReaction>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct ChatInfo {
    pub key: String,
    pub name: String,
    pub avatar: Option<u16>,
    /// The group, if it is one's chat.
    pub group: Option<SharedGroup>,
    pub can_write: bool,
    pub blocked: bool,
    /// The id of the newest message, 0 for none.
    pub newest: i64,
    pub last: Option<ChatMessage>,
    /// At most 100 are counted.
    pub unread: u32,
    /// Everyone else has read up to the message with this id, as far as they show it.
    pub seen: i64,
    pub online: bool,
    /// When the friend last was, in seconds since 1970, if they show it.
    pub last_online: Option<i64>,
    pub muted: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct ChatList {
    /// The one with the newest message first.
    pub chats: Vec<ChatInfo>,
    pub people: PeopleInfo,
    /// Whether this account shows how far it has read, and is shown the same.
    pub shows_seen: bool,
    /// The same for when it is online.
    pub shows_online: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct ChatPage {
    /// Oldest first.
    pub messages: Vec<ChatMessage>,
    /// Whether there are older ones.
    pub more: bool,
}

#[derive(Debug, Clone, Deserialize, uniffi::Record)]
pub struct ChatNews {
    /// The id of the newest message in any chat.
    pub newest: i64,
    /// Changes when others have read further, a friend comes or goes, or a message changed.
    pub mark: String,
}

/// How chats behave on this device. Kept here only.
#[derive(Debug, Clone, Serialize, Deserialize, uniffi::Record)]
#[serde(default)]
pub struct ChatSettings {
    /// Files from friends and groups are saved as they come.
    pub save_files: bool,
    /// Notifications say what was written.
    pub show_words: bool,
    /// The keys of chats without notifications.
    pub muted: Vec<String>,
}

impl Default for ChatSettings {
    fn default() -> Self {
        Self {
            save_files: true,
            show_words: true,
            muted: Vec::new(),
        }
    }
}

/// Something sealed, as the server keeps it.
#[derive(Debug, Deserialize)]
struct Sealed {
    message_id: String,
    sender: String,
    sender_device: String,
    header: String,
    body: String,
}

#[derive(Debug, Deserialize)]
struct Stored {
    id: i64,
    #[serde(flatten)]
    sealed: Sealed,
    sent_at: i64,
    seal_id: Option<String>,
    deleted: bool,
    #[serde(default)]
    reactions: Vec<Sealed>,
}

#[derive(Deserialize)]
struct ListedChat {
    friend: Option<String>,
    group: Option<String>,
    newest: i64,
    last: Option<Stored>,
    unread: u32,
    seen: i64,
    online: bool,
    last_online: Option<i64>,
}

#[derive(Deserialize)]
struct Listed {
    chats: Vec<ListedChat>,
    shows_seen: bool,
    shows_online: bool,
}

#[derive(Deserialize)]
struct Page {
    messages: Vec<Stored>,
    more: bool,
}

#[derive(Debug, Clone)]
enum Said {
    Text(String),
    Sticker(StickerPicture),
    File {
        name: String,
        size: u64,
        shares: Vec<Vec<u8>>,
    },
    Reaction(String),
}

/// What was read from sealed messages, each of them once.
#[derive(Default)]
pub(crate) struct ChatState {
    read: HashMap<String, (Said, Option<i64>)>,
    /// Devices that their account's newest chain does not have.
    unknown: HashSet<[u8; 16]>,
}

/// Which chat something is in, and who is in it.
struct Place {
    key: String,
    me: String,
    /// Names and pictures, by user id.
    names: HashMap<String, (String, Option<u16>)>,
    /// Where files that wait for this device, or that it saved, are.
    waiting: HashSet<Vec<u8>>,
    saved: HashMap<Vec<u8>, String>,
}

fn place(key: &str) -> Result<Value, SharelyError> {
    let (name, id, length) = match key.strip_prefix("group:") {
        Some(group) => ("group", group, 16),
        None => ("friend", key, 32),
    };
    if unhex(id).is_none_or(|bytes| bytes.len() != length) {
        return Err(SharelyError::Operation("There is no such chat.".into()));
    }
    Ok(json!({ name: id }))
}

fn with_place(key: &str, mut body: Value) -> Result<Value, SharelyError> {
    if let (Value::Object(body), Value::Object(place)) = (&mut body, place(key)?) {
        body.extend(place);
    }
    Ok(body)
}

fn message_path(message_id: &str) -> Result<String, SharelyError> {
    if unhex(message_id).is_none_or(|bytes| bytes.len() != 16) {
        return Err(SharelyError::Operation("There is no such message.".into()));
    }
    Ok(format!("/v1/chat/messages/{message_id}"))
}

/// Up to a few emoji and nothing else.
fn is_emoji(text: &str) -> bool {
    let is_part = |one: char| {
        matches!(u32::from(one),
            0x200D | 0xFE0F | 0x203C | 0x2049 | 0x2122 | 0x2139 | 0x2190..=0x21FF
            | 0x2300..=0x23FF | 0x25A0..=0x27BF | 0x2900..=0x297F | 0x2B00..=0x2BFF
            | 0x3030 | 0x303D | 0x3297 | 0x3299 | 0x1F000..=0x1FAFF)
    };
    !text.is_empty() && text.encode_utf16().count() <= 16 && text.chars().all(is_part)
}

/// A file name without path parts or control characters.
fn clean_file_name(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|one| !one.is_control())
        .map(|one| if matches!(one, '/' | '\\') { '_' } else { one })
        .collect();
    let name: String = name
        .trim_start_matches('.')
        .trim()
        .chars()
        .take(200)
        .collect();
    if name.is_empty() {
        "shared-file".into()
    } else {
        name
    }
}

/// What a decrypted message or reaction says, and when it was written. It names the chat it
/// was written for, and an edited one the message it is for in `edits`, a reaction in `on`,
/// so the server cannot show it anywhere else.
fn read_said(
    plain: &[u8],
    key: &str,
    me: &str,
    sender: &str,
    edits: Option<&str>,
    on: Option<&str>,
) -> Option<(Said, Option<i64>)> {
    let content: Value = serde_json::from_slice(plain).ok()?;
    let to = if key.starts_with("group:") || sender == me {
        key
    } else {
        me
    };
    if content["to"].as_str() != Some(to)
        || content["edits"].as_str() != edits
        || content["on"].as_str() != on
    {
        return None;
    }
    let at = content["at"].as_i64().filter(|at| *at > 0);
    if on.is_some() {
        let emoji = content["emoji"].as_str().filter(|text| is_emoji(text))?;
        return Some((Said::Reaction(emoji.into()), at));
    }
    if let Some(text) = content["text"].as_str().filter(|text| !text.is_empty()) {
        return Some((Said::Text(text.chars().take(MOST_LETTERS).collect()), at));
    }
    if let Some(sticker) = read_picture(&content["sticker"]) {
        return Some((Said::Sticker(sticker), at));
    }
    let file = &content["file"];
    let size = file["size"].as_u64().filter(|size| *size > 0)?;
    let shares = file["shares"]
        .as_array()?
        .iter()
        .filter_map(|id| unhex(id.as_str()?).filter(|id| id.len() == 16))
        .collect();
    let name = clean_file_name(file["name"].as_str()?);
    Some((Said::File { name, size, shares }, at))
}

#[uniffi::export]
impl SharelyClient {
    /// Every chat, with friends, requests and groups.
    pub fn chats(&self) -> Result<ChatList, SharelyError> {
        let people = self.people()?;
        let listed: Listed = self.api("GET", "/v1/chat", None)?;
        let settings = self.chat_settings()?;
        let mut place = self.place_of("", &people)?;
        let mut chats = Vec::new();
        for one in listed.chats {
            let key = match (one.friend, one.group) {
                (Some(friend), _) => friend,
                (_, Some(group)) => format!("group:{group}"),
                _ => continue,
            };
            let friend = people
                .people
                .iter()
                .find(|one| one.state == PersonState::Friend && one.user_id == key);
            let group = people
                .groups
                .iter()
                .find(|one| key.strip_prefix("group:") == Some(&one.group_id));
            let (name, avatar, can_write, blocked) = match (friend, group) {
                (Some(friend), _) => (&friend.name, friend.avatar, !friend.blocked, friend.blocked),
                (_, Some(group)) => (&group.name, None, group.can_write, false),
                // Gone between the two requests.
                _ => continue,
            };
            place.key.clone_from(&key);
            let last = one.last.map(|last| self.open_message(&place, last));
            chats.push(ChatInfo {
                name: name.clone(),
                avatar,
                group: group.cloned(),
                can_write,
                blocked,
                newest: one.newest,
                last,
                unread: one.unread,
                seen: one.seen,
                online: one.online,
                last_online: one.last_online,
                muted: settings.muted.contains(&key),
                key,
            });
        }
        chats.sort_by_key(|one| std::cmp::Reverse(one.newest));
        Ok(ChatList {
            chats,
            people,
            shows_seen: listed.shows_seen,
            shows_online: listed.shows_online,
        })
    }

    /// The newest messages of a chat, or those before the one with the id `before`.
    #[uniffi::method(default(before = None))]
    pub fn chat_messages(
        &self,
        key: String,
        before: Option<i64>,
    ) -> Result<ChatPage, SharelyError> {
        let (name, id) = match key.strip_prefix("group:") {
            Some(group) => ("group", group),
            None => ("friend", key.as_str()),
        };
        place(&key)?;
        let before = before.map_or(String::new(), |id| format!("&before={id}"));
        let path = format!("/v1/chat/messages?{name}={id}{before}");
        let page: Page = self.api("GET", &path, None)?;
        let people = self.people()?;
        let mut place = self.place_of(&key, &people)?;
        let server = self.server()?;
        let inbox = server
            .mailbox_inbox(&self.device.keys)
            .map_err(network_error)?;
        place.waiting = inbox.iter().map(|one| one.share_id.to_vec()).collect();
        Ok(ChatPage {
            messages: page
                .messages
                .into_iter()
                .map(|one| self.open_message(&place, one))
                .collect(),
            more: page.more,
        })
    }

    pub fn send_chat_text(&self, key: String, text: String) -> Result<(), SharelyError> {
        self.post_message(&key, json!({ "text": read_text(&text)? }))
    }

    pub fn send_chat_sticker(
        &self,
        key: String,
        sticker: StickerPicture,
    ) -> Result<(), SharelyError> {
        self.post_message(&key, json!({ "sticker": sticker.to_json()? }))
    }

    /// Send a file to a friend or everyone in a group, on all their devices, and say so in
    /// the chat. A plan limits the devices one upload is for, so a large group takes several.
    /// `watch` reports the upload, from the start for each, and can cancel it.
    #[uniffi::method(default(watch = None))]
    pub fn send_chat_file(
        &self,
        key: String,
        source_path: String,
        chunk_size: u32,
        watch: Option<Arc<TransferWatch>>,
    ) -> Result<(), SharelyError> {
        let (receiver, recipients) = self.readers(&key)?;
        if recipients.is_empty() {
            return Err(SharelyError::Operation(format!(
                "Nobody else has joined {receiver} yet."
            )));
        }
        let path = Path::new(&source_path);
        let size = std::fs::metadata(path).map_err(operation_error)?.len();
        let file_name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let most = self
            .server()?
            .usage(&self.device.keys)
            .map_err(network_error)?
            .recipients_per_share
            .max(1) as usize;
        let watch = watch_of(&watch);
        let shares = self.recorded(
            Draft::send(Route::Mailbox, &source_path, Some(receiver.clone())),
            |draft, shares: &Vec<String>| {
                if let Some(id) = shares.first().and_then(|id| unhex(id)) {
                    draft.share_id(&id);
                }
            },
            || {
                let mut shares: Vec<String> = Vec::new();
                for some in recipients.chunks(most) {
                    let sent = self
                        .send_via_mailbox(
                            source_path.clone(),
                            MailboxSource::New { chunk_size },
                            &watch.watch,
                            |_, _| Ok(some.to_vec()),
                        )
                        .map_err(|error| match shares.len() {
                            0 => error,
                            _ => SharelyError::Operation(format!(
                                "Only part of {receiver} got the file. {error}"
                            )),
                        })?;
                    shares.push(hex(&sent.share_id));
                }
                Ok(shares)
            },
        )?;
        self.post_message(
            &key,
            json!({ "file": { "name": file_name, "size": size, "shares": shares } }),
        )
    }

    /// Download a file of a chat into `output_directory`, as `receive_from_mailbox` does.
    /// `sender` is that of the message that brought it: in a public group they need not be
    /// a contact.
    #[uniffi::method(default(watch = None))]
    pub fn receive_chat_file(
        &self,
        sender: String,
        share_id: Vec<u8>,
        output_directory: String,
        watch: Option<Arc<TransferWatch>>,
    ) -> Result<ShareSummary, SharelyError> {
        let sender = user_bytes(&sender)?;
        self.receive_mailbox_share(share_id, output_directory, watch, Some(sender))
    }

    /// Put other words in the place of an own message.
    pub fn edit_chat_message(
        &self,
        key: String,
        message_id: String,
        text: String,
    ) -> Result<(), SharelyError> {
        let path = message_path(&message_id)?;
        let at = {
            let state = self.chat.lock().map_err(operation_error)?;
            state.read.get(&message_id).and_then(|(_, at)| *at)
        };
        let mut content = json!({ "text": read_text(&text)?, "edits": message_id });
        if let Some(at) = at {
            content["at"] = json!(at);
        }
        let sealed = self.seal_message(&key, content)?;
        self.api("PUT", &path, Some(sealed))
    }

    /// Delete a message for this account, or an own one for everyone, with its file where
    /// that still waits.
    pub fn delete_chat_message(
        &self,
        message_id: String,
        everyone: bool,
    ) -> Result<(), SharelyError> {
        let path = message_path(&message_id)?;
        let query = if everyone { "?everyone=true" } else { "" };
        let _: Value = self.api("DELETE", &format!("{path}{query}"), None)?;
        let said = {
            let state = self.chat.lock().map_err(operation_error)?;
            state.read.get(&message_id).map(|(said, _)| said.clone())
        };
        if let (true, Some(Said::File { shares, .. })) = (everyone, said) {
            let server = self.server()?;
            for id in shares.iter().filter_map(|id| id.as_slice().try_into().ok()) {
                // It may be gone already.
                let _ = server.delete_mailbox_share(&self.device.keys, id);
            }
        }
        Ok(())
    }

    /// React with an emoji in place of the one before, or with none take it back.
    pub fn react_to_message(
        &self,
        key: String,
        message_id: String,
        emoji: Option<String>,
    ) -> Result<(), SharelyError> {
        let path = format!("{}/reaction", message_path(&message_id)?);
        match emoji {
            None => self.api("DELETE", &path, None),
            Some(emoji) => {
                let sealed =
                    self.seal_message(&key, json!({ "on": message_id, "emoji": emoji }))?;
                self.api("PUT", &path, Some(sealed))
            }
        }
    }

    /// Empty a chat for this account only.
    pub fn clear_chat(&self, key: String) -> Result<(), SharelyError> {
        self.api("POST", "/v1/chat/clear", Some(place(&key)?))
    }

    /// Everything up to the message with this id was seen.
    pub fn mark_chat_read(&self, key: String, id: i64) -> Result<(), SharelyError> {
        let body = with_place(&key, json!({ "id": id }))?;
        self.api("POST", "/v1/chat/read", Some(body))
    }

    /// Whether others see how far this account has read, and when it is online. Without
    /// one, this account does not see that of others either.
    pub fn set_chat_shown(&self, seen: bool, online: bool) -> Result<(), SharelyError> {
        let body = json!({ "seen": seen, "online": online });
        self.api("PUT", "/v1/chat/shown", Some(body))
    }

    /// Say that the app is on the screen, again within 45 seconds, or no longer is.
    pub fn say_here(&self, here: bool) -> Result<(), SharelyError> {
        self.api("POST", "/v1/chat/here", Some(json!({ "here": here })))
    }

    /// Wait, for up to 20 seconds, for a message newer than `after` or another `mark`. Both
    /// are from the last answer; start with 0 and an empty mark.
    pub fn chat_news(&self, after: i64, mark: String) -> Result<ChatNews, SharelyError> {
        // It goes into the address, so nothing but what the server makes.
        let mark: String = mark
            .chars()
            .filter(|one| one.is_ascii_alphanumeric() || *one == '-')
            .collect();
        self.api(
            "GET",
            &format!("/v1/chat/news?after={after}&mark={mark}"),
            None,
        )
    }

    pub fn chat_settings(&self) -> Result<ChatSettings, SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        Ok(engine
            .setting(SETTINGS)
            .map_err(operation_error)?
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default())
    }

    pub fn set_chat_settings(&self, settings: ChatSettings) -> Result<(), SharelyError> {
        let before = self.chat_settings()?;
        let text = serde_json::to_string(&settings).map_err(operation_error)?;
        let engine = self.engine.lock().map_err(operation_error)?;
        if settings.save_files && !before.save_files {
            // The next look sets aside what waits then.
            engine.set_setting(ASIDE, "").map_err(operation_error)?;
        }
        engine.set_setting(SETTINGS, &text).map_err(operation_error)
    }

    /// The files from friends and private groups to save without asking, for
    /// `receive_from_mailbox`: none if the setting is off, nor those that waited when it was
    /// switched on, nor large ones. Look when the app starts and when there is news.
    pub fn chat_files_to_save(&self) -> Result<Vec<Vec<u8>>, SharelyError> {
        if !self.chat_settings()?.save_files {
            return Ok(Vec::new());
        }
        let inbox = self
            .server()?
            .mailbox_inbox(&self.device.keys)
            .map_err(network_error)?;
        let engine = self.engine.lock().map_err(operation_error)?;
        let ids: Vec<String> = inbox.iter().map(|one| hex(&one.share_id)).collect();
        let stored = engine.setting(ASIDE).map_err(operation_error)?;
        let stored = stored.filter(|text| !text.is_empty());
        // A first word that is no id tells an empty list from none.
        let aside: Vec<&String> = match &stored {
            None => ids.iter().collect(),
            Some(text) => ids
                .iter()
                .filter(|id| text.split(' ').any(|one| one == id.as_str()))
                .collect(),
        };
        let mut text = "aside".to_owned();
        for id in &aside {
            text.push(' ');
            text.push_str(id);
        }
        if stored.as_ref() != Some(&text) {
            engine.set_setting(ASIDE, &text).map_err(operation_error)?;
        }
        Ok(inbox
            .iter()
            .zip(&ids)
            .filter(|(one, id)| {
                one.size_bytes <= MOST_UNASKED
                    && !aside.contains(id)
                    && people::sent_by_people(&engine, &one.sender_device)
            })
            .map(|(one, _)| one.share_id.to_vec())
            .collect())
    }
}

/// The emoji to react to a message with.
#[uniffi::export]
pub fn chat_reactions() -> Vec<String> {
    REACTIONS.map(String::from).to_vec()
}

fn read_text(typed: &str) -> Result<&str, SharelyError> {
    let text = typed.trim();
    match text.encode_utf16().count() {
        0 => Err(SharelyError::Operation("Type a message first.".into())),
        1..=MOST_LETTERS => Ok(text),
        _ => Err(SharelyError::Operation(format!(
            "A message can have {MOST_LETTERS} letters at most."
        ))),
    }
}

impl SharelyClient {
    fn place_of(&self, key: &str, people: &PeopleInfo) -> Result<Place, SharelyError> {
        let mut names = HashMap::new();
        for group in &people.groups {
            for one in &group.members {
                names.insert(one.user_id.clone(), (one.name.clone(), one.avatar));
            }
        }
        for one in &people.people {
            names.insert(one.user_id.clone(), (one.name.clone(), one.avatar));
        }
        let engine = self.engine.lock().map_err(operation_error)?;
        let me = engine
            .own_devices()
            .map_err(operation_error)?
            .map(|set| hex(&set.user_id))
            .unwrap_or_default();
        names.insert(me.clone(), ("You".into(), None));
        let saved = engine
            .transfer_history(500)
            .map_err(operation_error)?
            .into_iter()
            .filter(|one| one.direction == "received" && one.outcome == "done")
            .filter_map(|one| Some((one.share_id, one.path?)))
            .collect();
        Ok(Place {
            key: key.into(),
            me,
            names,
            waiting: HashSet::new(),
            saved,
        })
    }

    /// The device that wrote a message, if it belongs to who the server says wrote it.
    fn writer(&self, me: &str, sealed: &Sealed) -> Option<DevicePublicKeys> {
        let device: [u8; 16] = unhex(&sealed.sender_device)?.try_into().ok()?;
        let user = user_bytes(&sealed.sender).ok()?;
        let mine = sealed.sender == me;
        let look = || -> Option<DevicePublicKeys> {
            let engine = self.engine.lock().ok()?;
            let set = if mine {
                engine.own_devices()
            } else {
                engine.pinned_devices(&user)
            };
            set.ok()??.public_keys(&device)
        };
        if let Some(keys) = look() {
            return Some(keys);
        }
        // A new device of theirs, or someone who left the group: their chain tells.
        if self.chat.lock().ok()?.unknown.contains(&device) {
            return None;
        }
        if mine {
            self.sync_own_account().ok()?;
        } else {
            self.devices_of(&user).ok()?;
        }
        let keys = look();
        if keys.is_none() {
            self.chat.lock().ok()?.unknown.insert(device);
        }
        keys
    }

    /// Open something sealed, and read it. Nothing unless it is genuine, from who the server
    /// says, and for this chat.
    fn read(
        &self,
        place: &Place,
        sealed: &Sealed,
        edits: Option<&str>,
        on: Option<&str>,
    ) -> Option<(Said, Option<i64>)> {
        // An edited message is sealed under another id than its own.
        let id = &sealed.message_id;
        if let Some(said) = self.chat.lock().ok()?.read.get(id) {
            return Some(said.clone());
        }
        let share: [u8; 16] = unhex(id)?.try_into().ok()?;
        let header: ShareHeader = proto::decode(&unhex(&sealed.header)?).ok()?;
        let writer = self.writer(&place.me, sealed)?;
        let key = sharely_core::envelope::open_header(&header, &self.device.keys, &writer).ok()?;
        let name = sharely_core::envelope::manifest::open_file_manifest(&header, &key)?.name;
        if header.id != share
            || header.kind != ShareKind::File
            || header.cipher != CipherId::ChaCha20Poly1305
            || header.chunk_count != 1
            || name != NAME
        {
            return None;
        }
        let plain = crypto::decrypt_chunk(&key, &share, 0, true, &unhex(&sealed.body)?).ok()?;
        let said = read_said(&plain, &place.key, &place.me, &sealed.sender, edits, on)?;
        self.chat.lock().ok()?.read.insert(id.clone(), said.clone());
        Some(said)
    }

    fn open_message(&self, place: &Place, stored: Stored) -> ChatMessage {
        let Stored {
            id,
            mut sealed,
            sent_at,
            seal_id,
            deleted,
            reactions,
        } = stored;
        let message_id = sealed.message_id.clone();
        let mine = sealed.sender == place.me;
        let (sender_name, sender_avatar) = place
            .names
            .get(&sealed.sender)
            .cloned()
            .unwrap_or_else(|| ("Someone who left".into(), None));
        let mut message = ChatMessage {
            id,
            message_id: message_id.clone(),
            sender: sealed.sender.clone(),
            sender_name,
            sender_avatar,
            mine,
            at_unix: sent_at,
            edited: seal_id.is_some(),
            deleted,
            text: None,
            sticker: None,
            file: None,
            reactions: Vec::new(),
        };
        if deleted {
            return message;
        }
        let edits = seal_id.is_some().then_some(message_id.as_str());
        if let Some(seal_id) = &seal_id {
            sealed.message_id.clone_from(seal_id);
        }
        let said = self.read(place, &sealed, edits, None);
        if let Some((said, at)) = said {
            // Written before it got there, never after.
            message.at_unix = at.unwrap_or(sent_at).min(sent_at);
            if let Ok(mut state) = self.chat.lock() {
                // Under the message's own id too, for whoever edits or deletes it.
                state.read.insert(message_id.clone(), (said.clone(), at));
            }
            match said {
                Said::Text(text) => message.text = Some(text),
                Said::Sticker(sticker) => message.sticker = Some(sticker),
                Said::File { name, size, shares } => {
                    message.file = Some(ChatFile {
                        name,
                        size_bytes: size,
                        saved_path: shares.iter().find_map(|id| place.saved.get(id).cloned()),
                        waiting_share: shares
                            .into_iter()
                            .find(|id| !mine && place.waiting.contains(id)),
                    });
                }
                Said::Reaction(_) => {}
            }
        }
        for one in &reactions {
            if let Some((Said::Reaction(emoji), _)) = self.read(place, one, None, Some(&message_id))
            {
                message.reactions.push(ChatReaction {
                    name: place
                        .names
                        .get(&one.sender)
                        .map_or_else(|| "Someone who left".into(), |(name, _)| name.clone()),
                    mine: one.sender == place.me,
                    emoji,
                });
            }
        }
        message
    }

    /// Whom a chat is with, and the newest devices of everyone else in it.
    fn readers(&self, key: &str) -> Result<(String, Vec<DevicePublicKeys>), SharelyError> {
        place(key)?;
        let people = self.people()?;
        let (name, users): (String, Vec<&String>) = match key.strip_prefix("group:") {
            Some(id) => {
                let group = people
                    .groups
                    .iter()
                    .find(|one| one.group_id == id && one.accepted)
                    .ok_or_else(|| {
                        SharelyError::Operation("You are no longer in that group.".into())
                    })?;
                if !group.can_write {
                    return Err(SharelyError::Operation(format!(
                        "Only the admin can send in {}.",
                        group.name
                    )));
                }
                let others = group
                    .members
                    .iter()
                    .filter(|one| one.accepted && !one.is_me);
                (group.name.clone(), others.map(|one| &one.user_id).collect())
            }
            None => {
                let friend = people
                    .people
                    .iter()
                    .find(|one| one.state == PersonState::Friend && one.user_id == key)
                    .ok_or_else(|| SharelyError::Operation("You are not friends.".into()))?;
                if friend.blocked {
                    return Err(SharelyError::Operation(format!(
                        "You blocked {}. Unblock them first.",
                        friend.name
                    )));
                }
                (friend.name.clone(), vec![&friend.user_id])
            }
        };
        let mut devices = Vec::new();
        for user in users {
            let set = self.devices_of(&user_bytes(user)?)?;
            devices.extend(set.active.keys().filter_map(|id| set.public_keys(id)));
        }
        Ok((name, devices))
    }

    /// Seal something for everyone in a chat, this account's own devices too.
    fn seal_message(&self, key: &str, mut content: Value) -> Result<Value, SharelyError> {
        self.refresh_account()?;
        let mut recipients = self.readers(key)?.1;
        {
            let engine = self.engine.lock().map_err(operation_error)?;
            let own = engine.own_devices().map_err(operation_error)?;
            if let Some(own) = own {
                recipients.extend(own.active.keys().filter_map(|id| own.public_keys(id)));
            }
        }
        content["to"] = json!(key);
        if content.get("at").is_none() {
            content["at"] = json!(unix_now());
        }
        let plain = serde_json::to_vec(&content).map_err(operation_error)?;
        if plain.len() > MOST_BYTES {
            return Err(SharelyError::Operation("That message is too long.".into()));
        }
        let secret = Zeroizing::new(crypto::random_key());
        let id: [u8; 16] = crypto::random_key()[..16]
            .try_into()
            .map_err(operation_error)?;
        let mut header = ShareHeader {
            id,
            kind: ShareKind::File,
            manifest: sharely_core::envelope::manifest::seal_file_manifest(&secret, &id, NAME)
                .map_err(operation_error)?,
            cipher: CipherId::ChaCha20Poly1305,
            chunk_size: MOST_BYTES as u32,
            chunk_count: 1,
            sender: [0; 16],
            recipients: Vec::new(),
            created_at: unix_now(),
            expires_at: 0,
            signature: Vec::new(),
        };
        sharely_core::envelope::seal_header(&mut header, &self.device.keys, &recipients, &secret)
            .map_err(operation_error)?;
        let (body, _) =
            crypto::encrypt_chunk_with(Cipher::ChaCha20Poly1305, &secret, &id, 0, true, &plain)
                .map_err(operation_error)?;
        let header = proto::encode(&header).map_err(operation_error)?;
        Ok(json!({ "message_id": hex(&id), "header": hex(&header), "body": hex(&body) }))
    }

    fn post_message(&self, key: &str, content: Value) -> Result<(), SharelyError> {
        let body = with_place(key, self.seal_message(key, content)?)?;
        let _: Value = self.api("POST", "/v1/chat/messages", Some(body))?;
        Ok(())
    }

    /// Forget what was read, when the account is left.
    pub(crate) fn forget_chats(&self) {
        if let Ok(mut state) = self.chat.lock() {
            *state = ChatState::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_counts_only_where_it_was_written_for() {
        let read = |content: Value, key: &str, sender: &str, edits, on| {
            let plain = serde_json::to_vec(&content).unwrap();
            read_said(&plain, key, "me", sender, edits, on)
        };
        let hello = json!({ "to": "me", "at": 5, "text": "hello" });
        assert!(matches!(
            read(hello.clone(), "mia", "mia", None, None),
            Some((Said::Text(text), Some(5))) if text == "hello"
        ));
        // Shown in another chat, as one's own, or as an edit or a reaction.
        assert!(read(hello.clone(), "group:1", "mia", None, None).is_none());
        assert!(read(hello.clone(), "mia", "me", None, None).is_none());
        assert!(read(hello.clone(), "mia", "mia", Some("m"), None).is_none());
        assert!(read(hello, "mia", "mia", None, Some("m")).is_none());
        let heart = json!({ "to": "me", "on": "m", "emoji": "❤️" });
        assert!(read(heart.clone(), "mia", "mia", None, Some("m")).is_some());
        assert!(read(heart.clone(), "mia", "mia", None, Some("n")).is_none());
        assert!(read(heart, "mia", "mia", None, None).is_none());
        let words = json!({ "to": "me", "on": "m", "emoji": "hi" });
        assert!(read(words, "mia", "mia", None, Some("m")).is_none());
    }

    #[test]
    fn every_reaction_is_one() {
        assert!(REACTIONS.iter().all(|one| is_emoji(one)));
        assert!(is_emoji("👩‍💻") && !is_emoji("") && !is_emoji("a❤️"));
    }

    #[test]
    fn file_names_have_no_path() {
        assert_eq!(clean_file_name("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(clean_file_name("\n..."), "shared-file");
    }
}
