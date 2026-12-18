use anyhow::{Context, Result};
use proto::{Bitmap, ShareHeader, ShareState};
use rusqlite::{Connection, params};
use std::path::Path;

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
}
