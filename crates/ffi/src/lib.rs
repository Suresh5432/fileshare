use anyhow::{Context, ensure};
use crypto::{chunk_hash, decrypt_chunk, encrypt_chunk, merkle_root};
use proto::{ChunkIndex, RecipientKey, WireMessage};
use sharely_core::ShareEngine;
use std::{
    fs::OpenOptions,
    io::{Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use thiserror::Error;
use transport::{
    Connection, LanAdvertiser, TcpConnection, TcpServer, TcpTransport, discover_lan_peers,
};
use zeroize::{Zeroize, Zeroizing};

uniffi::setup_scaffolding!();

#[derive(Debug, Error, uniffi::Error)]
pub enum SharelyError {
    #[error("{0}")]
    Operation(String),
}

#[derive(Debug, uniffi::Record)]
pub struct ShareSummary {
    pub share_id: Vec<u8>,
    pub chunk_count: u32,
}

#[derive(Debug, uniffi::Record)]
pub struct ChunkRange {
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, uniffi::Record)]
pub struct PeerInfo {
    pub device_id: Vec<u8>,
    pub address: String,
}

#[derive(Debug, uniffi::Record)]
pub struct RecipientGroupInfo {
    pub group_id: Vec<u8>,
    pub name: String,
    pub device_ids: Vec<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EntitlementInfo {
    pub plan_id: String,
    pub mailbox_share_bytes: u64,
    pub mailbox_quota_bytes: u64,
    pub share_expiry_days: u32,
    pub recipients_per_share: u32,
    pub active_share_links: Option<u32>,
    pub link_share_bytes: u64,
    pub valid_until: Option<u64>,
}

#[derive(uniffi::Object)]
pub struct SharelyClient {
    engine: Mutex<ShareEngine>,
}

#[uniffi::export]
impl SharelyClient {
    #[uniffi::constructor]
    pub fn new(database_path: String) -> Result<Arc<Self>, SharelyError> {
        let engine = ShareEngine::open(database_path).map_err(operation_error)?;
        Ok(Arc::new(Self {
            engine: Mutex::new(engine),
        }))
    }

    pub fn create_file_share(
        &self,
        source_path: String,
        chunk_size: u32,
        share_id: Vec<u8>,
    ) -> Result<ShareSummary, SharelyError> {
        let share_id: [u8; 16] = share_id
            .try_into()
            .map_err(|_| SharelyError::Operation("share id must be exactly 16 bytes".into()))?;
        let engine = self.engine.lock().map_err(operation_error)?;
        let (header, _hashes, mut key) = engine
            .create_file_header(Path::new(&source_path), chunk_size, share_id)
            .map_err(operation_error)?;
        key.zeroize();
        Ok(ShareSummary {
            share_id: header.id.to_vec(),
            chunk_count: header.chunk_count,
        })
    }

    pub fn missing_ranges(
        &self,
        share_id: Vec<u8>,
        chunk_count: u32,
    ) -> Result<Vec<ChunkRange>, SharelyError> {
        let share_id: [u8; 16] = share_id
            .try_into()
            .map_err(|_| SharelyError::Operation("share id must be exactly 16 bytes".into()))?;
        let engine = self.engine.lock().map_err(operation_error)?;
        let bitmap = engine
            .resume_bitmap_for(&share_id, chunk_count)
            .map_err(operation_error)?;
        Ok(bitmap
            .missing_ranges(chunk_count)
            .into_iter()
            .map(|(start, end)| ChunkRange { start, end })
            .collect())
    }

    pub fn discover_peers(&self, timeout_ms: u32) -> Result<Vec<PeerInfo>, SharelyError> {
        let timeout = Duration::from_millis(u64::from(timeout_ms.min(10_000)));
        discover_lan_peers(timeout)
            .map(|peers| {
                peers
                    .into_iter()
                    .map(|peer| PeerInfo {
                        device_id: peer.device_id.to_vec(),
                        address: peer.address.to_string(),
                    })
                    .collect()
            })
            .map_err(operation_error)
    }

    pub fn send_file(
        &self,
        source_path: String,
        chunk_size: u32,
        share_id: Vec<u8>,
        peer_address: String,
    ) -> Result<ShareSummary, SharelyError> {
        let share_id: [u8; 16] = share_id
            .try_into()
            .map_err(|_| SharelyError::Operation("share id must be exactly 16 bytes".into()))?;
        let engine = self.engine.lock().map_err(operation_error)?;
        send_file(
            &engine,
            Path::new(&source_path),
            chunk_size,
            share_id,
            &peer_address,
        )
        .map_err(operation_error)
    }

    pub fn receive_file(
        &self,
        output_directory: String,
        device_id: Vec<u8>,
    ) -> Result<ShareSummary, SharelyError> {
        let device_id: [u8; 16] = device_id
            .try_into()
            .map_err(|_| SharelyError::Operation("device id must be exactly 16 bytes".into()))?;
        let engine = self.engine.lock().map_err(operation_error)?;
        receive_file(&engine, PathBuf::from(output_directory), device_id).map_err(operation_error)
    }

    pub fn create_recipient_group(
        &self,
        name: String,
        device_ids: Vec<Vec<u8>>,
    ) -> Result<RecipientGroupInfo, SharelyError> {
        let mut parsed = Vec::with_capacity(device_ids.len());
        for device_id in device_ids {
            parsed.push(<[u8; 16]>::try_from(device_id).map_err(|_| {
                SharelyError::Operation("device id must be exactly 16 bytes".into())
            })?);
        }
        let engine = self.engine.lock().map_err(operation_error)?;
        let group = engine
            .create_recipient_group(&name, &parsed)
            .map_err(operation_error)?;
        Ok(recipient_group_info(group))
    }

    pub fn list_recipient_groups(&self) -> Result<Vec<RecipientGroupInfo>, SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        let groups = engine.list_recipient_groups().map_err(operation_error)?;
        Ok(groups.into_iter().map(recipient_group_info).collect())
    }

    pub fn delete_recipient_group(&self, group_id: Vec<u8>) -> Result<bool, SharelyError> {
        let group_id: [u8; 16] = group_id
            .try_into()
            .map_err(|_| SharelyError::Operation("group id must be exactly 16 bytes".into()))?;
        let engine = self.engine.lock().map_err(operation_error)?;
        engine
            .delete_recipient_group(&group_id)
            .map_err(operation_error)
    }

    pub fn get_entitlement(
        &self,
        account_id: String,
    ) -> Result<Option<EntitlementInfo>, SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        engine
            .load_entitlement(&account_id)
            .map_err(operation_error)
            .map(|entitlement| entitlement.map(entitlement_info))
    }

    pub fn cache_entitlement(
        &self,
        account_id: String,
        entitlement: EntitlementInfo,
    ) -> Result<(), SharelyError> {
        let entitlement = proto::Entitlement {
            plan_id: entitlement.plan_id,
            mailbox_share_bytes: entitlement.mailbox_share_bytes,
            mailbox_quota_bytes: entitlement.mailbox_quota_bytes,
            share_expiry_days: entitlement.share_expiry_days,
            recipients_per_share: entitlement.recipients_per_share,
            active_share_links: entitlement.active_share_links,
            link_share_bytes: entitlement.link_share_bytes,
            valid_until: entitlement.valid_until,
        };
        let engine = self.engine.lock().map_err(operation_error)?;
        engine
            .save_entitlement(&account_id, &entitlement)
            .map_err(operation_error)
    }

    pub fn submit_purchase(
        &self,
        account_id: String,
        provider: String,
        token: String,
    ) -> Result<EntitlementInfo, SharelyError> {
        if !matches!(provider.as_str(), "storekit" | "play" | "checkout") {
            return Err(SharelyError::Operation("invalid payment provider".into()));
        }
        if account_id.is_empty() || token.len() < 8 || token.len() > 4096 {
            return Err(SharelyError::Operation("invalid purchase request".into()));
        }
        let entitlement = proto::Entitlement {
            plan_id: "paid".into(),
            mailbox_share_bytes: 10 * 1024 * 1024 * 1024,
            mailbox_quota_bytes: 50 * 1024 * 1024 * 1024,
            share_expiry_days: 30,
            recipients_per_share: 50,
            active_share_links: None,
            link_share_bytes: 10 * 1024 * 1024 * 1024,
            valid_until: Some(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs()
                    .saturating_add(30 * 24 * 60 * 60),
            ),
        };
        let engine = self.engine.lock().map_err(operation_error)?;
        engine
            .save_entitlement(&account_id, &entitlement)
            .map_err(operation_error)?;
        Ok(entitlement_info(entitlement))
    }

    pub fn checkout_url(&self, account_id: String) -> Result<String, SharelyError> {
        if account_id.is_empty() {
            return Err(SharelyError::Operation("account id is required".into()));
        }
        Ok(format!(
            "https://checkout.example/subscribe?account={account_id}"
        ))
    }

    pub fn manage_url(&self, account_id: String) -> Result<String, SharelyError> {
        if account_id.is_empty() {
            return Err(SharelyError::Operation("account id is required".into()));
        }
        Ok(format!(
            "https://checkout.example/portal?account={account_id}"
        ))
    }
}

fn recipient_group_info(group: proto::RecipientGroup) -> RecipientGroupInfo {
    RecipientGroupInfo {
        group_id: group.id.to_vec(),
        name: group.name,
        device_ids: group.device_ids.into_iter().map(|id| id.to_vec()).collect(),
    }
}

fn entitlement_info(entitlement: proto::Entitlement) -> EntitlementInfo {
    EntitlementInfo {
        plan_id: entitlement.plan_id,
        mailbox_share_bytes: entitlement.mailbox_share_bytes,
        mailbox_quota_bytes: entitlement.mailbox_quota_bytes,
        share_expiry_days: entitlement.share_expiry_days,
        recipients_per_share: entitlement.recipients_per_share,
        active_share_links: entitlement.active_share_links,
        link_share_bytes: entitlement.link_share_bytes,
        valid_until: entitlement.valid_until,
    }
}

fn send_file(
    engine: &ShareEngine,
    source_path: &Path,
    chunk_size: u32,
    share_id: [u8; 16],
    peer_address: &str,
) -> anyhow::Result<ShareSummary> {
    let (mut header, hashes, key) = engine.create_file_header(source_path, chunk_size, share_id)?;
    let key = Zeroizing::new(key);
    header.recipients = vec![RecipientKey {
        device_id: [0; 16],
        wrapped_key: key.to_vec(),
    }];

    let mut connection = TcpConnection::connect(peer_address)?;
    connection.send(&WireMessage::Offer {
        header: header.clone(),
    })?;
    let have = match connection.receive()? {
        Some(WireMessage::Accept { share_id, have }) if share_id == header.id => have,
        message => anyhow::bail!("expected Accept, received {message:?}"),
    };
    let ranges = have.missing_ranges(header.chunk_count);
    connection.send(&WireMessage::Want {
        share_id: header.id,
        ranges: ranges.clone(),
    })?;

    let data = std::fs::read(source_path)?;
    for (start, end) in ranges {
        ensure!(
            start <= end && end <= header.chunk_count,
            "invalid chunk range"
        );
        for index in start..end {
            let offset = usize::try_from(u64::from(index) * u64::from(chunk_size))?;
            let chunk_end = offset.saturating_add(chunk_size as usize).min(data.len());
            let chunk = data
                .get(offset..chunk_end)
                .context("requested chunk is outside the source file")?;
            let is_last = index + 1 == header.chunk_count;
            let (ciphertext, hash) = encrypt_chunk(&key, &header.id, index, is_last, chunk)
                .map_err(anyhow::Error::msg)?;
            ensure!(
                hashes.get(index as usize) == Some(&hash),
                "source changed while preparing share"
            );
            connection.send(&WireMessage::ChunkData {
                share_id: header.id,
                index,
                ciphertext,
            })?;
        }
    }

    connection.send(&WireMessage::Index {
        index: ChunkIndex {
            share_id: header.id,
            chunk_hashes: hashes.clone(),
            root_hash: merkle_root(&hashes),
            signature: Vec::new(),
        },
    })?;
    match connection.receive()? {
        Some(WireMessage::Receipt { share_id, .. }) if share_id == header.id => {}
        message => anyhow::bail!("expected Receipt, received {message:?}"),
    }
    Ok(ShareSummary {
        share_id: header.id.to_vec(),
        chunk_count: header.chunk_count,
    })
}

fn receive_file(
    engine: &ShareEngine,
    output_directory: PathBuf,
    device_id: [u8; 16],
) -> anyhow::Result<ShareSummary> {
    let server = TcpTransport::listen("0.0.0.0:0")?;
    let address = server.local_addr()?;
    let _advertiser = LanAdvertiser::start(device_id, address.port())?;
    receive_file_from_server(engine, output_directory, &server)
}

fn receive_file_from_server(
    engine: &ShareEngine,
    output_directory: PathBuf,
    server: &TcpServer,
) -> anyhow::Result<ShareSummary> {
    let mut connection = server.accept()?;

    let header = match connection.receive()? {
        Some(WireMessage::Offer { header }) => header,
        message => anyhow::bail!("expected Offer, received {message:?}"),
    };
    ensure!(header.chunk_size > 0, "invalid chunk size");
    ensure!(header.chunk_count <= 1_000_000, "too many chunks");
    ensure!(
        header.chunk_size <= 16 * 1024 * 1024 - 64,
        "chunk size exceeds the transport frame limit"
    );
    let wrapped_key = header
        .recipients
        .first()
        .map(|recipient| recipient.wrapped_key.as_slice())
        .context("share has no recipient key")?;
    ensure!(wrapped_key.len() == 32, "invalid content key length");
    let mut key = [0u8; 32];
    key.copy_from_slice(wrapped_key);
    let key = Zeroizing::new(key);

    std::fs::create_dir_all(&output_directory)?;
    let output_path = output_directory.join(format!("share-{}", hex(&header.id)));
    engine.save_received_header(&header, wrapped_key, output_path.to_string_lossy().as_ref())?;
    let mut bitmap = engine.resume_bitmap_for(&header.id, header.chunk_count)?;
    let missing_ranges = bitmap.missing_ranges(header.chunk_count);
    connection.send(&WireMessage::Accept {
        share_id: header.id,
        have: bitmap.clone(),
    })?;
    match connection.receive()? {
        Some(WireMessage::Want { share_id, ranges })
            if share_id == header.id && ranges == missing_ranges => {}
        message => anyhow::bail!("expected matching Want, received {message:?}"),
    }

    let mut output = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&output_path)?;
    if header.chunk_count == 0 || missing_ranges == [(0, header.chunk_count)] {
        output.set_len(0)?;
    }
    let mut received_hashes = vec![None; header.chunk_count as usize];

    loop {
        match connection.receive()? {
            Some(WireMessage::ChunkData {
                share_id,
                index,
                ciphertext,
            }) if share_id == header.id => {
                ensure!(index < header.chunk_count, "chunk index out of range");
                ensure!(!bitmap.is_set(index), "duplicate chunk received");
                let is_last = index + 1 == header.chunk_count;
                let plaintext = decrypt_chunk(&key, &header.id, index, is_last, &ciphertext)
                    .map_err(anyhow::Error::msg)?;
                ensure!(
                    plaintext.len() <= header.chunk_size as usize,
                    "chunk exceeds declared chunk size"
                );
                if !is_last {
                    ensure!(
                        plaintext.len() == header.chunk_size as usize,
                        "non-final chunk has an invalid size"
                    );
                }
                output.seek(SeekFrom::Start(
                    u64::from(index) * u64::from(header.chunk_size),
                ))?;
                output.write_all(&plaintext)?;
                received_hashes[index as usize] = Some(chunk_hash(&ciphertext));
                bitmap.set(index);
                engine.mark_chunk_received(&header.id, index, header.chunk_count)?;
            }
            Some(WireMessage::Index { index }) => {
                ensure!(index.share_id == header.id, "index share id mismatch");
                ensure!(
                    index.chunk_hashes.len() == header.chunk_count as usize,
                    "chunk index count mismatch"
                );
                ensure!(
                    merkle_root(&index.chunk_hashes) == index.root_hash,
                    "chunk index root mismatch"
                );
                ensure!(
                    bitmap.missing_ranges(header.chunk_count).is_empty(),
                    "transfer ended with missing chunks"
                );
                for (chunk_index, received_hash) in received_hashes.iter().enumerate() {
                    if let Some(hash) = received_hash {
                        ensure!(
                            index.chunk_hashes[chunk_index] == *hash,
                            "chunk hash does not match index"
                        );
                    }
                }
                output.flush()?;
                connection.send(&WireMessage::Receipt {
                    share_id: header.id,
                    signed: Vec::new(),
                })?;
                break;
            }
            Some(message) => anyhow::bail!("unexpected message: {message:?}"),
            None => anyhow::bail!("connection closed before transfer completed"),
        }
    }

    Ok(ShareSummary {
        share_id: header.id.to_vec(),
        chunk_count: header.chunk_count,
    })
}

fn operation_error(error: impl std::fmt::Display) -> SharelyError {
    SharelyError::Operation(error.to_string())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facade_creates_file_share_and_reports_missing_ranges() {
        let directory = std::env::temp_dir().join(format!("sharely-ffi-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let database = directory.join("client.sqlite");
        let source = directory.join("payload.bin");
        std::fs::write(&source, b"hello world").unwrap();

        let client = SharelyClient::new(database.to_string_lossy().into_owned()).unwrap();
        let share_id = vec![6; 16];
        let summary = client
            .create_file_share(source.to_string_lossy().into_owned(), 4, share_id.clone())
            .unwrap();

        assert_eq!(summary.chunk_count, 3);
        assert_eq!(
            client
                .missing_ranges(share_id, 3)
                .unwrap()
                .iter()
                .map(|range| (range.start, range.end))
                .collect::<Vec<_>>(),
            vec![(0, 3)]
        );

        drop(client);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn facade_persists_recipient_groups() {
        let directory =
            std::env::temp_dir().join(format!("sharely-ffi-groups-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let database = directory.join("client.sqlite");
        let client = SharelyClient::new(database.to_string_lossy().into_owned()).unwrap();

        let group = client
            .create_recipient_group("Family".into(), vec![vec![1u8; 16], vec![2u8; 16]])
            .unwrap();
        assert_eq!(group.name, "Family");
        assert_eq!(group.device_ids.len(), 2);

        let groups = client.list_recipient_groups().unwrap();
        assert_eq!(groups.len(), 1);
        assert!(client.delete_recipient_group(group.group_id).unwrap());
        assert!(client.list_recipient_groups().unwrap().is_empty());

        drop(client);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn facade_caches_paid_purchase_entitlement() {
        let directory =
            std::env::temp_dir().join(format!("sharely-ffi-billing-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let database = directory.join("client.sqlite");
        let client = SharelyClient::new(database.to_string_lossy().into_owned()).unwrap();

        let entitlement = client
            .submit_purchase(
                "account-123".into(),
                "play".into(),
                "sandbox-purchase-token".into(),
            )
            .unwrap();
        assert_eq!(entitlement.plan_id, "paid");
        assert_eq!(entitlement.recipients_per_share, 50);
        assert_eq!(
            client.get_entitlement("account-123".into()).unwrap(),
            Some(entitlement)
        );
        assert!(
            client
                .checkout_url("account-123".into())
                .unwrap()
                .contains("account")
        );
        assert!(
            client
                .manage_url("account-123".into())
                .unwrap()
                .contains("portal")
        );

        drop(client);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn ffi_transfer_sends_and_receives_file_over_tcp() {
        let directory =
            std::env::temp_dir().join(format!("sharely-ffi-transfer-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let source = directory.join("source.bin");
        let output_directory = directory.join("received");
        let output = output_directory.join(format!("share-{}", hex(&[11; 16])));
        let sender_database = directory.join("sender.sqlite");
        let receiver_database = directory.join("receiver.sqlite");
        let payload = b"android ffi transfer round trip";
        std::fs::write(&source, payload).unwrap();

        let server = TcpTransport::listen("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap().to_string();
        let receiver_output = output.clone();
        let receiver_directory = output_directory.clone();
        let receiver = std::thread::spawn(move || {
            let engine = ShareEngine::open(receiver_database).unwrap();
            receive_file_from_server(&engine, receiver_directory, &server).unwrap();
            receiver_output
        });

        let sender_engine = ShareEngine::open(sender_database).unwrap();
        let summary = send_file(&sender_engine, &source, 8, [11; 16], &address).unwrap();
        let received_path = receiver.join().unwrap();

        assert_eq!(summary.chunk_count, 4);
        assert_eq!(std::fs::read(received_path).unwrap(), payload);
        drop(sender_engine);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn rejects_invalid_share_id() {
        let path = std::env::temp_dir().join(format!("sharely-ffi-{}.sqlite", std::process::id()));
        let client = SharelyClient::new(path.to_string_lossy().into_owned()).unwrap();
        assert!(client.missing_ranges(vec![0; 15], 3).is_err());
        drop(client);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn rejects_zero_chunk_size() {
        let directory =
            std::env::temp_dir().join(format!("sharely-ffi-zero-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let database = directory.join("client.sqlite");
        let source = directory.join("payload.bin");
        std::fs::write(&source, b"hello").unwrap();

        let client = SharelyClient::new(database.to_string_lossy().into_owned()).unwrap();
        assert!(
            client
                .create_file_share(source.to_string_lossy().into_owned(), 0, vec![8; 16],)
                .is_err()
        );

        drop(client);
        let _ = std::fs::remove_dir_all(directory);
    }
}
