use anyhow::{Context, Result};
use proto::{
    Bitmap, ChainEntry, DeviceId, DeviceRecord, Entitlement, GroupId, RecipientGroup, ShareHeader,
    ShareState, SignedReceipt, UserId,
};
use rusqlite::{Connection, params};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboxState {
    Queued,
    Connecting,
    Sending,
    AwaitingReceipt,
    Done,
    Revoked,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutboxEvent {
    Connect,
    Send,
    AwaitReceipt,
    Receipt,
    Backoff,
    Retry,
    Revoke,
    Fail(String),
}

pub fn transition_outbox(state: OutboxState, event: OutboxEvent) -> OutboxState {
    use OutboxEvent::*;
    use OutboxState::*;

    match (state, event) {
        (_, Revoke) => Revoked,
        (_, Fail(_)) => Failed,
        (Queued, Connect) => Connecting,
        (Queued, Backoff) => Queued,
        (Connecting, Send) => Sending,
        (Connecting, Backoff) => Queued,
        (Sending, AwaitReceipt) => AwaitingReceipt,
        (Sending, Backoff) => Queued,
        (AwaitingReceipt, Receipt) => Done,
        (AwaitingReceipt, Retry) => Queued,
        (Done, _) => Done,
        (Revoked, _) => Revoked,
        (Failed, _) => Failed,
        (state, _) => state,
    }
}

pub struct Store {
    connection: Connection,
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let mut connection = Connection::open(path)?;
        // Take the write lock when a transaction starts. One that reads first and
        // writes later fails at once if another connection wrote in between; this way
        // it waits its turn (the desktop app opens its database more than once).
        connection.set_transaction_behavior(rusqlite::TransactionBehavior::Immediate);
        connection.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA foreign_keys=ON;
             CREATE TABLE IF NOT EXISTS shares (
                 share_id BLOB PRIMARY KEY,
                 role TEXT NOT NULL,
                 header_blob BLOB,
                 index_blob BLOB,
                 sealed_content_key BLOB,
                 source_ref TEXT,
                 state TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS share_chunks (
                 share_id BLOB PRIMARY KEY,
                 bitmap_blob BLOB NOT NULL,
                 ciphertext_hashes_blob BLOB NOT NULL
             );
             CREATE TABLE IF NOT EXISTS outbox (
                 share_id BLOB NOT NULL,
                 recipient_id BLOB NOT NULL,
                 state TEXT NOT NULL,
                 reason TEXT,
                 PRIMARY KEY (share_id, recipient_id)
             );
             CREATE TABLE IF NOT EXISTS recipient_groups (
                 group_id BLOB PRIMARY KEY,
                 name TEXT NOT NULL UNIQUE,
                 created_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS recipient_group_devices (
                 group_id BLOB NOT NULL,
                 device_id BLOB NOT NULL,
                 position INTEGER NOT NULL,
                 PRIMARY KEY (group_id, device_id),
                 FOREIGN KEY (group_id) REFERENCES recipient_groups(group_id) ON DELETE CASCADE
             );
             CREATE TABLE IF NOT EXISTS entitlements (
                 account_id TEXT PRIMARY KEY,
                 entitlement_blob BLOB NOT NULL,
                 updated_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS identity (
                 singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
                 device_id BLOB NOT NULL,
                 sealed_seed BLOB NOT NULL,
                 user_id BLOB,
                 device_name TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS device_chains (
                 user_id BLOB NOT NULL,
                 seq INTEGER NOT NULL,
                 entry_blob BLOB NOT NULL,
                 PRIMARY KEY (user_id, seq)
             );
             CREATE TABLE IF NOT EXISTS contacts (
                 contact_id BLOB PRIMARY KEY,
                 name TEXT NOT NULL,
                 user_id BLOB,
                 verification TEXT NOT NULL,
                 added_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS contact_devices (
                 contact_id BLOB NOT NULL,
                 device_id BLOB NOT NULL UNIQUE,
                 record_blob BLOB NOT NULL,
                 revoked INTEGER NOT NULL DEFAULT 0,
                 PRIMARY KEY (contact_id, device_id),
                 FOREIGN KEY (contact_id) REFERENCES contacts(contact_id) ON DELETE CASCADE
             );
             CREATE TABLE IF NOT EXISTS recipient_group_contacts (
                 group_id BLOB NOT NULL,
                 contact_id BLOB NOT NULL,
                 position INTEGER NOT NULL,
                 PRIMARY KEY (group_id, contact_id),
                 FOREIGN KEY (group_id) REFERENCES recipient_groups(group_id) ON DELETE CASCADE,
                 FOREIGN KEY (contact_id) REFERENCES contacts(contact_id) ON DELETE CASCADE
             );
             CREATE TABLE IF NOT EXISTS seen_signals (
                 signal_hash BLOB PRIMARY KEY,
                 sent_at INTEGER NOT NULL
             );",
        )?;
        migrate(&connection)?;
        let store = Self { connection };
        store.fold_group_devices_into_contacts()?;
        Ok(store)
    }

    /// Groups made before they could hold contacts list device ids. A device that
    /// belongs to a contact becomes that contact as a member, so the group follows
    /// the devices the contact has now. Devices of no contact (this account's own)
    /// stay listed by id. Runs at open and when a contact is saved.
    fn fold_group_devices_into_contacts(&self) -> Result<()> {
        let transaction = self.connection.unchecked_transaction()?;
        transaction.execute_batch(
            "INSERT OR IGNORE INTO recipient_group_contacts (group_id, contact_id, position)
             SELECT g.group_id, d.contact_id, MIN(g.position)
             FROM recipient_group_devices g
             JOIN contact_devices d ON d.device_id = g.device_id
             GROUP BY g.group_id, d.contact_id;
             DELETE FROM recipient_group_devices
             WHERE device_id IN (SELECT device_id FROM contact_devices);",
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn save_share(
        &self,
        header: &ShareHeader,
        role: &str,
        sealed_key: &[u8],
        source_ref: &str,
    ) -> Result<()> {
        let header_blob = postcard::to_allocvec(header).context("encode header")?;
        self.connection.execute(
            "INSERT OR REPLACE INTO shares
             (share_id, role, header_blob, sealed_content_key, source_ref, state)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params!(
                header.id.as_slice(),
                role,
                header_blob,
                sealed_key,
                source_ref,
                "queued"
            ),
        )?;
        let bitmap = postcard::to_allocvec(&Bitmap::new(header.chunk_count))?;
        self.connection.execute(
            "INSERT OR IGNORE INTO share_chunks
             (share_id, bitmap_blob, ciphertext_hashes_blob)
             VALUES (?1, ?2, ?3)",
            params!(header.id.as_slice(), bitmap, Vec::<u8>::new()),
        )?;
        Ok(())
    }

    /// A share this device sent or received, as last saved.
    pub fn load_share(&self, share_id: &[u8; 16]) -> Result<Option<StoredShare>> {
        type Row = (String, Option<Vec<u8>>, Option<Vec<u8>>, Option<String>);
        let row: Option<Row> = self
            .connection
            .query_row(
                "SELECT role, header_blob, sealed_content_key, source_ref
                 FROM shares WHERE share_id=?1",
                params!(share_id.as_slice()),
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        let Some((role, Some(header), Some(sealed_key), source_ref)) = row else {
            return Ok(None);
        };
        Ok(Some(StoredShare {
            role,
            header: postcard::from_bytes(&header).context("decode header")?,
            sealed_key,
            source_ref,
        }))
    }

    /// The ciphertext hash of each chunk, if they were saved.
    pub fn load_chunk_hashes(&self, share_id: &[u8; 16]) -> Result<Option<Vec<[u8; 32]>>> {
        let blob: Option<Vec<u8>> = self
            .connection
            .query_row(
                "SELECT ciphertext_hashes_blob FROM share_chunks WHERE share_id=?1",
                params!(share_id.as_slice()),
                |row| row.get(0),
            )
            .optional()?;
        match blob {
            Some(bytes) if !bytes.is_empty() => Ok(Some(postcard::from_bytes(&bytes)?)),
            _ => Ok(None),
        }
    }

    /// Forget which chunks of a share are held, so they are fetched again.
    pub fn reset_bitmap(&self, share_id: &[u8; 16]) -> Result<()> {
        self.connection.execute(
            "DELETE FROM share_chunks WHERE share_id=?1",
            params!(share_id.as_slice()),
        )?;
        Ok(())
    }

    pub fn save_bitmap(&self, share_id: &[u8; 16], bitmap: &Bitmap) -> Result<()> {
        let blob = postcard::to_allocvec(bitmap)?;
        self.connection.execute(
            "UPDATE share_chunks SET bitmap_blob=?1 WHERE share_id=?2",
            params!(blob, share_id.as_slice()),
        )?;
        Ok(())
    }

    pub fn load_bitmap(&self, share_id: &[u8; 16]) -> Result<Option<Bitmap>> {
        let blob: Option<Vec<u8>> = self
            .connection
            .query_row(
                "SELECT bitmap_blob FROM share_chunks WHERE share_id=?1",
                params!(share_id.as_slice()),
                |row| row.get(0),
            )
            .optional()?;
        blob.map(|bytes| postcard::from_bytes(&bytes).map_err(Into::into))
            .transpose()
    }

    pub fn set_state(&self, share_id: &[u8; 16], state: ShareState) -> Result<()> {
        let value = format!("{state:?}").to_lowercase();
        self.connection.execute(
            "UPDATE shares SET state=?1 WHERE share_id=?2",
            params!(value, share_id.as_slice()),
        )?;
        Ok(())
    }

    pub fn save_chunk_hashes(&self, share_id: &[u8; 16], hashes: &[[u8; 32]]) -> Result<()> {
        let blob = postcard::to_allocvec(hashes)?;
        self.connection.execute(
            "UPDATE share_chunks SET ciphertext_hashes_blob=?1 WHERE share_id=?2",
            params!(blob, share_id.as_slice()),
        )?;
        Ok(())
    }

    pub fn save_index(&self, share_id: &[u8; 16], index: &proto::ChunkIndex) -> Result<()> {
        let blob = postcard::to_allocvec(index)?;
        self.connection.execute(
            "UPDATE shares SET index_blob=?1 WHERE share_id=?2",
            params!(blob, share_id.as_slice()),
        )?;
        Ok(())
    }

    /// Record a signal by hash; false if it was recorded before. Signals sent
    /// before `forget_before` are dropped first: their age alone refuses them.
    pub fn remember_signal(
        &self,
        hash: &[u8; 32],
        sent_at: u64,
        forget_before: u64,
    ) -> Result<bool> {
        self.connection.execute(
            "DELETE FROM seen_signals WHERE sent_at < ?1",
            params!(forget_before as i64),
        )?;
        let added = self.connection.execute(
            "INSERT OR IGNORE INTO seen_signals (signal_hash, sent_at) VALUES (?1, ?2)",
            params!(hash.as_slice(), sent_at as i64),
        )?;
        Ok(added == 1)
    }

    pub fn save_recipient_group(&self, group: &RecipientGroup) -> Result<()> {
        let transaction = self.connection.unchecked_transaction()?;
        transaction.execute(
            "INSERT INTO recipient_groups (group_id, name, created_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(group_id) DO UPDATE SET name=excluded.name",
            params!(group.id.as_slice(), group.name, 0i64),
        )?;
        transaction.execute(
            "DELETE FROM recipient_group_devices WHERE group_id=?1",
            params!(group.id.as_slice()),
        )?;
        for (position, device_id) in group.device_ids.iter().enumerate() {
            transaction.execute(
                "INSERT INTO recipient_group_devices (group_id, device_id, position)
                 VALUES (?1, ?2, ?3)",
                params!(group.id.as_slice(), device_id.as_slice(), position as i64),
            )?;
        }
        transaction.execute(
            "DELETE FROM recipient_group_contacts WHERE group_id=?1",
            params!(group.id.as_slice()),
        )?;
        for (position, contact_id) in group.contact_ids.iter().enumerate() {
            transaction
                .execute(
                    "INSERT INTO recipient_group_contacts (group_id, contact_id, position)
                     VALUES (?1, ?2, ?3)",
                    params!(group.id.as_slice(), contact_id.as_slice(), position as i64),
                )
                .context("a group member must be a saved contact")?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn load_recipient_group(&self, group_id: &GroupId) -> Result<Option<RecipientGroup>> {
        let row: Option<(String,)> = self
            .connection
            .query_row(
                "SELECT name FROM recipient_groups WHERE group_id=?1",
                params!(group_id.as_slice()),
                |row| Ok((row.get(0)?,)),
            )
            .optional()?;
        let Some((name,)) = row else {
            return Ok(None);
        };
        let mut statement = self.connection.prepare(
            "SELECT device_id FROM recipient_group_devices
             WHERE group_id=?1 ORDER BY position",
        )?;
        let device_ids = statement
            .query_map(params!(group_id.as_slice()), |row| {
                let bytes: Vec<u8> = row.get(0)?;
                let mut device_id = [0u8; 16];
                if bytes.len() == 16 {
                    device_id.copy_from_slice(&bytes);
                }
                Ok(device_id)
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut statement = self.connection.prepare(
            "SELECT contact_id FROM recipient_group_contacts
             WHERE group_id=?1 ORDER BY position",
        )?;
        let contact_ids = statement
            .query_map(params!(group_id.as_slice()), |row| row.get::<_, Vec<u8>>(0))?
            .map(|bytes| {
                bytes?
                    .try_into()
                    .map_err(|_| anyhow::anyhow!("stored contact id has the wrong length"))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Some(RecipientGroup {
            id: *group_id,
            name,
            contact_ids,
            device_ids,
        }))
    }

    pub fn list_recipient_groups(&self) -> Result<Vec<RecipientGroup>> {
        let mut statement = self
            .connection
            .prepare("SELECT group_id FROM recipient_groups ORDER BY name")?;
        let ids = statement
            .query_map([], |row| {
                let bytes: Vec<u8> = row.get(0)?;
                let mut group_id = [0u8; 16];
                if bytes.len() == 16 {
                    group_id.copy_from_slice(&bytes);
                }
                Ok(group_id)
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        ids.into_iter()
            .filter_map(|id| self.load_recipient_group(&id).transpose())
            .collect()
    }

    pub fn delete_recipient_group(&self, group_id: &GroupId) -> Result<bool> {
        let deleted = self.connection.execute(
            "DELETE FROM recipient_groups WHERE group_id=?1",
            params!(group_id.as_slice()),
        )?;
        Ok(deleted > 0)
    }

    pub fn save_entitlement(&self, account_id: &str, entitlement: &Entitlement) -> Result<()> {
        let blob = postcard::to_allocvec(entitlement).context("encode entitlement")?;
        self.connection.execute(
            "INSERT INTO entitlements (account_id, entitlement_blob, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(account_id) DO UPDATE SET
               entitlement_blob=excluded.entitlement_blob,
               updated_at=excluded.updated_at",
            params!(account_id, blob, 0i64),
        )?;
        Ok(())
    }

    pub fn load_entitlement(&self, account_id: &str) -> Result<Option<Entitlement>> {
        let blob: Option<Vec<u8>> = self
            .connection
            .query_row(
                "SELECT entitlement_blob FROM entitlements WHERE account_id=?1",
                params!(account_id),
                |row| row.get(0),
            )
            .optional()?;
        blob.map(|bytes| postcard::from_bytes(&bytes).map_err(Into::into))
            .transpose()
    }

    /// Replace the stored seed, for sealing one that was stored unsealed.
    pub fn set_identity_seed(&self, sealed_seed: &[u8]) -> Result<()> {
        let changed = self
            .connection
            .execute("UPDATE identity SET sealed_seed=?1", params!(sealed_seed))?;
        anyhow::ensure!(changed == 1, "this device has no identity yet");
        Ok(())
    }

    /// This device's identity. `sealed_seed` is the 64-byte key seed after the
    /// platform keystore sealed it; the store never sees it unsealed (ADR 0003).
    pub fn save_identity(&self, identity: &Identity) -> Result<()> {
        self.connection.execute(
            "INSERT INTO identity (singleton, device_id, sealed_seed, user_id, device_name)
             VALUES (1, ?1, ?2, ?3, ?4)
             ON CONFLICT(singleton) DO UPDATE SET
               device_id=excluded.device_id,
               sealed_seed=excluded.sealed_seed,
               user_id=excluded.user_id,
               device_name=excluded.device_name",
            params!(
                identity.device_id.as_slice(),
                identity.sealed_seed,
                identity.user_id.as_ref().map(|id| id.to_vec()),
                identity.device_name
            ),
        )?;
        Ok(())
    }

    pub fn load_identity(&self) -> Result<Option<Identity>> {
        self.connection
            .query_row(
                "SELECT device_id, sealed_seed, user_id, device_name FROM identity",
                [],
                |row| {
                    Ok((
                        row.get::<_, Vec<u8>>(0)?,
                        row.get::<_, Vec<u8>>(1)?,
                        row.get::<_, Option<Vec<u8>>>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                },
            )
            .optional()?
            .map(|(device_id, sealed_seed, user_id, device_name)| {
                Ok(Identity {
                    device_id: device_id
                        .try_into()
                        .map_err(|_| anyhow::anyhow!("stored device id has the wrong length"))?,
                    sealed_seed,
                    user_id: user_id
                        .map(|id| {
                            id.try_into()
                                .map_err(|_| anyhow::anyhow!("stored user id has the wrong length"))
                        })
                        .transpose()?,
                    device_name,
                })
            })
            .transpose()
    }

    /// Replace the cached chain for `user_id`. Callers store only chains they have
    /// verified, and check new ones with `crypto::chain::verify_extension` against
    /// what `load_device_chain` returns, so the cache is the rollback reference.
    pub fn save_device_chain(&self, user_id: &UserId, chain: &[ChainEntry]) -> Result<()> {
        let transaction = self.connection.unchecked_transaction()?;
        transaction.execute(
            "DELETE FROM device_chains WHERE user_id=?1",
            params!(user_id.as_slice()),
        )?;
        for entry in chain {
            transaction.execute(
                "INSERT INTO device_chains (user_id, seq, entry_blob) VALUES (?1, ?2, ?3)",
                params!(
                    user_id.as_slice(),
                    i64::try_from(entry.seq).context("chain too long")?,
                    postcard::to_allocvec(entry).context("encode chain entry")?
                ),
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Record the account this device belongs to.
    pub fn set_identity_user_id(&self, user_id: &UserId) -> Result<()> {
        let changed = self.connection.execute(
            "UPDATE identity SET user_id=?1",
            params!(user_id.as_slice()),
        )?;
        anyhow::ensure!(changed == 1, "this device has no identity yet");
        Ok(())
    }

    /// Forget the account this device belonged to, after the account was deleted:
    /// its chain, cached plan and unsent document changes. Documents stay on the
    /// device and are read from the start again if it joins another account.
    pub fn forget_account(&self, user_id: &UserId) -> Result<()> {
        let transaction = self.connection.unchecked_transaction()?;
        transaction.execute(
            "DELETE FROM device_chains WHERE user_id=?1",
            params!(user_id.as_slice()),
        )?;
        let account: String = user_id.iter().map(|byte| format!("{byte:02x}")).collect();
        transaction.execute(
            "DELETE FROM entitlements WHERE account_id=?1",
            params!(account),
        )?;
        transaction.execute("DELETE FROM sync_outbox", [])?;
        transaction.execute("UPDATE sync_docs SET last_op_seq=0, skipped_ops=0", [])?;
        transaction.execute("UPDATE identity SET user_id=NULL", [])?;
        transaction.commit()?;
        Ok(())
    }

    /// A synced document's saved state and the newest server sequence applied.
    pub fn load_sync_doc(&self, doc_id: &[u8; 16]) -> Result<Option<(Vec<u8>, u64)>> {
        self.connection
            .query_row(
                "SELECT crdt_state, last_op_seq FROM sync_docs WHERE doc_id=?1",
                params!(doc_id.as_slice()),
                |row| Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, i64>(1)?)),
            )
            .optional()?
            .map(|(state, seq)| Ok((state, u64::try_from(seq)?)))
            .transpose()
    }

    pub fn save_sync_doc(&self, doc_id: &[u8; 16], state: &[u8], last_op_seq: u64) -> Result<()> {
        self.connection.execute(
            "INSERT INTO sync_docs (doc_id, crdt_state, last_op_seq) VALUES (?1, ?2, ?3)
             ON CONFLICT(doc_id) DO UPDATE SET
               crdt_state=excluded.crdt_state, last_op_seq=excluded.last_op_seq",
            params!(doc_id.as_slice(), state, i64::try_from(last_op_seq)?),
        )?;
        Ok(())
    }

    /// Record that an op of this document could not be used here, so this device's
    /// copy may lack changes and must never compact the server's history.
    pub fn mark_sync_doc_skipped(&self, doc_id: &[u8; 16]) -> Result<()> {
        self.connection.execute(
            "UPDATE sync_docs SET skipped_ops = 1 WHERE doc_id=?1",
            params!(doc_id.as_slice()),
        )?;
        Ok(())
    }

    pub fn sync_doc_skipped(&self, doc_id: &[u8; 16]) -> Result<bool> {
        Ok(self
            .connection
            .query_row(
                "SELECT skipped_ops FROM sync_docs WHERE doc_id=?1",
                params!(doc_id.as_slice()),
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .is_some_and(|skipped| skipped != 0))
    }

    pub fn sync_doc_ids(&self) -> Result<Vec<[u8; 16]>> {
        let mut statement = self
            .connection
            .prepare("SELECT doc_id FROM sync_docs ORDER BY doc_id")?;
        let rows = statement.query_map([], |row| row.get::<_, Vec<u8>>(0))?;
        rows.map(|id| {
            id?.try_into()
                .map_err(|_| anyhow::anyhow!("stored document id has the wrong length"))
        })
        .collect()
    }

    pub fn delete_sync_doc(&self, doc_id: &[u8; 16]) -> Result<()> {
        let transaction = self.connection.unchecked_transaction()?;
        transaction.execute(
            "DELETE FROM sync_docs WHERE doc_id=?1",
            params!(doc_id.as_slice()),
        )?;
        transaction.execute(
            "DELETE FROM sync_outbox WHERE doc_id=?1",
            params!(doc_id.as_slice()),
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Queue a sealed op for upload; returns its outbox id.
    pub fn queue_sync_op(
        &self,
        doc_id: &[u8; 16],
        item: &[u8],
        snapshot_through: Option<u64>,
    ) -> Result<i64> {
        self.connection.execute(
            "INSERT INTO sync_outbox (doc_id, item, snapshot_through) VALUES (?1, ?2, ?3)",
            params!(
                doc_id.as_slice(),
                item,
                snapshot_through.map(i64::try_from).transpose()?
            ),
        )?;
        Ok(self.connection.last_insert_rowid())
    }

    /// Ops waiting for upload, oldest first.
    pub fn pending_sync_ops(&self) -> Result<Vec<PendingSyncOp>> {
        let mut statement = self
            .connection
            .prepare("SELECT id, doc_id, item, snapshot_through FROM sync_outbox ORDER BY id")?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Vec<u8>>(1)?,
                row.get::<_, Vec<u8>>(2)?,
                row.get::<_, Option<i64>>(3)?,
            ))
        })?;
        rows.map(|row| {
            let (id, doc_id, item, through) = row?;
            Ok(PendingSyncOp {
                id,
                doc_id: doc_id
                    .try_into()
                    .map_err(|_| anyhow::anyhow!("stored document id has the wrong length"))?,
                item,
                snapshot_through: through.map(u64::try_from).transpose()?,
            })
        })
        .collect()
    }

    pub fn remove_sync_op(&self, id: i64) -> Result<bool> {
        Ok(self
            .connection
            .execute("DELETE FROM sync_outbox WHERE id=?1", params!(id))?
            == 1)
    }

    /// Record a mailbox send whose chunks are staged in `stage_dir` for a platform
    /// background upload.
    pub fn save_background_send(
        &self,
        header: &ShareHeader,
        size_bytes: u64,
        stage_dir: &str,
        recipient_devices: u32,
        file_name: &str,
        peer_name: Option<&str>,
    ) -> Result<()> {
        let header_blob = postcard::to_allocvec(header).context("encode header")?;
        self.connection.execute(
            "INSERT INTO background_sends
             (share_id, header_blob, size_bytes, stage_dir, recipient_devices, created_at,
              file_name, peer_name)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params!(
                header.id.as_slice(),
                header_blob,
                i64::try_from(size_bytes)?,
                stage_dir,
                recipient_devices,
                unix_now(),
                file_name,
                peer_name
            ),
        )?;
        Ok(())
    }

    /// Background sends not yet completed, oldest first, with the chunks uploaded.
    pub fn background_sends(&self) -> Result<Vec<BackgroundSend>> {
        let mut statement = self.connection.prepare(
            "SELECT share_id, header_blob, size_bytes, stage_dir, recipient_devices, created,
                    file_name, peer_name
             FROM background_sends ORDER BY created_at, rowid",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, Vec<u8>>(0)?,
                row.get::<_, Vec<u8>>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, u32>(4)?,
                row.get::<_, bool>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, Option<String>>(7)?,
            ))
        })?;
        let sends = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        sends
            .into_iter()
            .map(
                |(
                    share_id,
                    header,
                    size,
                    stage_dir,
                    recipient_devices,
                    created,
                    file_name,
                    peer_name,
                )| {
                    let mut chunks = self.connection.prepare(
                        "SELECT chunk_index FROM background_send_chunks
                     WHERE share_id=?1 ORDER BY chunk_index",
                    )?;
                    let uploaded = chunks
                        .query_map(params!(share_id), |row| row.get::<_, u32>(0))?
                        .collect::<rusqlite::Result<Vec<_>>>()?;
                    Ok(BackgroundSend {
                        file_name,
                        peer_name,
                        header: postcard::from_bytes(&header).context("decode header")?,
                        size_bytes: u64::try_from(size)?,
                        stage_dir,
                        recipient_devices,
                        created,
                        uploaded,
                    })
                },
            )
            .collect()
    }

    /// The server holds the share now: later uploads go to it.
    pub fn mark_background_send_created(&self, share_id: &[u8; 16]) -> Result<()> {
        self.connection.execute(
            "UPDATE background_sends SET created=1 WHERE share_id=?1",
            params!(share_id.as_slice()),
        )?;
        Ok(())
    }

    /// Record that a chunk reached the server. Returns false if the send is unknown.
    pub fn mark_background_chunk_uploaded(&self, share_id: &[u8; 16], index: u32) -> Result<bool> {
        let known: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM background_sends WHERE share_id=?1)",
            params!(share_id.as_slice()),
            |row| row.get(0),
        )?;
        if known {
            self.connection.execute(
                "INSERT OR IGNORE INTO background_send_chunks (share_id, chunk_index)
                 VALUES (?1, ?2)",
                params!(share_id.as_slice(), index),
            )?;
        }
        Ok(known)
    }

    pub fn remove_background_send(&self, share_id: &[u8; 16]) -> Result<bool> {
        let transaction = self.connection.unchecked_transaction()?;
        transaction.execute(
            "DELETE FROM background_send_chunks WHERE share_id=?1",
            params!(share_id.as_slice()),
        )?;
        let removed = transaction.execute(
            "DELETE FROM background_sends WHERE share_id=?1",
            params!(share_id.as_slice()),
        )? == 1;
        transaction.commit()?;
        Ok(removed)
    }

    /// Add a transfer to the history and drop the oldest beyond
    /// `MAX_TRANSFER_HISTORY`. Returns its id.
    pub fn record_transfer(&self, entry: &TransferEntry) -> Result<i64> {
        let transaction = self.connection.unchecked_transaction()?;
        transaction.execute(
            "INSERT INTO transfers (direction, route, file_name, size_bytes, peer_name,
                 peer_device_id, share_id, path, outcome, error, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                entry.direction,
                entry.route,
                entry.file_name,
                i64::try_from(entry.size_bytes).unwrap_or(i64::MAX),
                entry.peer_name,
                entry.peer_device_id,
                entry.share_id,
                entry.path,
                entry.outcome,
                entry.error,
                entry.at,
            ],
        )?;
        let id = transaction.last_insert_rowid();
        transaction.execute(
            "DELETE FROM transfers WHERE id <= ?1 - ?2",
            params![id, MAX_TRANSFER_HISTORY],
        )?;
        transaction.commit()?;
        Ok(id)
    }

    /// The most recent transfers first, at most `limit`.
    pub fn transfer_history(&self, limit: u32) -> Result<Vec<TransferEntry>> {
        let mut statement = self.connection.prepare(
            "SELECT id, direction, route, file_name, size_bytes, peer_name, peer_device_id,
                    share_id, path, outcome, error, at
             FROM transfers ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = statement.query_map(params![limit], |row| {
            Ok(TransferEntry {
                id: row.get(0)?,
                direction: row.get(1)?,
                route: row.get(2)?,
                file_name: row.get(3)?,
                size_bytes: u64::try_from(row.get::<_, i64>(4)?).unwrap_or(0),
                peer_name: row.get(5)?,
                peer_device_id: row.get(6)?,
                share_id: row.get(7)?,
                path: row.get(8)?,
                outcome: row.get(9)?,
                error: row.get(10)?,
                at: row.get(11)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Forget one transfer. Returns whether it was there.
    pub fn delete_transfer(&self, id: i64) -> Result<bool> {
        Ok(self
            .connection
            .execute("DELETE FROM transfers WHERE id = ?1", params![id])?
            > 0)
    }

    pub fn clear_transfer_history(&self) -> Result<()> {
        self.connection.execute("DELETE FROM transfers", [])?;
        Ok(())
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row(
                "SELECT value FROM settings WHERE key=?1",
                params!(key),
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.connection.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params!(key, value),
        )?;
        Ok(())
    }

    pub fn load_device_chain(&self, user_id: &UserId) -> Result<Vec<ChainEntry>> {
        let mut statement = self
            .connection
            .prepare("SELECT entry_blob FROM device_chains WHERE user_id=?1 ORDER BY seq")?;
        let rows =
            statement.query_map(params!(user_id.as_slice()), |row| row.get::<_, Vec<u8>>(0))?;
        rows.map(|blob| postcard::from_bytes(&blob?).context("decode chain entry"))
            .collect()
    }

    /// Insert or replace a contact and its full device list.
    pub fn save_contact(&self, contact: &Contact) -> Result<()> {
        let transaction = self.connection.unchecked_transaction()?;
        transaction.execute(
            "INSERT INTO contacts (contact_id, name, user_id, verification, added_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(contact_id) DO UPDATE SET
               name=excluded.name,
               user_id=excluded.user_id,
               verification=excluded.verification",
            params!(
                contact.id.as_slice(),
                contact.name,
                contact.user_id.as_ref().map(|id| id.to_vec()),
                contact.verification.as_str(),
                i64::try_from(contact.added_at).unwrap_or(i64::MAX)
            ),
        )?;
        transaction.execute(
            "DELETE FROM contact_devices WHERE contact_id=?1",
            params!(contact.id.as_slice()),
        )?;
        for device in &contact.devices {
            transaction
                .execute(
                    "INSERT INTO contact_devices (contact_id, device_id, record_blob, revoked)
                     VALUES (?1, ?2, ?3, ?4)",
                    params!(
                        contact.id.as_slice(),
                        device.record.device_id.as_slice(),
                        postcard::to_allocvec(&device.record).context("encode device record")?,
                        device.revoked
                    ),
                )
                .context("a device can belong to only one contact")?;
        }
        transaction.commit()?;
        self.fold_group_devices_into_contacts()
    }

    pub fn load_contact(&self, contact_id: &ContactId) -> Result<Option<Contact>> {
        let row = self
            .connection
            .query_row(
                "SELECT name, user_id, verification, added_at FROM contacts WHERE contact_id=?1",
                params!(contact_id.as_slice()),
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<Vec<u8>>>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                    ))
                },
            )
            .optional()?;
        let Some((name, user_id, verification, added_at)) = row else {
            return Ok(None);
        };
        let mut statement = self.connection.prepare(
            "SELECT record_blob, revoked FROM contact_devices WHERE contact_id=?1 ORDER BY rowid",
        )?;
        let devices = statement
            .query_map(params!(contact_id.as_slice()), |row| {
                Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, bool>(1)?))
            })?
            .map(|row| {
                let (blob, revoked) = row?;
                Ok(ContactDevice {
                    record: postcard::from_bytes(&blob).context("decode device record")?,
                    revoked,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Some(Contact {
            id: *contact_id,
            name,
            user_id: user_id
                .map(|id| {
                    id.try_into()
                        .map_err(|_| anyhow::anyhow!("stored user id has the wrong length"))
                })
                .transpose()?,
            verification: Verification::parse(&verification)?,
            added_at: u64::try_from(added_at).unwrap_or_default(),
            devices,
        }))
    }

    pub fn list_contacts(&self) -> Result<Vec<Contact>> {
        let ids = {
            let mut statement = self.connection.prepare(
                "SELECT contact_id FROM contacts ORDER BY name COLLATE NOCASE, added_at",
            )?;
            statement
                .query_map([], |row| row.get::<_, Vec<u8>>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        ids.into_iter()
            .filter_map(|id| <ContactId>::try_from(id).ok())
            .filter_map(|id| self.load_contact(&id).transpose())
            .collect()
    }

    pub fn delete_contact(&self, contact_id: &ContactId) -> Result<bool> {
        Ok(self.connection.execute(
            "DELETE FROM contacts WHERE contact_id=?1",
            params!(contact_id.as_slice()),
        )? > 0)
    }

    /// The contact a device belongs to, if any (revoked devices included).
    pub fn contact_for_device(&self, device_id: &DeviceId) -> Result<Option<ContactId>> {
        let id = self
            .connection
            .query_row(
                "SELECT contact_id FROM contact_devices WHERE device_id=?1",
                params!(device_id.as_slice()),
                |row| row.get::<_, Vec<u8>>(0),
            )
            .optional()?;
        id.map(|id| {
            id.try_into()
                .map_err(|_| anyhow::anyhow!("stored contact id has the wrong length"))
        })
        .transpose()
    }

    /// Apply `event` to the outbox row for one recipient of a share, creating it in
    /// `Queued` if needed, in one transaction. Returns the new state.
    pub fn apply_outbox_event(
        &self,
        share_id: &[u8; 16],
        recipient: &DeviceId,
        event: OutboxEvent,
        receipt: Option<&SignedReceipt>,
    ) -> Result<OutboxState> {
        let transaction = self.connection.unchecked_transaction()?;
        let current = transaction
            .query_row(
                "SELECT state FROM outbox WHERE share_id=?1 AND recipient_id=?2",
                params!(share_id.as_slice(), recipient.as_slice()),
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .map(|state| OutboxState::parse(&state))
            .transpose()?
            .unwrap_or(OutboxState::Queued);
        let reason = match &event {
            OutboxEvent::Fail(reason) => Some(reason.clone()),
            _ => None,
        };
        let next = transition_outbox(current, event);
        let receipt_blob = receipt
            .map(postcard::to_allocvec)
            .transpose()
            .context("encode receipt")?;
        transaction.execute(
            "INSERT INTO outbox (share_id, recipient_id, state, reason, updated_at, receipt_blob)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(share_id, recipient_id) DO UPDATE SET
               state=excluded.state,
               reason=COALESCE(excluded.reason, outbox.reason),
               updated_at=excluded.updated_at,
               receipt_blob=COALESCE(excluded.receipt_blob, outbox.receipt_blob)",
            params!(
                share_id.as_slice(),
                recipient.as_slice(),
                next.as_str(),
                reason,
                unix_now(),
                receipt_blob
            ),
        )?;
        transaction.commit()?;
        Ok(next)
    }

    /// Record why the latest attempt for a recipient did not finish, without
    /// changing its state (used with `Backoff`, which keeps the row retryable).
    pub fn set_outbox_reason(
        &self,
        share_id: &[u8; 16],
        recipient: &DeviceId,
        reason: &str,
    ) -> Result<()> {
        self.connection.execute(
            "UPDATE outbox SET reason=?3 WHERE share_id=?1 AND recipient_id=?2",
            params!(share_id.as_slice(), recipient.as_slice(), reason),
        )?;
        Ok(())
    }

    /// Delivery status of a share for every recipient it was sent to.
    pub fn recipient_statuses(&self, share_id: &[u8; 16]) -> Result<Vec<RecipientStatus>> {
        let mut statement = self.connection.prepare(
            "SELECT recipient_id, state, reason, updated_at, receipt_blob
             FROM outbox WHERE share_id=?1 ORDER BY rowid",
        )?;
        statement
            .query_map(params!(share_id.as_slice()), |row| {
                Ok((
                    row.get::<_, Vec<u8>>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, Option<Vec<u8>>>(4)?,
                ))
            })?
            .map(|row| {
                let (recipient, state, reason, updated_at, receipt) = row?;
                Ok(RecipientStatus {
                    recipient: recipient
                        .try_into()
                        .map_err(|_| anyhow::anyhow!("stored recipient id has the wrong length"))?,
                    state: OutboxState::parse(&state)?,
                    reason,
                    updated_at: u64::try_from(updated_at).unwrap_or_default(),
                    receipt: receipt
                        .map(|blob| postcard::from_bytes(&blob).context("decode receipt"))
                        .transpose()?,
                })
            })
            .collect()
    }
}

/// Schema changes after the first release of a table. `user_version` counts them.
fn migrate(connection: &Connection) -> Result<()> {
    let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version < 1 {
        let transaction = connection.unchecked_transaction()?;
        transaction.execute_batch(
            "ALTER TABLE outbox ADD COLUMN updated_at INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE outbox ADD COLUMN receipt_blob BLOB;
             PRAGMA user_version = 1;",
        )?;
        transaction.commit()?;
    }
    if version < 2 {
        let transaction = connection.unchecked_transaction()?;
        transaction.execute_batch(
            "CREATE TABLE IF NOT EXISTS settings (
                 key TEXT PRIMARY KEY,
                 value TEXT NOT NULL
             );
             PRAGMA user_version = 2;",
        )?;
        transaction.commit()?;
    }
    if version < 3 {
        let transaction = connection.unchecked_transaction()?;
        transaction.execute_batch(
            "CREATE TABLE IF NOT EXISTS sync_docs (
                 doc_id BLOB PRIMARY KEY,
                 crdt_state BLOB NOT NULL,
                 last_op_seq INTEGER NOT NULL DEFAULT 0,
                 skipped_ops INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS sync_outbox (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 doc_id BLOB NOT NULL,
                 item BLOB NOT NULL,
                 snapshot_through INTEGER
             );
             PRAGMA user_version = 3;",
        )?;
        transaction.commit()?;
    }
    if version < 4 {
        let transaction = connection.unchecked_transaction()?;
        transaction.execute_batch(
            "CREATE TABLE IF NOT EXISTS background_sends (
                 share_id BLOB PRIMARY KEY,
                 header_blob BLOB NOT NULL,
                 size_bytes INTEGER NOT NULL,
                 stage_dir TEXT NOT NULL,
                 recipient_devices INTEGER NOT NULL,
                 created INTEGER NOT NULL DEFAULT 0,
                 created_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS background_send_chunks (
                 share_id BLOB NOT NULL,
                 chunk_index INTEGER NOT NULL,
                 PRIMARY KEY (share_id, chunk_index)
             );
             PRAGMA user_version = 4;",
        )?;
        transaction.commit()?;
    }
    if version < 5 {
        let transaction = connection.unchecked_transaction()?;
        transaction.execute_batch(
            "CREATE TABLE IF NOT EXISTS transfers (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 direction TEXT NOT NULL,
                 route TEXT NOT NULL,
                 file_name TEXT NOT NULL,
                 size_bytes INTEGER NOT NULL,
                 peer_name TEXT,
                 peer_device_id BLOB NOT NULL,
                 share_id BLOB NOT NULL,
                 path TEXT,
                 outcome TEXT NOT NULL,
                 error TEXT,
                 at INTEGER NOT NULL
             );
             PRAGMA user_version = 5;",
        )?;
        transaction.commit()?;
    }
    if version < 6 {
        let transaction = connection.unchecked_transaction()?;
        transaction.execute_batch(
            "ALTER TABLE background_sends ADD COLUMN file_name TEXT NOT NULL DEFAULT '';
             ALTER TABLE background_sends ADD COLUMN peer_name TEXT;
             PRAGMA user_version = 6;",
        )?;
        transaction.commit()?;
    }
    Ok(())
}

/// The most transfers the history keeps; older ones are dropped.
pub const MAX_TRANSFER_HISTORY: i64 = 500;

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or_default()
}

impl OutboxState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Connecting => "connecting",
            Self::Sending => "sending",
            Self::AwaitingReceipt => "awaiting_receipt",
            Self::Done => "done",
            Self::Revoked => "revoked",
            Self::Failed => "failed",
        }
    }

    pub fn parse(text: &str) -> Result<Self> {
        Ok(match text {
            "queued" => Self::Queued,
            "connecting" => Self::Connecting,
            "sending" => Self::Sending,
            "awaiting_receipt" => Self::AwaitingReceipt,
            "done" => Self::Done,
            "revoked" => Self::Revoked,
            "failed" => Self::Failed,
            other => anyhow::bail!("unknown outbox state {other:?}"),
        })
    }
}

pub type ContactId = [u8; 16];

/// How the user came to trust a contact's keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verification {
    /// Accepted the keys the peer presented the first time; not compared.
    FirstUse,
    /// The user compared fingerprints (or a pairing code) on both screens.
    Fingerprint,
    /// Scanned from the contact's screen.
    Qr,
}

impl Verification {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FirstUse => "first_use",
            Self::Fingerprint => "fingerprint",
            Self::Qr => "qr",
        }
    }

    pub fn parse(text: &str) -> Result<Self> {
        Ok(match text {
            "first_use" => Self::FirstUse,
            "fingerprint" => Self::Fingerprint,
            "qr" => Self::Qr,
            other => anyhow::bail!("unknown verification {other:?}"),
        })
    }
}

/// One finished or failed transfer, for the history screen. Kept only on this
/// device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferEntry {
    /// Assigned when recorded; ignored by `record_transfer`.
    pub id: i64,
    /// "sent" or "received".
    pub direction: String,
    /// "nearby", "internet", "mailbox" or "link".
    pub route: String,
    pub file_name: String,
    pub size_bytes: u64,
    pub peer_name: Option<String>,
    pub peer_device_id: Vec<u8>,
    pub share_id: Vec<u8>,
    /// Where a received file was saved, or the file that was sent.
    pub path: Option<String>,
    /// "done" or "failed".
    pub outcome: String,
    pub error: Option<String>,
    /// Unix seconds.
    pub at: i64,
}

/// A row of `shares`: the header, the content key wrapped to this device, and the
/// file it was sent from or received into.
#[derive(Debug, Clone)]
pub struct StoredShare {
    /// "sent" or "received".
    pub role: String,
    pub header: ShareHeader,
    pub sealed_key: Vec<u8>,
    pub source_ref: Option<String>,
}

/// A mailbox send staged for a platform background upload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundSend {
    /// For the transfer history. Empty for a send queued before the names were kept.
    pub file_name: String,
    pub peer_name: Option<String>,
    /// The sealed, signed header; `header.id` is the share id.
    pub header: ShareHeader,
    /// Total ciphertext bytes.
    pub size_bytes: u64,
    /// Where the chunk ciphertext files are.
    pub stage_dir: String,
    pub recipient_devices: u32,
    /// Whether the server holds the share.
    pub created: bool,
    /// Chunks the server has, ascending.
    pub uploaded: Vec<u32>,
}

/// A sealed document op waiting for upload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingSyncOp {
    pub id: i64,
    pub doc_id: [u8; 16],
    pub item: Vec<u8>,
    /// Set for a snapshot: the server drops the document's ops up to this sequence.
    pub snapshot_through: Option<u64>,
}

/// Someone this device sends to: one device, or an account whose devices come from
/// its verified chain (`user_id` set; the chain is cached in `device_chains`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contact {
    pub id: ContactId,
    pub name: String,
    pub user_id: Option<UserId>,
    pub verification: Verification,
    pub added_at: u64,
    pub devices: Vec<ContactDevice>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactDevice {
    pub record: DeviceRecord,
    pub revoked: bool,
}

/// One row of a share's per-recipient delivery status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipientStatus {
    pub recipient: DeviceId,
    pub state: OutboxState,
    pub reason: Option<String>,
    pub updated_at: u64,
    pub receipt: Option<SignedReceipt>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub device_id: [u8; 16],
    pub sealed_seed: Vec<u8>,
    /// Set once the device has created or joined an account.
    pub user_id: Option<UserId>,
    pub device_name: String,
}

trait OptionalExtension<T> {
    fn optional(self) -> rusqlite::Result<Option<T>>;
}

impl<T> OptionalExtension<T> for rusqlite::Result<T> {
    fn optional(self) -> rusqlite::Result<Option<T>> {
        match self {
            Ok(value) => Ok(Some(value)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transfer(name: &str, at: i64) -> TransferEntry {
        TransferEntry {
            id: 0,
            direction: "received".into(),
            route: "mailbox".into(),
            file_name: name.into(),
            size_bytes: 1234,
            peer_name: Some("Alice".into()),
            peer_device_id: vec![1; 16],
            share_id: vec![2; 16],
            path: Some(format!("/files/{name}")),
            outcome: "done".into(),
            error: None,
            at,
        }
    }

    #[test]
    fn transfer_history_lists_newest_first_and_keeps_the_last_500() {
        let path =
            std::env::temp_dir().join(format!("sharely-history-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let store = Store::open(&path).unwrap();
        assert!(store.transfer_history(10).unwrap().is_empty());

        let first = store.record_transfer(&transfer("a.jpg", 100)).unwrap();
        let mut failed = transfer("b.pdf", 200);
        failed.outcome = "failed".into();
        failed.error = Some("could not reach the server".into());
        failed.path = None;
        store.record_transfer(&failed).unwrap();
        let listed = store.transfer_history(10).unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].file_name, "b.pdf");
        assert_eq!(
            listed[0].error.as_deref(),
            Some("could not reach the server")
        );
        assert_eq!(
            listed[1],
            TransferEntry {
                id: first,
                ..transfer("a.jpg", 100)
            }
        );
        assert_eq!(store.transfer_history(1).unwrap().len(), 1);

        assert!(store.delete_transfer(first).unwrap());
        assert!(!store.delete_transfer(first).unwrap());
        assert_eq!(store.transfer_history(10).unwrap().len(), 1);

        for n in 0..MAX_TRANSFER_HISTORY + 20 {
            store
                .record_transfer(&transfer(&format!("{n}.bin"), n))
                .unwrap();
        }
        let kept = store.transfer_history(1000).unwrap();
        assert_eq!(kept.len() as i64, MAX_TRANSFER_HISTORY);
        assert_eq!(
            kept[0].file_name,
            format!("{}.bin", MAX_TRANSFER_HISTORY + 19)
        );

        // It survives reopening, and can be cleared.
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.transfer_history(1).unwrap().len(), 1);
        store.clear_transfer_history().unwrap();
        assert!(store.transfer_history(10).unwrap().is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn persists_identity_and_device_chain() {
        let path =
            std::env::temp_dir().join(format!("sharely-identity-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.load_identity().unwrap(), None);

        let identity = Identity {
            device_id: [3; 16],
            sealed_seed: vec![9; 80],
            user_id: Some([5; 32]),
            device_name: "laptop".into(),
        };
        store.save_identity(&identity).unwrap();
        assert_eq!(store.load_identity().unwrap(), Some(identity));

        let entry = |seq| ChainEntry {
            seq,
            prev_hash: [seq as u8; 32],
            op: proto::ChainOp::Revoke { device_id: [1; 16] },
            signer: [2; 16],
            created_at: seq,
            signature: vec![0; 64],
        };
        let chain = vec![entry(0), entry(1)];
        store.save_device_chain(&[5; 32], &chain).unwrap();
        assert_eq!(store.load_device_chain(&[5; 32]).unwrap(), chain);
        store.save_device_chain(&[5; 32], &chain[..1]).unwrap();
        assert_eq!(store.load_device_chain(&[5; 32]).unwrap(), chain[..1]);
        assert!(store.load_device_chain(&[6; 32]).unwrap().is_empty());

        store.set_identity_user_id(&[7; 32]).unwrap();
        assert_eq!(
            store.load_identity().unwrap().unwrap().user_id,
            Some([7; 32])
        );
        assert_eq!(store.setting("clipboard.enabled").unwrap(), None);
        store.set_setting("clipboard.enabled", "true").unwrap();
        store.set_setting("clipboard.enabled", "false").unwrap();

        assert_eq!(store.load_sync_doc(&[1; 16]).unwrap(), None);
        store.save_sync_doc(&[1; 16], b"state", 0).unwrap();
        store.save_sync_doc(&[1; 16], b"newer", 7).unwrap();
        assert_eq!(
            store.load_sync_doc(&[1; 16]).unwrap(),
            Some((b"newer".to_vec(), 7))
        );
        let first = store.queue_sync_op(&[1; 16], b"op", None).unwrap();
        store.queue_sync_op(&[1; 16], b"snap", Some(7)).unwrap();
        let pending = store.pending_sync_ops().unwrap();
        assert_eq!(pending.len(), 2);
        assert_eq!(
            (pending[0].id, pending[1].snapshot_through),
            (first, Some(7))
        );
        assert!(!store.sync_doc_skipped(&[1; 16]).unwrap());
        store.mark_sync_doc_skipped(&[1; 16]).unwrap();
        store.save_sync_doc(&[1; 16], b"later", 8).unwrap();
        assert!(
            store.sync_doc_skipped(&[1; 16]).unwrap(),
            "kept across saves"
        );
        assert!(store.remove_sync_op(first).unwrap());
        assert!(!store.remove_sync_op(first).unwrap());
        assert_eq!(store.sync_doc_ids().unwrap(), vec![[1; 16]]);
        store.delete_sync_doc(&[1; 16]).unwrap();
        assert!(store.pending_sync_ops().unwrap().is_empty());
        assert_eq!(
            store.setting("clipboard.enabled").unwrap().as_deref(),
            Some("false")
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn persists_recipient_groups() {
        let dir = std::env::temp_dir();
        let path = dir.join(format!("sharely-groups-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let store = Store::open(&path).unwrap();
        let group = RecipientGroup {
            id: [7u8; 16],
            name: "Family".into(),
            contact_ids: vec![],
            device_ids: vec![[1u8; 16], [2u8; 16]],
        };

        store.save_recipient_group(&group).unwrap();
        assert_eq!(
            store.load_recipient_group(&group.id).unwrap(),
            Some(group.clone())
        );
        assert_eq!(store.list_recipient_groups().unwrap(), vec![group.clone()]);
        assert!(store.delete_recipient_group(&group.id).unwrap());
        assert_eq!(store.load_recipient_group(&group.id).unwrap(), None);

        drop(store);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn persists_receiver_bitmap() {
        let dir = std::env::temp_dir();
        let path = dir.join(format!("sharely-store-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let store = Store::open(&path).unwrap();
        let mut bitmap = Bitmap::new(128);
        bitmap.set(5);

        let header = ShareHeader {
            id: [9u8; 16],
            kind: proto::ShareKind::File,
            manifest: "test.bin".into(),
            cipher: proto::CipherId::ChaCha20Poly1305,
            chunk_size: 1024,
            chunk_count: 128,
            sender: [0u8; 16],
            recipients: vec![],
            created_at: 0,
            expires_at: 0,
            signature: vec![],
        };
        store
            .save_share(&header, "received", &[], "test.bin")
            .unwrap();
        store.save_bitmap(&header.id, &bitmap).unwrap();
        assert_eq!(store.load_bitmap(&header.id).unwrap(), Some(bitmap));
        drop(store);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn tracks_background_sends() {
        let path =
            std::env::temp_dir().join(format!("sharely-background-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let store = Store::open(&path).unwrap();
        let header = ShareHeader {
            id: [4u8; 16],
            kind: proto::ShareKind::File,
            manifest: Vec::new(),
            cipher: proto::CipherId::ChaCha20Poly1305,
            chunk_size: 1024,
            chunk_count: 3,
            sender: [0u8; 16],
            recipients: vec![],
            created_at: 0,
            expires_at: 0,
            signature: vec![],
        };
        store
            .save_background_send(&header, 3072 + 48, "/stage/4", 2, "a.txt", Some("Bob"))
            .unwrap();
        assert!(store.mark_background_chunk_uploaded(&[4; 16], 2).unwrap());
        assert!(store.mark_background_chunk_uploaded(&[4; 16], 0).unwrap());
        assert!(store.mark_background_chunk_uploaded(&[4; 16], 2).unwrap());
        assert!(!store.mark_background_chunk_uploaded(&[5; 16], 0).unwrap());
        store.mark_background_send_created(&[4; 16]).unwrap();
        drop(store);

        // Survives reopening, as after the app was killed.
        let store = Store::open(&path).unwrap();
        let sends = store.background_sends().unwrap();
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0].header, header);
        assert_eq!(sends[0].uploaded, vec![0, 2]);
        assert!(sends[0].created);
        assert_eq!(sends[0].file_name, "a.txt");
        assert_eq!(sends[0].peer_name.as_deref(), Some("Bob"));
        assert_eq!(
            (
                sends[0].size_bytes,
                sends[0].stage_dir.as_str(),
                sends[0].recipient_devices
            ),
            (3120, "/stage/4", 2)
        );
        assert!(store.remove_background_send(&[4; 16]).unwrap());
        assert!(!store.remove_background_send(&[4; 16]).unwrap());
        assert!(store.background_sends().unwrap().is_empty());
        assert!(!store.mark_background_chunk_uploaded(&[4; 16], 1).unwrap());
        drop(store);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn caches_entitlement() {
        let dir = std::env::temp_dir();
        let path = dir.join(format!("sharely-entitlement-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let store = Store::open(&path).unwrap();
        let entitlement = Entitlement {
            plan_id: "free".into(),
            mailbox_share_bytes: 2 * 1024 * 1024 * 1024,
            mailbox_quota_bytes: 5 * 1024 * 1024 * 1024,
            share_expiry_days: 7,
            recipients_per_share: 10,
            active_share_links: Some(3),
            link_share_bytes: 2 * 1024 * 1024 * 1024,
            valid_until: None,
        };

        store.save_entitlement("account", &entitlement).unwrap();
        assert_eq!(
            store.load_entitlement("account").unwrap(),
            Some(entitlement)
        );
        drop(store);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn outbox_transitions_are_monotonic() {
        let state = transition_outbox(OutboxState::Queued, OutboxEvent::Connect);
        assert_eq!(state, OutboxState::Connecting);
        let state = transition_outbox(state, OutboxEvent::Send);
        assert_eq!(state, OutboxState::Sending);
        let state = transition_outbox(state, OutboxEvent::AwaitReceipt);
        assert_eq!(state, OutboxState::AwaitingReceipt);
        let state = transition_outbox(state, OutboxEvent::Receipt);
        assert_eq!(state, OutboxState::Done);
        assert_eq!(
            transition_outbox(state, OutboxEvent::Fail("network".into())),
            OutboxState::Failed
        );
    }

    fn temp_store(name: &str) -> (Store, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!(
            "sharely-{name}-{}-{:?}.sqlite",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_file(&path);
        (Store::open(&path).unwrap(), path)
    }

    fn record(byte: u8, name: &str) -> DeviceRecord {
        DeviceRecord {
            device_id: [byte; 16],
            signing_public: [byte; 32],
            encryption_public: [byte; 32],
            name: name.into(),
        }
    }

    #[test]
    fn groups_of_devices_become_groups_of_their_contacts() {
        let (store, path) = temp_store("group-fold");
        // A group saved before groups held contacts: two devices of one person and
        // one of this account's own devices.
        let old = RecipientGroup {
            id: [5; 16],
            name: "Family".into(),
            contact_ids: vec![],
            device_ids: vec![[1; 16], [2; 16], [8; 16]],
        };
        store.save_recipient_group(&old).unwrap();
        // Contacts must exist to be members.
        assert!(
            store
                .save_recipient_group(&RecipientGroup {
                    id: [6; 16],
                    name: "Nobody".into(),
                    contact_ids: vec![[3; 16]],
                    device_ids: vec![],
                })
                .is_err()
        );
        let asha = Contact {
            id: [1; 16],
            name: "Asha".into(),
            user_id: Some([9; 32]),
            verification: Verification::Qr,
            added_at: 100,
            devices: vec![
                ContactDevice {
                    record: record(1, "phone"),
                    revoked: false,
                },
                ContactDevice {
                    record: record(2, "laptop"),
                    revoked: false,
                },
            ],
        };
        store.save_contact(&asha).unwrap();
        let folded = RecipientGroup {
            id: [5; 16],
            name: "Family".into(),
            contact_ids: vec![[1; 16]],
            device_ids: vec![[8; 16]],
        };
        assert_eq!(
            store.load_recipient_group(&[5; 16]).unwrap(),
            Some(folded.clone())
        );
        drop(store);

        // Kept across reopening, and removing the contact removes the member.
        let store = Store::open(&path).unwrap();
        assert_eq!(store.load_recipient_group(&[5; 16]).unwrap(), Some(folded));
        assert!(store.delete_contact(&[1; 16]).unwrap());
        let left = store.load_recipient_group(&[5; 16]).unwrap().unwrap();
        assert!(left.contact_ids.is_empty());
        assert_eq!(left.device_ids, vec![[8; 16]]);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn contacts_round_trip_and_own_their_devices() {
        let (store, path) = temp_store("contacts");
        let contact = Contact {
            id: [1; 16],
            name: "Asha".into(),
            user_id: Some([9; 32]),
            verification: Verification::Qr,
            added_at: 100,
            devices: vec![
                ContactDevice {
                    record: record(1, "phone"),
                    revoked: false,
                },
                ContactDevice {
                    record: record(2, "laptop"),
                    revoked: true,
                },
            ],
        };
        store.save_contact(&contact).unwrap();
        assert_eq!(store.load_contact(&[1; 16]).unwrap(), Some(contact.clone()));
        assert_eq!(store.contact_for_device(&[2; 16]).unwrap(), Some([1; 16]));
        assert_eq!(store.contact_for_device(&[3; 16]).unwrap(), None);

        // A device already belonging to one contact cannot be added to another.
        let other = Contact {
            id: [2; 16],
            name: "Ben".into(),
            user_id: None,
            verification: Verification::FirstUse,
            added_at: 200,
            devices: vec![ContactDevice {
                record: record(1, "phone"),
                revoked: false,
            }],
        };
        assert!(store.save_contact(&other).is_err());
        assert_eq!(store.load_contact(&[2; 16]).unwrap(), None, "rolled back");

        assert_eq!(store.list_contacts().unwrap(), vec![contact]);
        assert!(store.delete_contact(&[1; 16]).unwrap());
        assert_eq!(store.contact_for_device(&[1; 16]).unwrap(), None);
        assert!(store.list_contacts().unwrap().is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn outbox_tracks_each_recipient_separately() {
        let (store, path) = temp_store("outbox");
        let share = [7; 16];
        for event in [
            OutboxEvent::Connect,
            OutboxEvent::Send,
            OutboxEvent::AwaitReceipt,
        ] {
            store
                .apply_outbox_event(&share, &[1; 16], event, None)
                .unwrap();
        }
        let receipt = SignedReceipt {
            receipt: proto::Receipt {
                share_id: share,
                device_id: [1; 16],
                event: proto::ReceiptEvent::Downloaded,
                at: 5,
            },
            signature: vec![0; 64],
        };
        assert_eq!(
            store
                .apply_outbox_event(&share, &[1; 16], OutboxEvent::Receipt, Some(&receipt))
                .unwrap(),
            OutboxState::Done
        );
        store
            .apply_outbox_event(&share, &[2; 16], OutboxEvent::Connect, None)
            .unwrap();
        assert_eq!(
            store
                .apply_outbox_event(&share, &[2; 16], OutboxEvent::Fail("declined".into()), None)
                .unwrap(),
            OutboxState::Failed
        );
        // Done is terminal.
        assert_eq!(
            store
                .apply_outbox_event(&share, &[1; 16], OutboxEvent::Backoff, None)
                .unwrap(),
            OutboxState::Done
        );

        let statuses = store.recipient_statuses(&share).unwrap();
        assert_eq!(statuses.len(), 2);
        assert_eq!(statuses[0].state, OutboxState::Done);
        assert_eq!(statuses[0].receipt, Some(receipt));
        assert!(statuses[0].updated_at > 0);
        assert_eq!(statuses[1].state, OutboxState::Failed);
        assert_eq!(statuses[1].reason.as_deref(), Some("declined"));
        assert!(store.recipient_statuses(&[8; 16]).unwrap().is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_signal_is_new_once_until_it_is_too_old_to_accept() {
        let path =
            std::env::temp_dir().join(format!("sharely-signals-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let store = Store::open(&path).unwrap();
        assert!(store.remember_signal(&[1; 32], 100, 50).unwrap());
        assert!(!store.remember_signal(&[1; 32], 100, 50).unwrap());
        assert!(store.remember_signal(&[2; 32], 100, 50).unwrap());
        drop(store);
        // Still known after a restart, and at the edge of its lifetime.
        let store = Store::open(&path).unwrap();
        assert!(!store.remember_signal(&[1; 32], 100, 100).unwrap());
        // Past it, the record is dropped.
        assert!(store.remember_signal(&[3; 32], 200, 101).unwrap());
        let kept: i64 = store
            .connection
            .query_row("SELECT COUNT(*) FROM seen_signals", [], |row| row.get(0))
            .unwrap();
        assert_eq!(kept, 1);
        drop(store);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn opening_an_older_database_adds_the_outbox_columns() {
        let path =
            std::env::temp_dir().join(format!("sharely-upgrade-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let old = Connection::open(&path).unwrap();
            old.execute_batch(
                "CREATE TABLE outbox (
                     share_id BLOB NOT NULL,
                     recipient_id BLOB NOT NULL,
                     state TEXT NOT NULL,
                     reason TEXT,
                     PRIMARY KEY (share_id, recipient_id)
                 );
                 INSERT INTO outbox VALUES (x'07070707070707070707070707070707',
                     x'01010101010101010101010101010101', 'sending', NULL);",
            )
            .unwrap();
        }
        let store = Store::open(&path).unwrap();
        let statuses = store.recipient_statuses(&[7; 16]).unwrap();
        assert_eq!(statuses[0].state, OutboxState::Sending);
        drop(store);
        // Reopening is a no-op.
        Store::open(&path).unwrap();
        let _ = std::fs::remove_file(path);
    }
}
