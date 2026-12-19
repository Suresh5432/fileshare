use anyhow::Result;
use crypto::{KeyBytes, chunk_hash, decrypt_chunk, encrypt_chunk, merkle_root, random_key};
use proto::{
    Bitmap, ChunkIndex, CipherId, Entitlement, GroupId, RecipientGroup, ShareHeader, ShareId,
    ShareKind, WireMessage,
};
use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use store::Store;
use transport::AsyncConnection;

mod sim;
pub use sim::{SimConfig, SimResult, run_simulation};

pub struct ShareEngine {
    store: Store,
}

pub trait BackgroundUploader {
    fn stage(&mut self, share_id: &ShareId, chunk_index: u32, ciphertext: &[u8]) -> Result<String>;
    fn upload(&mut self, staged_path: &str) -> Result<()>;
    fn remove(&mut self, staged_path: &str) -> Result<()>;
}

impl ShareEngine {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Ok(Self {
            store: Store::open(path)?,
        })
    }

    pub fn create_recipient_group(
        &self,
        name: &str,
        device_ids: &[[u8; 16]],
    ) -> Result<RecipientGroup> {
        anyhow::ensure!(!name.trim().is_empty(), "group name must not be empty");
        anyhow::ensure!(name.len() <= 128, "group name is too long");
        anyhow::ensure!(
            device_ids.len() <= 50,
            "a group can contain at most 50 devices"
        );
        let mut unique = HashSet::new();
        anyhow::ensure!(
            device_ids.iter().all(|device_id| unique.insert(*device_id)),
            "group contains duplicate devices"
        );
        let key = random_key();
        let mut id = [0u8; 16];
        id.copy_from_slice(&key[..16]);
        let group = RecipientGroup {
            id,
            name: name.trim().to_string(),
            device_ids: device_ids.to_vec(),
        };
        self.store.save_recipient_group(&group)?;
        Ok(group)
    }

    pub fn list_recipient_groups(&self) -> Result<Vec<RecipientGroup>> {
        self.store.list_recipient_groups()
    }

    pub fn delete_recipient_group(&self, group_id: &GroupId) -> Result<bool> {
        self.store.delete_recipient_group(group_id)
    }

    pub fn save_entitlement(&self, account_id: &str, entitlement: &Entitlement) -> Result<()> {
        self.store.save_entitlement(account_id, entitlement)
    }

    pub fn load_entitlement(&self, account_id: &str) -> Result<Option<Entitlement>> {
        self.store.load_entitlement(account_id)
    }

    pub fn create_file_header(
        &self,
        source: &Path,
        chunk_size: u32,
        share_id: ShareId,
    ) -> Result<(ShareHeader, Vec<[u8; 32]>, KeyBytes)> {
        anyhow::ensure!(chunk_size > 0, "chunk size must be greater than zero");
        let data = std::fs::read(source)?;
        let mut hashes = Vec::new();
        let key = random_key();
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
        self.store
            .save_share(&header, "sent", &[], source.to_string_lossy().as_ref())?;
        self.store.save_chunk_hashes(&share_id, &hashes)?;
        self.store.save_index(
            &share_id,
            &ChunkIndex {
                share_id,
                chunk_hashes: hashes.clone(),
                root_hash: merkle_root(&hashes),
                signature: Vec::new(),
            },
        )?;
        let result_key = key;
        Ok((header, hashes, result_key))
    }

    pub fn resume_bitmap(&self, share_id: &ShareId) -> Result<Bitmap> {
        Ok(self
            .store
            .load_bitmap(share_id)?
            .unwrap_or_else(|| Bitmap::new(0)))
    }

    pub fn resume_bitmap_for(&self, share_id: &ShareId, chunk_count: u32) -> Result<Bitmap> {
        Ok(self
            .store
            .load_bitmap(share_id)?
            .unwrap_or_else(|| Bitmap::new(chunk_count)))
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

    pub fn save_received_header(
        &self,
        header: &ShareHeader,
        sealed_key: &[u8],
        source_ref: &str,
    ) -> Result<()> {
        self.store
            .save_share(header, "received", sealed_key, source_ref)
    }

    pub async fn send_file<C: AsyncConnection>(
        &self,
        connection: &mut C,
        source: &Path,
        header: &ShareHeader,
        hashes: &[[u8; 32]],
        key: &KeyBytes,
    ) -> Result<()> {
        anyhow::ensure!(header.kind == ShareKind::File, "share is not a file");
        anyhow::ensure!(header.chunk_size > 0, "invalid chunk size");
        anyhow::ensure!(header.chunk_count <= 1_000_000, "too many chunks");
        anyhow::ensure!(
            header.chunk_size <= 16 * 1024 * 1024 - 64,
            "chunk size exceeds the transport frame limit"
        );
        anyhow::ensure!(
            header.chunk_count as usize == hashes.len(),
            "chunk hash count mismatch"
        );

        let data = std::fs::read(source)?;
        anyhow::ensure!(
            data.chunks(header.chunk_size as usize).len() == header.chunk_count as usize,
            "source size changed since the share was prepared"
        );
        self.store
            .save_share(header, "sent", &[], source.to_string_lossy().as_ref())?;
        self.store.save_chunk_hashes(&header.id, hashes)?;

        connection
            .send(&WireMessage::Offer {
                header: header.clone(),
            })
            .await?;
        let have = match connection.receive().await? {
            Some(WireMessage::Accept { share_id, have }) if share_id == header.id => have,
            message => anyhow::bail!("expected matching Accept, received {message:?}"),
        };
        let ranges = have.missing_ranges(header.chunk_count);
        connection
            .send(&WireMessage::Want {
                share_id: header.id,
                ranges: ranges.clone(),
            })
            .await?;

        for (start, end) in ranges {
            anyhow::ensure!(
                start <= end && end <= header.chunk_count,
                "receiver requested an invalid chunk range"
            );
            for index in start..end {
                let offset = index as usize * header.chunk_size as usize;
                let end = offset
                    .saturating_add(header.chunk_size as usize)
                    .min(data.len());
                let chunk = data
                    .get(offset..end)
                    .ok_or_else(|| anyhow::anyhow!("requested chunk is outside the source file"))?;
                let is_last = index + 1 == header.chunk_count;
                let (ciphertext, actual_hash) =
                    encrypt_chunk(key, &header.id, index, is_last, chunk)
                        .map_err(anyhow::Error::msg)?;
                anyhow::ensure!(
                    hashes.get(index as usize) == Some(&actual_hash),
                    "source changed while preparing share"
                );
                connection
                    .send(&WireMessage::ChunkData {
                        share_id: header.id,
                        index,
                        ciphertext,
                    })
                    .await?;
            }
        }

        let index = ChunkIndex {
            share_id: header.id,
            chunk_hashes: hashes.to_vec(),
            root_hash: merkle_root(hashes),
            signature: Vec::new(),
        };
        connection
            .send(&WireMessage::Index {
                index: index.clone(),
            })
            .await?;
        self.store.save_index(&header.id, &index)?;
        match connection.receive().await? {
            Some(WireMessage::Receipt { share_id, .. }) if share_id == header.id => Ok(()),
            message => anyhow::bail!("expected matching Receipt, received {message:?}"),
        }
    }

    pub async fn receive_file<C: AsyncConnection>(
        &self,
        connection: &mut C,
        output: &Path,
        key: &KeyBytes,
    ) -> Result<ShareHeader> {
        self.receive_file_with_key_resolver(connection, output, |_| Ok(*key))
            .await
    }

    pub async fn receive_file_with_key_resolver<C, F>(
        &self,
        connection: &mut C,
        output: &Path,
        key_resolver: F,
    ) -> Result<ShareHeader>
    where
        C: AsyncConnection,
        F: FnOnce(&ShareHeader) -> Result<KeyBytes>,
    {
        let header = match connection.receive().await? {
            Some(WireMessage::Offer { header }) => header,
            message => anyhow::bail!("expected Offer, received {message:?}"),
        };
        anyhow::ensure!(header.kind == ShareKind::File, "share is not a file");
        anyhow::ensure!(header.chunk_size > 0, "invalid chunk size");
        anyhow::ensure!(header.chunk_count <= 1_000_000, "too many chunks");
        anyhow::ensure!(
            header.chunk_size <= 16 * 1024 * 1024 - 64,
            "chunk size exceeds the transport frame limit"
        );

        let key = key_resolver(&header)?;
        self.save_received_header(&header, &key, output.to_string_lossy().as_ref())?;
        let bitmap = self.resume_bitmap_for(&header.id, header.chunk_count)?;
        let missing_ranges = bitmap.missing_ranges(header.chunk_count);
        connection
            .send(&WireMessage::Accept {
                share_id: header.id,
                have: bitmap,
            })
            .await?;
        match connection.receive().await? {
            Some(WireMessage::Want { share_id, ranges })
                if share_id == header.id && ranges == missing_ranges => {}
            message => anyhow::bail!("expected matching Want, received {message:?}"),
        }

        let mut requested: HashSet<u32> = missing_ranges
            .iter()
            .flat_map(|&(start, end)| start..end)
            .collect();
        let mut received_hashes = HashMap::with_capacity(requested.len());
        let mut output_file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(header.chunk_count == 0)
            .open(output)?;
        while !requested.is_empty() {
            let (share_id, index, ciphertext) = match connection.receive().await? {
                Some(WireMessage::ChunkData {
                    share_id,
                    index,
                    ciphertext,
                }) => (share_id, index, ciphertext),
                message => anyhow::bail!("expected ChunkData, received {message:?}"),
            };
            anyhow::ensure!(share_id == header.id, "chunk belongs to another share");
            anyhow::ensure!(
                requested.remove(&index),
                "sender provided an unrequested or duplicate chunk"
            );
            anyhow::ensure!(
                ciphertext.len() <= header.chunk_size as usize + 16,
                "ciphertext exceeds the declared chunk size"
            );
            let plaintext = decrypt_chunk(
                &key,
                &header.id,
                index,
                index + 1 == header.chunk_count,
                &ciphertext,
            )
            .map_err(anyhow::Error::msg)?;
            anyhow::ensure!(
                index + 1 == header.chunk_count || plaintext.len() == header.chunk_size as usize,
                "non-final chunk has an invalid size"
            );
            anyhow::ensure!(
                plaintext.len() <= header.chunk_size as usize,
                "chunk exceeds the declared chunk size"
            );
            anyhow::ensure!(
                header.chunk_count == 0 || !plaintext.is_empty(),
                "non-empty file has an empty final chunk"
            );
            let offset = u64::from(index) * u64::from(header.chunk_size);
            output_file.seek(SeekFrom::Start(offset))?;
            output_file.write_all(&plaintext)?;
            received_hashes.insert(index, chunk_hash(&ciphertext));
            self.mark_chunk_received(&header.id, index, header.chunk_count)?;
        }

        let index = match connection.receive().await? {
            Some(WireMessage::Index { index }) => index,
            message => anyhow::bail!("expected Index, received {message:?}"),
        };
        anyhow::ensure!(
            index.share_id == header.id,
            "index belongs to another share"
        );
        anyhow::ensure!(
            index.chunk_hashes.len() == header.chunk_count as usize,
            "chunk index count mismatch"
        );
        anyhow::ensure!(
            merkle_root(&index.chunk_hashes) == index.root_hash,
            "chunk index root mismatch"
        );
        for (chunk, hash) in received_hashes {
            anyhow::ensure!(
                index.chunk_hashes.get(chunk as usize) == Some(&hash),
                "chunk hash does not match the signed index"
            );
        }
        self.store
            .save_chunk_hashes(&header.id, &index.chunk_hashes)?;
        self.store.save_index(&header.id, &index)?;
        output_file.flush()?;
        connection
            .send(&WireMessage::Receipt {
                share_id: header.id,
                signed: Vec::new(),
            })
            .await?;
        Ok(header)
    }
}

#[cfg(all(test, feature = "iroh-transport"))]
mod iroh_transfer_tests {
    use super::*;
    use anyhow::Context;
    use proto::RecipientKey;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use transport::IrohTransport;

    static NEXT_TEMP_ID: AtomicUsize = AtomicUsize::new(0);

    fn temp_path(label: &str) -> std::path::PathBuf {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!("sharely-iroh-{label}-{}-{id}", std::process::id()))
    }

    #[tokio::test]
    async fn core_file_transfer_runs_over_iroh() -> Result<()> {
        let source = temp_path("source");
        let output = temp_path("output");
        let contents: Vec<u8> = (0..8192).map(|index| (index % 251) as u8).collect();
        std::fs::write(&source, &contents)?;

        let sender_engine = ShareEngine::open(":memory:")?;
        let receiver_engine = ShareEngine::open(":memory:")?;
        let id = [42; 16];
        let (mut header, hashes, key) = sender_engine.create_file_header(&source, 1024, id)?;
        header.recipients = vec![RecipientKey {
            device_id: [0; 16],
            wrapped_key: key.to_vec(),
        }];

        let receiver =
            IrohTransport::bind_addr(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)).await?;
        let sender =
            IrohTransport::bind_addr(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)).await?;
        let receiver_addr = receiver.endpoint_addr();
        let (release_sender, release_receiver) = tokio::sync::oneshot::channel();

        let transfer = async {
            let send = async {
                let mut connection = sender.connect_addr(receiver_addr).await?;
                let result = sender_engine
                    .send_file(&mut connection, &source, &header, &hashes, &key)
                    .await;
                if result.is_ok() {
                    let _ = release_sender.send(());
                }
                result
            };
            let receive = async {
                let mut connection = receiver.accept().await?;
                let result = receiver_engine
                    .receive_file_with_key_resolver(&mut connection, &output, |header| {
                        let wrapped_key = header
                            .recipients
                            .first()
                            .map(|recipient| recipient.wrapped_key.as_slice())
                            .ok_or_else(|| anyhow::anyhow!("share has no recipient key"))?;
                        let key: KeyBytes = wrapped_key
                            .try_into()
                            .map_err(|_| anyhow::anyhow!("invalid content key length"))?;
                        Ok(key)
                    })
                    .await?;
                let _ = release_receiver.await;
                Ok::<_, anyhow::Error>(result)
            };
            let (sent, received) = tokio::join!(send, receive);
            if let Err(error) = sent {
                anyhow::bail!(
                    "send transfer failed: {error:#}; receive result: {:?}",
                    received.as_ref().err()
                );
            }
            received.context("receive transfer failed")?;
            Ok::<_, anyhow::Error>(())
        };
        tokio::time::timeout(std::time::Duration::from_secs(10), transfer).await??;

        assert_eq!(std::fs::read(&output)?, contents);
        std::fs::remove_file(source)?;
        std::fs::remove_file(output)?;
        Ok(())
    }
}
