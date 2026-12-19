use anyhow::{Context, Result};
use proto::{
    Bitmap, ChainEntry, Entitlement, GroupId, RecipientGroup, ShareHeader, ShareState, UserId,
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
        let connection = Connection::open(path)?;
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
             );",
        )?;
        Ok(Self { connection })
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
        Ok(Some(RecipientGroup {
            id: *group_id,
            name,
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

    pub fn load_device_chain(&self, user_id: &UserId) -> Result<Vec<ChainEntry>> {
        let mut statement = self
            .connection
            .prepare("SELECT entry_blob FROM device_chains WHERE user_id=?1 ORDER BY seq")?;
        let rows =
            statement.query_map(params!(user_id.as_slice()), |row| row.get::<_, Vec<u8>>(0))?;
        rows.map(|blob| postcard::from_bytes(&blob?).context("decode chain entry"))
            .collect()
    }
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
}
