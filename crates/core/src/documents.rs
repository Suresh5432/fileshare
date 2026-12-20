//! Synced documents (notes and folders) between a user's own devices (WP-17).
//!
//! Each edit produces an automerge change batch (`sync::Document`). The batch is
//! encrypted like a clipboard item: one chunk under a fresh key, wrapped to every
//! active device of the account (this one included, so a device that loses its
//! local copy can rebuild it from the server), in a header of kind
//! `SyncOp { doc }` signed by this device. Ops wait in a local outbox until the app
//! has posted them; the server orders and stores them without reading them.
//!
//! A snapshot is the whole document as one op. The server drops the ops it covers,
//! which is how history is compacted, and new devices read the document from it:
//! ops sealed before a device joined were not wrapped to it, so `set_own_chain`
//! queues a snapshot of every document whenever the account gains a device.

use anyhow::{Context, Result, ensure};
use crypto::chain::DeviceSet;
use crypto::keys::{DeviceKeys, DevicePublicKeys};
use crypto::{decrypt_chunk, encrypt_chunk, random_key};
use proto::{CipherId, DocId, ShareHeader, ShareKind, SyncOpItem};
pub use store::PendingSyncOp;
pub use sync::{DocKind, Document, FileEntry, KeptBody, check_path};
use zeroize::Zeroizing;

use crate::account::UnknownSender;
use crate::{ShareEngine, envelope, now};

/// Largest change batch or snapshot sent as one op (automerge bytes).
pub const MAX_OP_BYTES: usize = 1536 * 1024;
const SYNC_CURSOR: &str = "sync.cursor";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentInfo {
    pub doc_id: DocId,
    /// `None` until the op that created the document has arrived.
    pub kind: Option<DocKind>,
    pub title: String,
    pub last_op_seq: u64,
}

/// What `accept_sync_op` did with an op.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpOutcome {
    Applied,
    /// Not newer than the last op applied to this document.
    AlreadyApplied,
    /// Unusable (not addressed to this device, undecryptable, malformed); recorded
    /// as seen. Ops sealed before this device joined are skipped this way and arrive
    /// in the next snapshot.
    Skipped(String),
}

impl ShareEngine {
    pub fn create_document(&self, me: &DeviceKeys, kind: DocKind, title: &str) -> Result<DocId> {
        let set = self.own_set()?;
        let mut doc = Document::create(kind, title)?;
        let mut doc_id = [0u8; 16];
        doc_id.copy_from_slice(&random_key()[..16]);
        let changes = doc.take_changes();
        self.store.save_sync_doc(&doc_id, &doc.save(), 0)?;
        self.queue_op(me, &set, &doc_id, &changes, None)?;
        Ok(doc_id)
    }

    /// Edit a document and queue the resulting changes for the other devices.
    pub fn edit_document<T>(
        &self,
        me: &DeviceKeys,
        doc_id: &DocId,
        edit: impl FnOnce(&mut Document) -> Result<T>,
    ) -> Result<T> {
        let set = self.own_set()?;
        let (state, seq) = self
            .store
            .load_sync_doc(doc_id)?
            .context("unknown document")?;
        let mut doc = Document::load(&state)?;
        ensure!(doc.kind().is_some(), "document has not arrived yet");
        ensure!(!doc.is_deleted(), "document was deleted");
        let result = edit(&mut doc)?;
        let changes = doc.take_changes();
        if !changes.is_empty() {
            // Saved first: if queueing fails the edit is still here, and the next
            // snapshot carries it.
            self.store.save_sync_doc(doc_id, &doc.save(), seq)?;
            self.queue_op(me, &set, doc_id, &changes, None)?;
        }
        Ok(result)
    }

    /// The current state of a document, to read.
    pub fn document(&self, doc_id: &DocId) -> Result<Document> {
        let (state, _) = self
            .store
            .load_sync_doc(doc_id)?
            .context("unknown document")?;
        Document::load(&state)
    }

    /// Documents that have not been deleted.
    pub fn documents(&self) -> Result<Vec<DocumentInfo>> {
        let mut documents = Vec::new();
        for doc_id in self.store.sync_doc_ids()? {
            let Some((state, last_op_seq)) = self.store.load_sync_doc(&doc_id)? else {
                continue;
            };
            let doc = Document::load(&state)?;
            if doc.is_deleted() {
                continue;
            }
            documents.push(DocumentInfo {
                doc_id,
                kind: doc.kind(),
                title: doc.title(),
                last_op_seq,
            });
        }
        Ok(documents)
    }

    /// The kept files that some folder on this device still lists. Files of
    /// deleted folders are not listed.
    pub fn referenced_kept_files(&self) -> Result<std::collections::BTreeSet<[u8; 16]>> {
        let mut referenced = std::collections::BTreeSet::new();
        for info in self.documents()? {
            if info.kind != Some(DocKind::Folder) {
                continue;
            }
            for entry in self.document(&info.doc_id)?.files()?.into_values() {
                if let Some(kept) = entry.kept {
                    referenced.insert(kept.file_id);
                }
            }
        }
        Ok(referenced)
    }

    /// Delete a document on every device. The deletion is itself an edit, so it
    /// reaches devices that are offline now.
    pub fn delete_document(&self, me: &DeviceKeys, doc_id: &DocId) -> Result<()> {
        self.edit_document(me, doc_id, |doc| doc.delete())
    }

    /// Queue a snapshot that replaces the document's history on the server. Apps run
    /// this about monthly per document (spec: compaction monthly).
    pub fn compact_document(&self, me: &DeviceKeys, doc_id: &DocId) -> Result<()> {
        let set = self.own_set()?;
        self.queue_snapshot(me, &set, doc_id)
    }

    pub(crate) fn snapshot_all_documents(&self, me: &DeviceKeys, set: &DeviceSet) -> Result<()> {
        for doc_id in self.store.sync_doc_ids()? {
            self.queue_snapshot(me, set, &doc_id)?;
        }
        Ok(())
    }

    fn queue_snapshot(&self, me: &DeviceKeys, set: &DeviceSet, doc_id: &DocId) -> Result<()> {
        let (state, seq) = self
            .store
            .load_sync_doc(doc_id)?
            .context("unknown document")?;
        let mut doc = Document::load(&state)?;
        if doc.kind().is_none() {
            return Ok(());
        }
        // A copy that skipped ops may lack their changes: it can still give new
        // devices a snapshot, but must not delete the history it does not hold.
        let through = (!self.store.sync_doc_skipped(doc_id)?).then_some(seq);
        self.queue_op(me, set, doc_id, &doc.save(), through)
    }

    /// Ops to post, oldest first: `POST /v1/sync/docs/{doc_id}/ops` with the item as
    /// the body (and `?snapshot_through=` for snapshots), then `mark_sync_op_posted`.
    pub fn pending_sync_ops(&self) -> Result<Vec<PendingSyncOp>> {
        self.store.pending_sync_ops()
    }

    pub fn mark_sync_op_posted(&self, id: i64) -> Result<bool> {
        self.store.remove_sync_op(id)
    }

    /// Newest sequence of a document applied here: the `after` for fetching its ops.
    pub fn document_last_seq(&self, doc_id: &DocId) -> Result<u64> {
        Ok(self
            .store
            .load_sync_doc(doc_id)?
            .map(|(_, seq)| seq)
            .unwrap_or_default())
    }

    /// Account-wide position in `GET /v1/sync/changes`, kept for the app.
    pub fn sync_cursor(&self) -> Result<u64> {
        Ok(match self.store.setting(SYNC_CURSOR)? {
            Some(value) => value.parse().context("stored sync cursor")?,
            None => 0,
        })
    }

    pub fn set_sync_cursor(&self, cursor: u64) -> Result<()> {
        self.store.set_setting(SYNC_CURSOR, &cursor.to_string())
    }

    /// Apply an op the server delivered for `doc_id` with sequence `seq`. Unknown
    /// documents are created. `UnknownSender` is returned as an error and nothing is
    /// recorded, so the op can be offered again after a chain refresh.
    pub fn accept_sync_op(
        &self,
        me: &DeviceKeys,
        doc_id: &DocId,
        seq: u64,
        item: &[u8],
    ) -> Result<OpOutcome> {
        let set = self.own_set()?;
        let existing = self.store.load_sync_doc(doc_id)?;
        if let Some((_, last)) = &existing
            && seq <= *last
        {
            return Ok(OpOutcome::AlreadyApplied);
        }
        let mut doc = match &existing {
            Some((state, _)) => Document::load(state)?,
            None => Document::empty(),
        };
        let outcome = match self.open_op(me, &set, doc_id, item) {
            Err(error) if error.is::<UnknownSender>() => return Err(error),
            Err(error) => OpOutcome::Skipped(error.to_string()),
            Ok(changes) => match doc.apply(&changes) {
                Ok(()) => OpOutcome::Applied,
                Err(error) => OpOutcome::Skipped(error.to_string()),
            },
        };
        self.store.save_sync_doc(doc_id, &doc.save(), seq)?;
        if matches!(outcome, OpOutcome::Skipped(_)) {
            self.store.mark_sync_doc_skipped(doc_id)?;
        }
        Ok(outcome)
    }

    /// Record op `seq` of `doc_id` as seen without applying it, for an op
    /// `accept_sync_op` cannot open even after a chain refresh (its sender was
    /// revoked). The document is marked as missing history, like any skipped op.
    pub fn skip_sync_op(&self, doc_id: &DocId, seq: u64) -> Result<()> {
        let (state, last) = match self.store.load_sync_doc(doc_id)? {
            Some(existing) => existing,
            None => (Document::empty().save(), 0),
        };
        if seq > last {
            self.store.save_sync_doc(doc_id, &state, seq)?;
            self.store.mark_sync_doc_skipped(doc_id)?;
        }
        Ok(())
    }

    fn open_op(
        &self,
        me: &DeviceKeys,
        set: &DeviceSet,
        doc_id: &DocId,
        item: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>> {
        let SyncOpItem { header, ciphertext } =
            proto::decode(item).context("invalid document op")?;
        ensure!(
            header.kind == ShareKind::SyncOp { doc: *doc_id }
                && header.chunk_count == 1
                && header.cipher == CipherId::ChaCha20Poly1305,
            "not an op of this document"
        );
        let sender = set.public_keys(&header.sender).ok_or(UnknownSender)?;
        let key = envelope::open_header(&header, me, &sender)?;
        decrypt_chunk(&key, &header.id, 0, true, &ciphertext)
            .map_err(|_| anyhow::anyhow!("document op could not be decrypted"))
    }

    fn queue_op(
        &self,
        me: &DeviceKeys,
        set: &DeviceSet,
        doc_id: &DocId,
        changes: &[u8],
        snapshot_through: Option<u64>,
    ) -> Result<()> {
        ensure!(
            changes.len() <= MAX_OP_BYTES,
            "document change is too large to sync"
        );
        ensure!(
            set.is_active(&me.public().device_id()),
            "this device has been revoked"
        );
        let recipients: Vec<DevicePublicKeys> = set
            .active
            .keys()
            .filter_map(|device_id| set.public_keys(device_id))
            .collect();
        let key = Zeroizing::new(random_key());
        let mut id = [0u8; 16];
        id.copy_from_slice(&random_key()[..16]);
        let (ciphertext, _) =
            encrypt_chunk(&key, &id, 0, true, changes).map_err(anyhow::Error::msg)?;
        let created_at = now();
        let mut header = ShareHeader {
            id,
            kind: ShareKind::SyncOp { doc: *doc_id },
            manifest: String::new(),
            cipher: CipherId::ChaCha20Poly1305,
            chunk_size: u32::try_from(changes.len())?,
            chunk_count: 1,
            sender: me.public().device_id(),
            recipients: Vec::new(),
            // Ops do not expire; the server keeps them until a snapshot covers them.
            created_at,
            expires_at: created_at,
            signature: Vec::new(),
        };
        envelope::seal_header(&mut header, me, &recipients, &key)?;
        let item = proto::encode(&SyncOpItem { header, ciphertext })?;
        self.store.queue_sync_op(doc_id, &item, snapshot_through)?;
        Ok(())
    }

    fn own_set(&self) -> Result<DeviceSet> {
        self.own_devices()?
            .context("this device has not joined an account")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crypto::chain::{append, device_record, genesis, possession_proof, verify_chain};
    use proto::{ChainEntry, ChainOp};

    struct Device {
        engine: ShareEngine,
        keys: DeviceKeys,
        dir: std::path::PathBuf,
    }

    impl Drop for Device {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn device(name: &str) -> Device {
        let dir = std::env::temp_dir().join(format!("sharely-docs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let engine = ShareEngine::open(dir.join("db.sqlite")).unwrap();
        let keys = engine
            .load_or_create_identity(
                name,
                |seed| Ok(seed.to_vec()),
                |sealed| Ok(Zeroizing::new(sealed.to_vec())),
            )
            .unwrap()
            .keys;
        Device { engine, keys, dir }
    }

    fn add(chain: &mut Vec<ChainEntry>, signer: &DeviceKeys, new: &DeviceKeys) {
        let user_id = verify_chain(chain).unwrap().user_id;
        let device = device_record(new, "device");
        let possession = possession_proof(new, &user_id, &device).unwrap();
        let op = ChainOp::Add { device, possession };
        chain.push(append(chain, signer, op, 2).unwrap());
    }

    /// A stand-in for the server: a numbered log of posted ops per document. Like
    /// the server's sequence, numbers only grow.
    #[derive(Default)]
    struct Log(Vec<(DocId, u64, Vec<u8>)>, u64);

    impl Log {
        fn post_all(&mut self, device: &Device) {
            for op in device.engine.pending_sync_ops().unwrap() {
                if let Some(through) = op.snapshot_through {
                    self.0
                        .retain(|(doc, seq, _)| *doc != op.doc_id || *seq > through);
                }
                self.1 += 1;
                self.0.push((op.doc_id, self.1, op.item));
                assert!(device.engine.mark_sync_op_posted(op.id).unwrap());
            }
        }

        fn deliver(&self, device: &Device) -> Vec<OpOutcome> {
            let mut outcomes = Vec::new();
            for (doc, seq, item) in &self.0 {
                outcomes.push(
                    device
                        .engine
                        .accept_sync_op(&device.keys, doc, *seq, item)
                        .unwrap(),
                );
            }
            outcomes
        }
    }

    #[test]
    fn three_devices_edit_concurrently_and_converge() {
        let devices = [device("a"), device("b"), device("c")];
        let mut chain = vec![genesis(&devices[0].keys, "a", 1).unwrap()];
        add(&mut chain, &devices[0].keys, &devices[1].keys);
        add(&mut chain, &devices[0].keys, &devices[2].keys);
        for device in &devices {
            device.engine.set_own_chain(&device.keys, &chain).unwrap();
        }
        let [a, b, c] = &devices;
        let mut log = Log::default();

        let note = a
            .engine
            .create_document(&a.keys, DocKind::Note, "Plans")
            .unwrap();
        a.engine
            .edit_document(&a.keys, &note, |doc| doc.set_text("Buy milk"))
            .unwrap();
        log.post_all(a);
        log.deliver(b);
        log.deliver(c);
        assert_eq!(
            c.engine.document(&note).unwrap().text().unwrap(),
            "Buy milk"
        );

        // All three edit while offline, then sync in different orders.
        a.engine
            .edit_document(&a.keys, &note, |doc| doc.splice_text(0, 0, "Today: "))
            .unwrap();
        b.engine
            .edit_document(&b.keys, &note, |doc| doc.set_text("Buy milk and eggs"))
            .unwrap();
        c.engine
            .edit_document(&c.keys, &note, |doc| doc.set_title("Errands"))
            .unwrap();
        log.post_all(c);
        log.post_all(a);
        log.post_all(b);
        for device in &devices {
            log.deliver(device);
        }
        let texts: Vec<String> = devices
            .iter()
            .map(|d| d.engine.document(&note).unwrap().text().unwrap())
            .collect();
        assert_eq!(texts[0], "Today: Buy milk and eggs");
        assert!(texts.iter().all(|text| *text == texts[0]));
        let infos = b.engine.documents().unwrap();
        assert_eq!(infos.len(), 1);
        assert_eq!(
            (infos[0].kind, infos[0].title.as_str()),
            (Some(DocKind::Note), "Errands")
        );
        // Delivering again changes nothing.
        assert!(
            log.deliver(a)
                .iter()
                .all(|o| *o == OpOutcome::AlreadyApplied)
        );

        a.engine.delete_document(&a.keys, &note).unwrap();
        log.post_all(a);
        log.deliver(c);
        assert!(c.engine.documents().unwrap().is_empty());
        assert!(
            c.engine
                .edit_document(&c.keys, &note, |d| d.set_text("x"))
                .is_err()
        );
    }

    #[test]
    fn a_new_device_reads_documents_from_a_snapshot() {
        let (a, b, late) = (device("a2"), device("b2"), device("late"));
        let mut chain = vec![genesis(&a.keys, "a", 1).unwrap()];
        add(&mut chain, &a.keys, &b.keys);
        a.engine.set_own_chain(&a.keys, &chain).unwrap();
        b.engine.set_own_chain(&b.keys, &chain).unwrap();
        let mut log = Log::default();

        let folder = a
            .engine
            .create_document(&a.keys, DocKind::Folder, "Photos")
            .unwrap();
        a.engine
            .edit_document(&a.keys, &folder, |doc| {
                for n in 0..1000u64 {
                    let entry = FileEntry {
                        size: n,
                        content_hash: [n as u8; 32],
                        share_id: None,
                        kept: None,
                        modified: n,
                    };
                    doc.put_file(&format!("img_{n:04}.jpg"), &entry)?;
                }
                Ok(())
            })
            .unwrap();
        log.post_all(&a);
        log.deliver(&b);
        assert_eq!(
            b.engine.document(&folder).unwrap().files().unwrap().len(),
            1000
        );

        // A device joins. Old ops were not sealed to it, so it skips them...
        add(&mut chain, &a.keys, &late.keys);
        late.engine.set_own_chain(&late.keys, &chain).unwrap();
        let skipped = log.deliver(&late);
        assert!(skipped.iter().all(|o| matches!(o, OpOutcome::Skipped(_))));
        // ...until a device that learns of it queues snapshots, which compact the log.
        b.engine.set_own_chain(&b.keys, &chain).unwrap();
        a.engine.set_own_chain(&a.keys, &chain).unwrap();
        log.post_all(&b);
        assert_eq!(
            log.0.len(),
            1,
            "b's snapshot replaced the history it had applied"
        );
        // a never fetched the log, so its snapshot covers nothing and removes nothing.
        log.post_all(&a);
        assert_eq!(log.0.len(), 2);
        log.deliver(&late);
        assert_eq!(
            late.engine
                .document(&folder)
                .unwrap()
                .files()
                .unwrap()
                .len(),
            1000
        );
        // Nothing new: a chain refresh that adds no device queues nothing.
        late.engine.set_own_chain(&late.keys, &chain).unwrap();
        assert!(late.engine.pending_sync_ops().unwrap().is_empty());
        // The late device skipped history, so its snapshots never delete any.
        late.engine.compact_document(&late.keys, &folder).unwrap();
        let ops = late.engine.pending_sync_ops().unwrap();
        assert_eq!(ops[0].snapshot_through, None);
        b.engine.compact_document(&b.keys, &folder).unwrap();
        assert!(
            b.engine.pending_sync_ops().unwrap()[0]
                .snapshot_through
                .is_some()
        );

        // An op from outside the account asks for a chain refresh and is not recorded.
        let stranger = device("stranger2");
        let other = vec![genesis(&stranger.keys, "s", 1).unwrap()];
        stranger
            .engine
            .set_own_chain(&stranger.keys, &other)
            .unwrap();
        stranger
            .engine
            .create_document(&stranger.keys, DocKind::Note, "x")
            .unwrap();
        let op = stranger.engine.pending_sync_ops().unwrap().remove(0);
        let error = a
            .engine
            .accept_sync_op(&a.keys, &op.doc_id, 99, &op.item)
            .unwrap_err();
        assert!(error.is::<UnknownSender>());
        assert_eq!(a.engine.document_last_seq(&op.doc_id).unwrap(), 0);
        // An op filed under the wrong document is skipped.
        let moved = b.engine.accept_sync_op(&b.keys, &folder, 99, &op.item);
        assert!(moved.is_err() || matches!(moved.unwrap(), OpOutcome::Skipped(_)));
    }
}
