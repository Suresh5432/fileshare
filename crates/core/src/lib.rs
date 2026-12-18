use anyhow::Result;
use crypto::{encrypt_chunk, random_key};
use proto::{Bitmap, CipherId, ShareHeader, ShareId, ShareKind};
use std::path::Path;
use store::Store;

pub struct ShareEngine {
    store: Store,
}

impl ShareEngine {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Ok(Self {
            store: Store::open(path)?,
        })
    }

    pub fn create_file_header(
        &self,
        source: &Path,
        chunk_size: u32,
        share_id: ShareId,
    ) -> Result<(ShareHeader, Vec<[u8; 32]>)> {
        let data = std::fs::read(source)?;
        let mut hashes = Vec::new();
        let mut key = random_key();
        let chunk_count = data.chunks(chunk_size as usize).len();
        for (index, chunk) in data.chunks(chunk_size as usize).enumerate() {
            let is_last = index + 1 == chunk_count;
            let (ciphertext, hash) = encrypt_chunk(&key, &share_id, index as u32, is_last, chunk)
                .map_err(anyhow::Error::msg)?;
            hashes.push(hash);
            let _ = ciphertext;
        }
        let chunk_count = chunk_count as u32;
        let header = ShareHeader {
            id: share_id,
            kind: ShareKind::File,
            manifest: source
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            cipher: CipherId::ChaCha20Poly1305,
            chunk_size,
            chunk_count,
            recipients: Vec::new(),
            created_at: 0,
            expires_at: 0,
            signature: Vec::new(),
        };
        let key_bytes = key.as_mut_slice();
        for byte in key_bytes.iter_mut() {
            *byte = 0;
        }
        self.store
            .save_share(&header, "sent", &[], source.to_string_lossy().as_ref())?;
        Ok((header, hashes))
    }

    pub fn resume_bitmap(&self, share_id: &ShareId) -> Result<Bitmap> {
        Ok(self
            .store
            .load_bitmap(share_id)?
            .unwrap_or_else(|| Bitmap::new(0)))
    }

    pub fn mark_chunk_received(
        &self,
        share_id: &ShareId,
        index: u32,
        chunk_count: u32,
    ) -> Result<()> {
        let mut bitmap = self
            .store
            .load_bitmap(share_id)?
            .unwrap_or_else(|| Bitmap::new(chunk_count));
        bitmap.set(index);
        self.store.save_bitmap(share_id, &bitmap)
    }
}
