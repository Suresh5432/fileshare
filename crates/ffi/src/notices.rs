//! What to notify of: new messages, friend requests and invitations to groups. What the user
//! was told of is kept, so a look in the background and one on the screen never say the same.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::chat::{ChatList, ChatMessage, ChatSettings};
use crate::people::PersonState;
use crate::{SharelyClient, SharelyError, hex, operation_error};

const TOLD: &str = "chat.told";

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Notice {
    /// The chat a message is in; none for a request or an invitation.
    pub chat: Option<String>,
    pub title: String,
    pub text: String,
}

#[derive(Debug, uniffi::Record)]
pub struct Looked {
    pub chats: ChatList,
    pub notices: Vec<Notice>,
}

#[derive(Default, Serialize, Deserialize)]
struct Told {
    /// The account it is about.
    user: String,
    newest: HashMap<String, i64>,
    asks: HashSet<String>,
}

/// What a message says in a line of text.
fn in_words(message: &ChatMessage) -> String {
    match (&message.text, &message.sticker, &message.file) {
        (Some(text), ..) => text.clone(),
        (_, Some(sticker), _) => match &sticker.words {
            Some(words) => format!("Sticker: {words}"),
            None => "Sticker".into(),
        },
        (.., Some(file)) => format!("File: {}", file.name),
        _ => "New message".into(),
    }
}

/// Notices for what came since `told`, which is brought up to date.
fn notices(told: &mut Told, chats: &ChatList, settings: &ChatSettings) -> Vec<Notice> {
    let mut notices = Vec::new();
    for chat in &chats.chats {
        let known = told.newest.insert(chat.key.clone(), chat.newest);
        let Some(last) = chat
            .last
            .as_ref()
            .filter(|last| !last.mine && !last.deleted)
        else {
            continue;
        };
        let muted = settings.muted.contains(&chat.key);
        if chat.newest <= known.unwrap_or(0) || chat.unread == 0 || muted {
            continue;
        }
        let text = if settings.show_words {
            in_words(last)
        } else {
            "New message".into()
        };
        notices.push(Notice {
            chat: Some(chat.key.clone()),
            title: chat.name.clone(),
            text: match chat.group {
                Some(_) => format!("{}: {text}", last.sender_name),
                None => text,
            },
        });
    }
    let people = chats.people.people.iter();
    let asking = people
        .filter(|one| one.state == PersonState::Asks)
        .map(|one| {
            let text = format!("{} wants to be your friend.", one.name);
            (&one.user_id, "Friend request", text)
        });
    let groups = chats.people.groups.iter();
    let inviting = groups.filter(|one| !one.accepted).map(|one| {
        let text = format!("You are invited to {}.", one.name);
        (&one.group_id, "Group invitation", text)
    });
    let mut asks = HashSet::new();
    for (id, title, text) in asking.chain(inviting) {
        asks.insert(id.clone());
        if !told.asks.contains(id) {
            notices.push(Notice {
                chat: None,
                title: title.into(),
                text,
            });
        }
    }
    told.asks = asks;
    notices
}

#[uniffi::export]
impl SharelyClient {
    /// Every chat, and what the user was not told of yet. The first look on a device tells
    /// of nothing: what waits then is no news.
    pub fn look_for_notices(&self) -> Result<Looked, SharelyError> {
        let chats = self.chats()?;
        let settings = self.chat_settings()?;
        let user = self.own_account()?.map(|own| hex(&own.user_id));
        let user = user.unwrap_or_default();
        let engine = self.engine.lock().map_err(operation_error)?;
        let stored: Option<Told> = engine
            .setting(TOLD)
            .map_err(operation_error)?
            .and_then(|text| serde_json::from_str(&text).ok())
            .filter(|told: &Told| told.user == user);
        let first = stored.is_none();
        let mut told = stored.unwrap_or_default();
        told.user = user;
        let mut notices = notices(&mut told, &chats, &settings);
        if first {
            notices.clear();
        }
        let text = serde_json::to_string(&told).map_err(operation_error)?;
        engine.set_setting(TOLD, &text).map_err(operation_error)?;
        Ok(Looked { chats, notices })
    }
}
