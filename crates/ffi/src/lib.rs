use sharely_core::envelope::{fingerprint, public_keys};
use sharely_core::{Blocking, LocalDevice, ShareEngine, TrustPolicy, block_on};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use thiserror::Error;
use transport::{LanAdvertiser, TcpConnection, TcpServer, TcpTransport, discover_lan_peers};
use zeroize::Zeroizing;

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
    /// Fingerprint of the device on the other end, for the user to compare with
    /// what that device shows. Empty when no transfer took place.
    pub peer_fingerprint: String,
}

#[derive(Debug, uniffi::Record)]
pub struct DeviceInfo {
    pub device_id: Vec<u8>,
    /// Ed25519 signing key followed by X25519 encryption key, 64 bytes.
    pub public_key: Vec<u8>,
    pub fingerprint: String,
    pub name: String,
}

/// The platform keystore (Keychain, Android Keystore, DPAPI, Secret Service).
/// It seals the device's 64-byte key seed; the core never stores it unsealed when
/// a keystore is supplied (ADR 0003).
#[uniffi::export(with_foreign)]
pub trait KeyStore: Send + Sync {
    fn seal(&self, plaintext: Vec<u8>) -> Result<Vec<u8>, SharelyError>;
    fn unseal(&self, sealed: Vec<u8>) -> Result<Vec<u8>, SharelyError>;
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
    device: LocalDevice,
}

#[uniffi::export]
impl SharelyClient {
    /// Opens the client without a platform keystore: the device key seed is kept
    /// unsealed in the app's private database. Apps should move to `with_keystore`.
    #[uniffi::constructor]
    pub fn new(database_path: String) -> Result<Arc<Self>, SharelyError> {
        let engine = ShareEngine::open(database_path).map_err(operation_error)?;
        let device = engine
            .load_or_create_identity(
                "sharely-device",
                |seed| Ok(seed.to_vec()),
                |sealed| Ok(Zeroizing::new(sealed.to_vec())),
            )
            .map_err(operation_error)?;
        Ok(Arc::new(Self {
            engine: Mutex::new(engine),
            device,
        }))
    }

    /// Opens the client with the device key seed sealed by the platform keystore.
    #[uniffi::constructor]
    pub fn with_keystore(
        database_path: String,
        device_name: String,
        keystore: Arc<dyn KeyStore>,
    ) -> Result<Arc<Self>, SharelyError> {
        let engine = ShareEngine::open(database_path).map_err(operation_error)?;
        let device = engine
            .load_or_create_identity(
                &device_name,
                |seed| Ok(keystore.seal(seed.to_vec())?),
                |sealed| Ok(Zeroizing::new(keystore.unseal(sealed.to_vec())?)),
            )
            .map_err(operation_error)?;
        Ok(Arc::new(Self {
            engine: Mutex::new(engine),
            device,
        }))
    }

    pub fn device_info(&self) -> DeviceInfo {
        let public = self.device.keys.public();
        DeviceInfo {
            device_id: public.device_id().to_vec(),
            public_key: [public.signing, public.encryption].concat(),
            fingerprint: self.device.fingerprint(),
            name: self.device.name.clone(),
        }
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
        let prepared = engine
            .create_file_header(Path::new(&source_path), chunk_size, share_id, &self.device)
            .map_err(operation_error)?;
        Ok(ShareSummary {
            share_id: prepared.header.id.to_vec(),
            chunk_count: prepared.header.chunk_count,
            peer_fingerprint: String::new(),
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
            &self.device,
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
        receive_file(
            &engine,
            &self.device,
            PathBuf::from(output_directory),
            device_id,
        )
        .map_err(operation_error)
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

// The app has no pairing or contacts screen yet, so LAN transfers trust the peer on
// first use and return its fingerprint for the user to compare.
fn send_file(
    engine: &ShareEngine,
    device: &LocalDevice,
    source_path: &Path,
    chunk_size: u32,
    share_id: [u8; 16],
    peer_address: &str,
) -> anyhow::Result<ShareSummary> {
    let prepared = engine.create_file_header(source_path, chunk_size, share_id, device)?;
    let connection = TcpConnection::connect(peer_address)?;
    let receiver = block_on(engine.send_file(
        &mut Blocking(connection),
        source_path,
        &prepared,
        device,
        &TrustPolicy::FirstUse,
    ))?;
    Ok(ShareSummary {
        share_id: prepared.header.id.to_vec(),
        chunk_count: prepared.header.chunk_count,
        peer_fingerprint: fingerprint(&public_keys(&receiver)?),
    })
}

fn receive_file(
    engine: &ShareEngine,
    device: &LocalDevice,
    output_directory: PathBuf,
    device_id: [u8; 16],
) -> anyhow::Result<ShareSummary> {
    let server = TcpTransport::listen("0.0.0.0:0")?;
    let address = server.local_addr()?;
    let _advertiser = LanAdvertiser::start(device_id, address.port())?;
    receive_file_from_server(engine, device, output_directory, &server)
}

fn receive_file_from_server(
    engine: &ShareEngine,
    device: &LocalDevice,
    output_directory: PathBuf,
    server: &TcpServer,
) -> anyhow::Result<ShareSummary> {
    let connection = server.accept()?;
    std::fs::create_dir_all(&output_directory)?;
    // The file name is fixed before the offer arrives; the share id is not known
    // yet, so receive into a staging name and rename once the header is verified.
    let staging = output_directory.join(format!(".incoming-{}", std::process::id()));
    let received = block_on(engine.receive_file(
        &mut Blocking(connection),
        &staging,
        device,
        &TrustPolicy::FirstUse,
    ))?;
    let output_path = output_directory.join(format!("share-{}", hex(&received.header.id)));
    std::fs::rename(&staging, &output_path)?;
    Ok(ShareSummary {
        share_id: received.header.id.to_vec(),
        chunk_count: received.header.chunk_count,
        peer_fingerprint: fingerprint(&public_keys(&received.sender)?),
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
            let client =
                SharelyClient::new(receiver_database.to_string_lossy().into_owned()).unwrap();
            let engine = client.engine.lock().unwrap();
            let summary =
                receive_file_from_server(&engine, &client.device, receiver_directory, &server)
                    .unwrap();
            (receiver_output, summary, client.device_info().fingerprint)
        });

        let sender = SharelyClient::new(sender_database.to_string_lossy().into_owned()).unwrap();
        let summary = {
            let engine = sender.engine.lock().unwrap();
            send_file(&engine, &sender.device, &source, 8, [11; 16], &address).unwrap()
        };
        let (received_path, received, receiver_fingerprint) = receiver.join().unwrap();

        assert_eq!(summary.chunk_count, 4);
        // Each side sees the other's fingerprint, which users compare on screen.
        assert_eq!(summary.peer_fingerprint, receiver_fingerprint);
        assert_eq!(received.peer_fingerprint, sender.device_info().fingerprint);
        assert_eq!(std::fs::read(received_path).unwrap(), payload);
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

    struct XorKeyStore;

    impl KeyStore for XorKeyStore {
        fn seal(&self, plaintext: Vec<u8>) -> Result<Vec<u8>, SharelyError> {
            Ok(plaintext.into_iter().map(|byte| byte ^ 0x5a).collect())
        }

        fn unseal(&self, sealed: Vec<u8>) -> Result<Vec<u8>, SharelyError> {
            self.seal(sealed)
        }
    }

    #[test]
    fn keystore_seals_the_device_seed_and_identity_persists() {
        let path =
            std::env::temp_dir().join(format!("sharely-ffi-ks-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let database = path.to_string_lossy().into_owned();
        let first =
            SharelyClient::with_keystore(database.clone(), "pixel".into(), Arc::new(XorKeyStore))
                .unwrap();
        let info = first.device_info();
        assert_eq!(info.public_key.len(), 64);
        assert_eq!(info.name, "pixel");
        drop(first);

        let second =
            SharelyClient::with_keystore(database, "ignored".into(), Arc::new(XorKeyStore))
                .unwrap();
        assert_eq!(second.device_info().device_id, info.device_id);
        drop(second);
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
