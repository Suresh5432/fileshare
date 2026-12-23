//! Synced documents as automerge CRDTs (spec: sync documents, WP-17).
//!
//! Two kinds share one shape. A **note** holds a title and a text body. A **folder**
//! holds a title and a map from relative path to file entry (size, content hash,
//! the share that carries the body); file bodies move as ordinary shares. Every
//! device applies edits locally and exchanges the resulting change batches; any order
//! and any repetition of batches converges to the same document.
//!
//! This crate knows nothing about keys or transport: `sharely-core` encrypts change
//! batches before they leave the device and only feeds batches from the user's own
//! devices into `apply`.

use anyhow::{Context, Result, bail, ensure};
use automerge::transaction::Transactable;
use automerge::{
    AutoCommit, ChangeHash, LoadOptions, ObjId, ObjType, ROOT, ReadDoc, ScalarValue, TextEncoding,
    Value,
};
use std::collections::BTreeMap;

const KIND: &str = "kind";
const TITLE: &str = "title";
const BODY: &str = "body";
const FILES: &str = "files";
const DELETED: &str = "deleted";
const MAX_TITLE_CHARS: usize = 200;
const MAX_PATH_BYTES: usize = 1024;
/// Every automerge chunk (document, change, compressed change) starts with this.
const AUTOMERGE_MAGIC: [u8; 4] = [0x85, 0x6f, 0x4a, 0x83];
/// Text positions count Unicode scalar values on every platform.
const ENCODING: TextEncoding = TextEncoding::UnicodeCodePoint;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocKind {
    Note,
    Folder,
}

impl DocKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::Folder => "folder",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "note" => Some(Self::Note),
            "folder" => Some(Self::Folder),
            _ => None,
        }
    }
}

/// One file in a synced folder. The body is not in the document: it is kept on
/// the server (`kept`), or moves as a share, which `share_id` names once sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub size: u64,
    /// BLAKE3 of the plaintext, so a device can tell whether its copy is current.
    pub content_hash: [u8; 32],
    pub share_id: Option<[u8; 16]>,
    /// Where the account keeps the encrypted body on the server, and its key.
    pub kept: Option<KeptBody>,
    /// Seconds since the epoch, from the editing device's clock; for display only.
    pub modified: u64,
}

/// A folder file's body kept on the server: the kept file's id, the key its
/// chunks are encrypted with, and the chunk size. Only devices that can read the
/// folder learn the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptBody {
    pub file_id: [u8; 16],
    pub key: [u8; 32],
    pub chunk_size: u32,
}

pub struct Document {
    doc: AutoCommit,
    /// Heads already handed out by `take_changes` (or loaded, or received).
    sent: Vec<ChangeHash>,
}

impl Document {
    /// A new document. Each `Document` edits under a fresh random actor, so a device
    /// that loses local state never reuses its old sequence numbers.
    pub fn create(kind: DocKind, title: &str) -> Result<Self> {
        let mut doc = AutoCommit::new_with_encoding(ENCODING);
        doc.put(ROOT, KIND, kind.as_str())?;
        doc.put(ROOT, TITLE, clean_title(title)?)?;
        match kind {
            DocKind::Note => {
                doc.put_object(ROOT, BODY, ObjType::Text)?;
            }
            DocKind::Folder => {
                doc.put_object(ROOT, FILES, ObjType::Map)?;
            }
        }
        Ok(Self {
            doc,
            sent: Vec::new(),
        })
    }

    /// A document known only from change batches received from other devices.
    pub fn empty() -> Self {
        Self {
            doc: AutoCommit::new_with_encoding(ENCODING),
            sent: Vec::new(),
        }
    }

    /// Load a saved document (`save`) to keep editing it.
    pub fn load(bytes: &[u8]) -> Result<Self> {
        let mut doc =
            AutoCommit::load_with_options(bytes, LoadOptions::new().text_encoding(ENCODING))
                .context("invalid document")?;
        let sent = doc.get_heads();
        Ok(Self { doc, sent })
    }

    /// The whole document, compacted. Also the payload of a snapshot.
    pub fn save(&mut self) -> Vec<u8> {
        self.doc.save()
    }

    /// Changes made since the last call (or since creation or load), to send to the
    /// other devices. Empty when nothing changed.
    pub fn take_changes(&mut self) -> Vec<u8> {
        let changes = self.doc.save_after(&self.sent);
        self.sent = self.doc.get_heads();
        changes
    }

    /// Merge a change batch or snapshot from another device. Batches may arrive in any
    /// order or more than once; ones whose dependencies are missing wait inside the
    /// document until they arrive.
    pub fn apply(&mut self, changes: &[u8]) -> Result<()> {
        // automerge skips input it does not recognise; refuse it instead.
        ensure!(
            changes.starts_with(&AUTOMERGE_MAGIC),
            "invalid change batch"
        );
        self.doc
            .load_incremental(changes)
            .context("invalid change batch")?;
        // What we received is not ours to send on.
        self.sent = self.doc.get_heads();
        Ok(())
    }

    /// `None` until the batch that created the document has arrived.
    pub fn kind(&self) -> Option<DocKind> {
        match self.doc.get(ROOT, KIND).ok()?? {
            (Value::Scalar(value), _) => match value.as_ref() {
                ScalarValue::Str(text) => DocKind::parse(text),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn title(&self) -> String {
        self.string(&ROOT, TITLE).unwrap_or_default()
    }

    pub fn set_title(&mut self, title: &str) -> Result<()> {
        self.doc.put(ROOT, TITLE, clean_title(title)?)?;
        Ok(())
    }

    /// Deleted documents stay deleted on every device: deletion is itself an edit.
    pub fn is_deleted(&self) -> bool {
        matches!(
            self.doc.get(ROOT, DELETED),
            Ok(Some((Value::Scalar(value), _))) if matches!(value.as_ref(), ScalarValue::Boolean(true))
        )
    }

    pub fn delete(&mut self) -> Result<()> {
        self.doc.put(ROOT, DELETED, true)?;
        Ok(())
    }

    // Notes.

    pub fn text(&self) -> Result<String> {
        let body = self.object(BODY, DocKind::Note)?;
        Ok(self.doc.text(&body)?)
    }

    /// Replace the body, recording the difference as edits so concurrent edits elsewhere
    /// in the text are kept.
    pub fn set_text(&mut self, text: &str) -> Result<()> {
        let body = self.object(BODY, DocKind::Note)?;
        self.doc.update_text(&body, text)?;
        Ok(())
    }

    /// Save what the user made of `base`, the text their editor started from. Edits
    /// that reached the body since then are kept: only the user's own are applied.
    /// Saving the same text again changes nothing.
    pub fn save_text(&mut self, base: &str, text: &str) -> Result<()> {
        let now = self.text()?;
        if text == base || text == now {
            return Ok(());
        }
        if now == base {
            return self.set_text(text);
        }
        self.set_text(&merge_texts(base, &now, text)?)
    }

    /// Insert and delete at a position in characters (Unicode scalar values).
    pub fn splice_text(&mut self, position: usize, delete: usize, insert: &str) -> Result<()> {
        let body = self.object(BODY, DocKind::Note)?;
        let length = self.doc.text(&body)?.chars().count();
        ensure!(
            position <= length && delete <= length - position,
            "edit is outside the text"
        );
        let delete = isize::try_from(delete)?;
        self.doc.splice_text(&body, position, delete, insert)?;
        Ok(())
    }

    // Folders.

    pub fn files(&self) -> Result<BTreeMap<String, FileEntry>> {
        let files = self.object(FILES, DocKind::Folder)?;
        let mut entries = BTreeMap::new();
        for item in self.doc.map_range(&files, ..) {
            let path = item.key.to_string();
            if let Some(entry) = self.read_entry(&item.id())? {
                entries.insert(path, entry);
            }
        }
        Ok(entries)
    }

    pub fn file(&self, path: &str) -> Result<Option<FileEntry>> {
        let files = self.object(FILES, DocKind::Folder)?;
        match self.doc.get(&files, path)? {
            Some((Value::Object(ObjType::Map), id)) => self.read_entry(&id),
            _ => Ok(None),
        }
    }

    /// Contents other devices saved at `path` at the same moment as the entry `file`
    /// returns, which lost to it. Empty again once the path is written anew.
    pub fn lost_file_hashes(&self, path: &str) -> Result<Vec<[u8; 32]>> {
        let files = self.object(FILES, DocKind::Folder)?;
        let Some(current) = self.file(path)? else {
            return Ok(Vec::new());
        };
        let mut lost = Vec::new();
        for (value, id) in self.doc.get_all(&files, path)? {
            if matches!(value, Value::Object(ObjType::Map))
                && let Some(entry) = self.read_entry(&id)?
                && entry.content_hash != current.content_hash
            {
                lost.push(entry.content_hash);
            }
        }
        Ok(lost)
    }

    /// Add or replace a file. Two devices writing the same path at once resolve to the
    /// same one of the two entries everywhere.
    pub fn put_file(&mut self, path: &str, entry: &FileEntry) -> Result<()> {
        check_path(path)?;
        let files = self.object(FILES, DocKind::Folder)?;
        let file = self.doc.put_object(&files, path, ObjType::Map)?;
        self.doc.put(&file, "size", entry.size)?;
        self.doc.put(
            &file,
            "hash",
            ScalarValue::Bytes(entry.content_hash.to_vec()),
        )?;
        if let Some(share_id) = entry.share_id {
            self.doc
                .put(&file, "share", ScalarValue::Bytes(share_id.to_vec()))?;
        }
        if let Some(kept) = &entry.kept {
            self.doc
                .put(&file, "kept", ScalarValue::Bytes(kept.file_id.to_vec()))?;
            self.doc
                .put(&file, "kept_key", ScalarValue::Bytes(kept.key.to_vec()))?;
            self.doc
                .put(&file, "kept_chunk", u64::from(kept.chunk_size))?;
        }
        self.doc.put(&file, "modified", entry.modified)?;
        Ok(())
    }

    pub fn remove_file(&mut self, path: &str) -> Result<bool> {
        let files = self.object(FILES, DocKind::Folder)?;
        if self.doc.get(&files, path)?.is_none() {
            return Ok(false);
        }
        self.doc.delete(&files, path)?;
        Ok(true)
    }

    fn object(&self, key: &str, kind: DocKind) -> Result<ObjId> {
        ensure!(
            self.kind() == Some(kind),
            "document is not a {}",
            kind.as_str()
        );
        match self.doc.get(ROOT, key)? {
            Some((Value::Object(_), id)) => Ok(id),
            _ => bail!("document is missing its {key}"),
        }
    }

    fn string(&self, object: &ObjId, key: &str) -> Option<String> {
        match self.doc.get(object, key).ok()?? {
            (Value::Scalar(value), _) => match value.as_ref() {
                ScalarValue::Str(text) => Some(text.to_string()),
                _ => None,
            },
            _ => None,
        }
    }

    fn scalar(&self, object: &ObjId, key: &str) -> Result<Option<ScalarValue>> {
        Ok(match self.doc.get(object, key)? {
            Some((Value::Scalar(value), _)) => Some(value.into_owned()),
            _ => None,
        })
    }

    fn read_entry(&self, file: &ObjId) -> Result<Option<FileEntry>> {
        let uint = |value: Option<ScalarValue>| match value {
            Some(ScalarValue::Uint(n)) => Some(n),
            Some(ScalarValue::Int(n)) => u64::try_from(n).ok(),
            _ => None,
        };
        let bytes = |value: Option<ScalarValue>| match value {
            Some(ScalarValue::Bytes(bytes)) => Some(bytes),
            _ => None,
        };
        let (Some(size), Some(hash), Some(modified)) = (
            uint(self.scalar(file, "size")?),
            bytes(self.scalar(file, "hash")?).and_then(|b| <[u8; 32]>::try_from(b).ok()),
            uint(self.scalar(file, "modified")?),
        ) else {
            return Ok(None);
        };
        let share_id = bytes(self.scalar(file, "share")?).and_then(|b| b.try_into().ok());
        let kept = match (
            bytes(self.scalar(file, "kept")?).and_then(|b| <[u8; 16]>::try_from(b).ok()),
            bytes(self.scalar(file, "kept_key")?).and_then(|b| <[u8; 32]>::try_from(b).ok()),
            uint(self.scalar(file, "kept_chunk")?).and_then(|n| u32::try_from(n).ok()),
        ) {
            (Some(file_id), Some(key), Some(chunk_size)) if chunk_size > 0 => Some(KeptBody {
                file_id,
                key,
                chunk_size,
            }),
            _ => None,
        };
        Ok(Some(FileEntry {
            size,
            content_hash: hash,
            share_id,
            kept,
            modified,
        }))
    }
}

fn clean_title(title: &str) -> Result<String> {
    let title = title.trim();
    ensure!(
        title.chars().count() <= MAX_TITLE_CHARS && !title.chars().any(char::is_control),
        "invalid title"
    );
    Ok(title.to_owned())
}

/// Relative, `/`-separated, without empty, `.` or `..` parts.
pub fn check_path(path: &str) -> Result<()> {
    ensure!(
        !path.is_empty()
            && path.len() <= MAX_PATH_BYTES
            && !path.chars().any(|c| c.is_control() || c == '\\')
            && path
                .split('/')
                .all(|part| !part.is_empty() && part != "." && part != ".."),
        "invalid path {path:?}"
    );
    Ok(())
}

/// Both changes to `base`. Two insertions at one place are both kept, in either order.
fn merge_texts(base: &str, theirs: &str, mine: &str) -> Result<String> {
    // A document made only for this: the real one's history does not say which of its
    // versions the editor showed.
    let mut start = AutoCommit::new_with_encoding(ENCODING);
    let body = start.put_object(ROOT, BODY, ObjType::Text)?;
    start.splice_text(&body, 0, 0, base)?;
    let mut merged = start.fork();
    merged.update_text(&body, theirs)?;
    let mut other = start.fork();
    other.update_text(&body, mine)?;
    merged.merge(&mut other)?;
    Ok(merged.text(&body)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(n: u64) -> FileEntry {
        FileEntry {
            size: n,
            content_hash: [n as u8; 32],
            share_id: n.is_multiple_of(2).then_some([n as u8; 16]),
            kept: n.is_multiple_of(3).then_some(KeptBody {
                file_id: [n as u8; 16],
                key: [(n as u8).wrapping_add(1); 32],
                chunk_size: 65_536,
            }),
            modified: 1_700_000_000 + n,
        }
    }

    #[test]
    fn saving_a_note_keeps_what_changed_since_it_was_opened() {
        let saved = |base: &str, now: &str, mine: &str| {
            let mut note = Document::create(DocKind::Note, "N").unwrap();
            note.set_text(now).unwrap();
            note.save_text(base, mine).unwrap();
            // As after a sync that failed and a second tap on Save.
            let once = note.text().unwrap();
            if once == mine {
                note.save_text(base, mine).unwrap();
                assert_eq!(note.text().unwrap(), once);
            }
            once
        };
        assert_eq!(saved("a", "a", "a b"), "a b");
        assert_eq!(saved("a", "a b", "a"), "a b", "nothing typed");
        assert_eq!(
            saved("milk\neggs", "milk\neggs\ntea", "oat milk\neggs"),
            "oat milk\neggs\ntea"
        );
        assert_eq!(saved("milk\neggs", "milk\neggs\ntea", "milk"), "milk\ntea");
        assert_eq!(
            saved("un café 🍞", "un café 🍞🧀", "deux cafés 🍞"),
            "deux cafés 🍞🧀"
        );
        // The user changed two places, and the other device one between them.
        assert_eq!(
            saved("1\n2\n3", "1\n2 b\n3", "1 a\n2\n3 c"),
            "1 a\n2 b\n3 c"
        );
        let same_place = saved("", "theirs", "mine");
        assert!(
            ["theirsmine", "minetheirs"].contains(&&*same_place),
            "{same_place}"
        );
    }

    #[test]
    fn a_file_that_lost_to_a_concurrent_one_is_reported_until_rewritten() {
        let mut a = Document::create(DocKind::Folder, "F").unwrap();
        a.put_file("x", &entry(1)).unwrap();
        let mut b = Document::load(&a.save()).unwrap();
        a.take_changes();
        assert!(a.lost_file_hashes("x").unwrap().is_empty());
        a.put_file("x", &entry(2)).unwrap();
        b.put_file("x", &entry(3)).unwrap();
        let (from_a, from_b) = (a.take_changes(), b.take_changes());
        a.apply(&from_b).unwrap();
        b.apply(&from_a).unwrap();
        let won = a.file("x").unwrap().unwrap().content_hash;
        let lost = if won == [2; 32] { [3; 32] } else { [2; 32] };
        assert_eq!(a.lost_file_hashes("x").unwrap(), [lost]);
        assert_eq!(b.lost_file_hashes("x").unwrap(), [lost]);
        a.put_file("x", &entry(4)).unwrap();
        assert!(a.lost_file_hashes("x").unwrap().is_empty());
        assert!(a.lost_file_hashes("absent").unwrap().is_empty());
    }

    /// Three replicas of one document, as three devices would hold it.
    fn replicas(kind: DocKind) -> (Document, Document, Document) {
        let mut a = Document::create(kind, "Shared").unwrap();
        let first = a.take_changes();
        let mut b = Document::empty();
        let mut c = Document::empty();
        b.apply(&first).unwrap();
        c.apply(&first).unwrap();
        (a, b, c)
    }

    #[test]
    fn concurrent_note_edits_on_three_devices_converge() {
        let (mut a, mut b, mut c) = replicas(DocKind::Note);
        a.set_text("The quick fox").unwrap();
        let base = a.take_changes();
        b.apply(&base).unwrap();
        c.apply(&base).unwrap();

        // Each device edits a different part at the same time.
        a.splice_text(4, 0, "very ").unwrap();
        b.set_text("The quick brown fox").unwrap();
        c.splice_text(13, 0, " jumps").unwrap();
        c.set_title("Fox notes").unwrap();
        let batches = [a.take_changes(), b.take_changes(), c.take_changes()];

        // Delivered in different orders, some twice.
        for (doc, order) in [
            (&mut a, [1, 2, 1]),
            (&mut b, [2, 0, 0]),
            (&mut c, [0, 1, 0]),
        ] {
            for index in order {
                doc.apply(&batches[index]).unwrap();
            }
        }
        let text = a.text().unwrap();
        assert_eq!(text, "The very quick brown fox jumps");
        assert_eq!(b.text().unwrap(), text);
        assert_eq!(c.text().unwrap(), text);
        assert_eq!(
            (a.title(), b.title()),
            ("Fox notes".into(), "Fox notes".into())
        );
        assert!(a.splice_text(100, 0, "x").is_err());
        assert!(a.files().is_err(), "a note has no files");
    }

    #[test]
    fn folders_of_a_thousand_files_converge() {
        let (mut a, mut b, mut c) = replicas(DocKind::Folder);
        for n in 0..1000 {
            a.put_file(&format!("photos/2026/img_{n:04}.jpg"), &entry(n))
                .unwrap();
        }
        let added = a.take_changes();
        b.apply(&added).unwrap();
        c.apply(&added).unwrap();
        assert_eq!(b.files().unwrap().len(), 1000);

        // Concurrently: a edits, b removes, c adds and writes a path a also writes.
        a.put_file("photos/2026/img_0001.jpg", &entry(5001))
            .unwrap();
        a.put_file("docs/report.pdf", &entry(7)).unwrap();
        assert!(b.remove_file("photos/2026/img_0002.jpg").unwrap());
        assert!(!b.remove_file("nope").unwrap());
        c.put_file("docs/report.pdf", &entry(8)).unwrap();
        c.put_file("music/song.mp3", &entry(9)).unwrap();
        let batches = [a.take_changes(), b.take_changes(), c.take_changes()];
        for doc in [&mut a, &mut b, &mut c] {
            for batch in batches.iter().rev() {
                doc.apply(batch).unwrap();
            }
        }
        let files = a.files().unwrap();
        assert_eq!(files, b.files().unwrap());
        assert_eq!(files, c.files().unwrap());
        assert_eq!(files.len(), 1000 - 1 + 2);
        assert_eq!(files["photos/2026/img_0001.jpg"], entry(5001));
        assert!(!files.contains_key("photos/2026/img_0002.jpg"));
        let report = &files["docs/report.pdf"];
        assert!(*report == entry(7) || *report == entry(8));
        assert_eq!(a.file("music/song.mp3").unwrap(), Some(entry(9)));

        // A snapshot restores everything on a new device.
        let snapshot = a.save();
        let mut d = Document::empty();
        d.apply(&snapshot).unwrap();
        assert_eq!(d.files().unwrap(), files);
        let mut reloaded = Document::load(&snapshot).unwrap();
        assert_eq!(reloaded.kind(), Some(DocKind::Folder));
        // Loading is not an edit: only new edits are handed out.
        assert!(reloaded.take_changes().is_empty());
        reloaded.remove_file("music/song.mp3").unwrap();
        let removal = reloaded.take_changes();
        assert!(!removal.is_empty() && removal.len() < snapshot.len() / 10);
        d.apply(&removal).unwrap();
        assert_eq!(d.files().unwrap().len(), files.len() - 1);
    }

    #[test]
    fn paths_titles_and_deletion_are_checked() {
        let (mut a, mut b, _) = replicas(DocKind::Folder);
        for bad in ["", "/abs", "a//b", "a/../b", "./a", "a\\b", "a/\n"] {
            assert!(a.put_file(bad, &entry(1)).is_err(), "{bad:?}");
        }
        assert!(a.set_title("bad\u{7}title").is_err());
        assert!(a.set_text("x").is_err(), "a folder has no text");
        a.delete().unwrap();
        b.apply(&a.take_changes()).unwrap();
        assert!(b.is_deleted());
        assert!(b.apply(b"not automerge").is_err());
        let mut unknown = Document::empty();
        assert_eq!(unknown.kind(), None);
        assert!(unknown.take_changes().is_empty());
    }
}
