//! What to notify of: new messages, friend requests and invitations to groups. What the user
//! was told of is kept, so a look in the background and one on the screen never say the same.
//! Earlier notices are kept on this device too, for the list behind the bell.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::chat::{ChatList, ChatMessage, ChatSettings};
use crate::people::PersonState;
use crate::{SharelyClient, SharelyError, hex, operation_error, unix_now};

const TOLD: &str = "chat.told";
const EARLIER: &str = "notices.earlier";
const CHOICES: &str = "notices.choices";
const MOST_EARLIER: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum NoticeKind {
    Message,
    /// A file that came or went.
    File,
    /// A friend request or an invitation to a group.
    People,
}

/// What may interrupt. All of it is listed behind the bell either way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(default)]
pub struct NoticeChoices {
    pub messages: bool,
    pub files: bool,
    pub people: bool,
}

impl Default for NoticeChoices {
    fn default() -> Self {
        Self {
            messages: true,
            files: true,
            people: true,
        }
    }
}

impl NoticeChoices {
    fn allow(&self, kind: NoticeKind) -> bool {
        match kind {
            NoticeKind::Message => self.messages,
            NoticeKind::File => self.files,
            NoticeKind::People => self.people,
        }
    }
}

/// One line of the list behind the bell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct EarlierNotice {
    pub kind: NoticeKind,
    pub chat: Option<String>,
    pub title: String,
    pub text: String,
    /// Unix seconds.
    pub at: u64,
    /// Whether the list was opened since.
    pub seen: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct Earlier {
    user: String,
    /// The newest first.
    notices: Vec<EarlierNotice>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Notice {
    pub kind: NoticeKind,
    /// The chat a message is in; none for a request or an invitation.
    pub chat: Option<String>,
    pub title: String,
    pub text: String,
}

#[derive(Debug, uniffi::Record)]
pub struct Looked {
    pub chats: ChatList,
    /// Only of the kinds the user wants to be told of.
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
            kind: NoticeKind::Message,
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
                kind: NoticeKind::People,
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
        let user = self.notices_user()?;
        let choices = self.notice_choices()?;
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
        drop(engine);
        self.keep_notices(&notices)?;
        notices.retain(|one| choices.allow(one.kind));
        Ok(Looked { chats, notices })
    }

    /// List something the app tells of itself, such as a file that came. Returns whether
    /// the user wants to be interrupted by it.
    pub fn note(&self, notice: Notice) -> Result<bool, SharelyError> {
        let wanted = self.notice_choices()?.allow(notice.kind);
        self.keep_notices(&[notice])?;
        Ok(wanted)
    }

    /// The last notices, the newest first.
    pub fn earlier_notices(&self) -> Result<Vec<EarlierNotice>, SharelyError> {
        Ok(self.earlier()?.notices)
    }

    /// The user opened the list.
    pub fn see_notices(&self) -> Result<(), SharelyError> {
        let mut earlier = self.earlier()?;
        for one in &mut earlier.notices {
            one.seen = true;
        }
        self.set_earlier(&earlier)
    }

    pub fn clear_notices(&self) -> Result<(), SharelyError> {
        let mut earlier = self.earlier()?;
        earlier.notices.clear();
        self.set_earlier(&earlier)
    }

    pub fn notice_choices(&self) -> Result<NoticeChoices, SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        Ok(engine
            .setting(CHOICES)
            .map_err(operation_error)?
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default())
    }

    pub fn set_notice_choices(&self, choices: NoticeChoices) -> Result<(), SharelyError> {
        let text = serde_json::to_string(&choices).map_err(operation_error)?;
        let engine = self.engine.lock().map_err(operation_error)?;
        engine.set_setting(CHOICES, &text).map_err(operation_error)
    }
}

impl SharelyClient {
    /// Nothing can wait for an account that is only now made, so its first look tells too.
    pub(crate) fn start_notices(&self, user: &[u8; 32]) -> Result<(), SharelyError> {
        let told = Told {
            user: hex(user),
            ..Told::default()
        };
        let text = serde_json::to_string(&told).map_err(operation_error)?;
        let engine = self.engine.lock().map_err(operation_error)?;
        engine.set_setting(TOLD, &text).map_err(operation_error)
    }

    fn notices_user(&self) -> Result<String, SharelyError> {
        let own = self.own_account()?.map(|own| hex(&own.user_id));
        Ok(own.unwrap_or_default())
    }

    /// What is kept of this account; nothing of one that was here before.
    fn earlier(&self) -> Result<Earlier, SharelyError> {
        let user = self.notices_user()?;
        let engine = self.engine.lock().map_err(operation_error)?;
        Ok(engine
            .setting(EARLIER)
            .map_err(operation_error)?
            .and_then(|text| serde_json::from_str(&text).ok())
            .filter(|earlier: &Earlier| earlier.user == user)
            .unwrap_or(Earlier {
                user,
                notices: Vec::new(),
            }))
    }

    fn set_earlier(&self, earlier: &Earlier) -> Result<(), SharelyError> {
        let text = serde_json::to_string(earlier).map_err(operation_error)?;
        let engine = self.engine.lock().map_err(operation_error)?;
        engine.set_setting(EARLIER, &text).map_err(operation_error)
    }

    fn keep_notices(&self, new: &[Notice]) -> Result<(), SharelyError> {
        if new.is_empty() {
            return Ok(());
        }
        let mut earlier = self.earlier()?;
        for one in new {
            earlier.notices.insert(
                0,
                EarlierNotice {
                    kind: one.kind,
                    chat: one.chat.clone(),
                    title: one.title.clone(),
                    text: one.text.clone(),
                    at: unix_now(),
                    seen: false,
                },
            );
        }
        earlier.notices.truncate(MOST_EARLIER);
        self.set_earlier(&earlier)
    }
}
