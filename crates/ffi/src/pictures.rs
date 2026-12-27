//! The profile pictures, stickers and emoji that every Sharely has, and the stickers that
//! people make themselves.

use super::*;
use base64::{Engine, prelude::BASE64_STANDARD as BASE64};
use login::unhex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[path = "picture_list.rs"]
mod list;
use list::{AVATARS, EMOJI, STICKERS};

/// The most bytes of a picture someone made a sticker of, and the most letters on it.
const MOST_PICTURE: usize = 11_000;
const MOST_WORDS: usize = 24;
const MOST_OWN: usize = 40;
const OWN: &str = "own-stickers";

#[derive(Debug, Clone, uniffi::Record)]
pub struct AvatarInfo {
    pub number: u16,
    /// What it shows, for a screen reader.
    pub label: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct StickerInfo {
    pub id: String,
    pub words: String,
    /// What it shows, for a screen reader.
    pub shows: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct EmojiGroup {
    pub name: String,
    pub emoji: Vec<String>,
}

/// A sticker in a message: one of Sharely's by its `id`, or a `picture` that someone made,
/// a WebP or JPEG of at most 11,000 bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct StickerPicture {
    pub id: Option<String>,
    pub picture: Option<Vec<u8>>,
    /// What it says, if anything.
    pub words: Option<String>,
}

/// An own sticker, as it is kept.
#[derive(Serialize, Deserialize)]
struct Kept {
    picture: String,
    words: Option<String>,
}

/// The profile pictures to choose from.
#[uniffi::export]
pub fn avatars() -> Vec<AvatarInfo> {
    (0..)
        .zip(AVATARS)
        .map(|(number, (label, _))| AvatarInfo {
            number,
            label: label.into(),
        })
        .collect()
}

/// A profile picture as WebP, or nothing for one that only a newer Sharely has.
#[uniffi::export]
pub fn avatar_picture(number: u16) -> Option<Vec<u8>> {
    AVATARS
        .get(usize::from(number))
        .map(|(_, picture)| picture.to_vec())
}

/// Sharely's own stickers.
#[uniffi::export]
pub fn stickers() -> Vec<StickerInfo> {
    STICKERS
        .iter()
        .map(|(id, words, shows, _)| StickerInfo {
            id: (*id).into(),
            words: (*words).into(),
            shows: (*shows).into(),
        })
        .collect()
}

/// One of Sharely's stickers as WebP, or nothing for one that only a newer Sharely has.
#[uniffi::export]
pub fn sticker_picture(id: String) -> Option<Vec<u8>> {
    STICKERS
        .iter()
        .find(|(known, ..)| *known == id)
        .map(|(.., picture)| picture.to_vec())
}

/// The emoji to pick from.
#[uniffi::export]
pub fn chat_emoji() -> Vec<EmojiGroup> {
    EMOJI
        .iter()
        .map(|(name, all)| EmojiGroup {
            name: (*name).into(),
            emoji: all.split(' ').map(String::from).collect(),
        })
        .collect()
}

#[uniffi::export]
impl SharelyClient {
    /// The stickers made on this device, the newest first.
    pub fn own_stickers(&self) -> Result<Vec<StickerPicture>, SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        Ok(kept(&engine)?
            .into_iter()
            .map(|one| StickerPicture {
                id: None,
                picture: unhex(&one.picture),
                words: one.words,
            })
            .collect())
    }

    /// Keep a sticker made of a picture, with a few words that are drawn on it already.
    pub fn add_own_sticker(
        &self,
        picture: Vec<u8>,
        words: Option<String>,
    ) -> Result<StickerPicture, SharelyError> {
        let sticker = StickerPicture {
            id: None,
            picture: Some(picture),
            words: words
                .map(|words| words.trim().chars().take(MOST_WORDS).collect::<String>())
                .filter(|words| !words.is_empty()),
        };
        // What it is checked for when it arrives.
        sticker.to_json()?;
        let picture = hex(sticker.picture.as_deref().unwrap_or_default());
        self.change_stickers(|all| {
            all.retain(|one| one.picture != picture);
            if all.len() >= MOST_OWN {
                return Err(SharelyError::Operation(format!(
                    "You have {MOST_OWN} stickers of your own. Remove one first."
                )));
            }
            let words = sticker.words.clone();
            all.insert(0, Kept { picture, words });
            Ok(())
        })?;
        Ok(sticker)
    }

    pub fn remove_own_sticker(&self, picture: Vec<u8>) -> Result<(), SharelyError> {
        let picture = hex(&picture);
        self.change_stickers(|all| {
            all.retain(|one| one.picture != picture);
            Ok(())
        })
    }
}

impl SharelyClient {
    fn change_stickers(
        &self,
        change: impl FnOnce(&mut Vec<Kept>) -> Result<(), SharelyError>,
    ) -> Result<(), SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        let mut all = kept(&engine)?;
        change(&mut all)?;
        let text = serde_json::to_string(&all).map_err(operation_error)?;
        engine.set_setting(OWN, &text).map_err(operation_error)
    }
}

fn kept(engine: &ShareEngine) -> Result<Vec<Kept>, SharelyError> {
    let stored = engine.setting(OWN).map_err(operation_error)?;
    Ok(stored
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default())
}

/// Whether it can be the id of a sticker, of this Sharely or a newer one.
fn is_id(id: &str) -> bool {
    (1..=31).contains(&id.len())
        && id.starts_with(|one: char| one.is_ascii_lowercase())
        && id
            .bytes()
            .all(|one| one.is_ascii_lowercase() || one.is_ascii_digit() || one == b'-')
}

/// A WebP or JPEG, nothing that could be a script.
fn is_picture(bytes: &[u8]) -> bool {
    bytes.len() <= MOST_PICTURE
        && (bytes.starts_with(&[0xFF, 0xD8, 0xFF])
            || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP")))
}

/// A sticker as a message names it: an id, or `{ picture, words }` with the picture in base64.
pub(crate) fn read_picture(sticker: &Value) -> Option<StickerPicture> {
    if let Some(id) = sticker.as_str().filter(|id| is_id(id)) {
        let known = STICKERS.iter().find(|(one, ..)| *one == id);
        return Some(StickerPicture {
            id: Some(id.into()),
            picture: None,
            words: known.map(|(_, words, ..)| (*words).into()),
        });
    }
    let text = sticker["picture"]
        .as_str()
        .filter(|text| text.len() <= MOST_PICTURE.div_ceil(3) * 4)?;
    Some(StickerPicture {
        id: None,
        picture: Some(BASE64.decode(text).ok().filter(|bytes| is_picture(bytes))?),
        words: sticker["words"]
            .as_str()
            .filter(|words| !words.is_empty())
            .map(|words| words.chars().take(MOST_WORDS).collect()),
    })
}

impl StickerPicture {
    pub(crate) fn to_json(&self) -> Result<Value, SharelyError> {
        match (&self.id, &self.picture) {
            (Some(id), _) if is_id(id) => Ok(json!(id)),
            (None, Some(picture)) if is_picture(picture) => {
                let mut sticker = json!({ "picture": BASE64.encode(picture) });
                if let Some(words) = &self.words {
                    sticker["words"] = json!(words);
                }
                Ok(sticker)
            }
            _ => Err(SharelyError::Operation(
                "A sticker is a small WebP or JPEG picture.".into(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stickers_go_through_a_message_unchanged() {
        for (id, words, ..) in STICKERS {
            let read = read_picture(&json!(id)).unwrap();
            assert_eq!(read.words.as_deref(), Some(words));
            assert_eq!(read.to_json().unwrap(), json!(id));
            assert!(
                is_picture(&sticker_picture(id.into()).unwrap()[..12]),
                "{id}"
            );
        }
        let own = StickerPicture {
            id: None,
            picture: Some([&[0xFF, 0xD8, 0xFF][..], &[7; 50]].concat()),
            words: Some("Mine".into()),
        };
        assert_eq!(read_picture(&own.to_json().unwrap()), Some(own));
    }

    #[test]
    fn only_small_pictures_are_stickers() {
        let sticker = |bytes: &[u8]| json!({ "picture": BASE64.encode(bytes) });
        assert!(read_picture(&sticker(b"<svg onload=alert(1)>")).is_none());
        let mut large = vec![0xFF; MOST_PICTURE + 1];
        large[1] = 0xD8;
        assert!(read_picture(&sticker(&large)).is_none());
        for id in ["", "Bad", "../x", &"a".repeat(32)] {
            assert!(read_picture(&json!(id)).is_none(), "{id}");
        }
        assert_eq!(avatars().len(), 40);
        assert!(avatar_picture(39).is_some() && avatar_picture(40).is_none());
    }
}
