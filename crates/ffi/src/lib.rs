use sharely_core::envelope::{fingerprint, public_keys};
use sharely_core::{
    Blocking, Contact, LocalDevice, OfferedShare, ShareEngine, TrustPolicy, Verification, Watch,
    block_on, received_file_name,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use thiserror::Error;
use transport::{
    LanAdvertiser, TcpConnection, TcpServer, TcpTransport, discover_lan_peers_with_challenge,
    lan_presence_message,
};
use zeroize::Zeroizing;

uniffi::setup_scaffolding!();

mod chat;
mod directory;
mod history;
use history::{Draft, TransferRoute as Route};
pub use sharely_core::directory::DirectoryReport;
mod internet;
mod login;
mod notices;
mod people;
mod pictures;
mod profile;
mod rooms;
mod usage;
pub use chat::{
    ChatFile, ChatInfo, ChatList, ChatMessage, ChatNews, ChatPage, ChatReaction, ChatSettings,
    chat_reactions,
};
pub use history::{TransferDirection, TransferRecord, TransferRoute};
pub use internet::{InternetMode, RECEIVE_SIGNAL_KIND};
pub use login::LoginInfo;
pub use notices::{Looked, Notice};
pub use people::{
    FoundPerson, GroupMember, PeopleInfo, PersonInfo, PersonState, PublicGroup, SharedGroup,
};
pub use pictures::{
    AvatarInfo, EmojiGroup, StickerInfo, StickerPicture, avatar_picture, avatars, chat_emoji,
    sticker_picture, stickers,
};
pub use profile::{ProfileInfo, ProfileTotals};
pub use rooms::{
    NearbyCode, NearbyFile, NearbyFileStatus, NearbyKind, NearbyLink, NearbyOffer, NearbyPeer,
    NearbyRooms, NearbyState, NearbyStatus, NearbyVisibility, new_nearby_code, read_nearby_code,
};
pub use usage::{UsageInfo, UsageLine, format_bytes};

#[derive(Debug, Error, uniffi::Error)]
pub enum SharelyError {
    #[error("{0}")]
    Operation(String),
    /// A clipboard item came from a device this one does not know as the account's.
    /// Fetch the account's chain, pass it to `set_own_chain`, and offer the item again.
    #[error("{0}")]
    StaleAccountChain(String),
    /// The server could not be reached. Nothing was changed there; retry later.
    #[error("{0}")]
    Network(String),
    /// The plan's server allowance does not fit this request (mailbox space, share
    /// size, recipients, share links). The message says why and what frees room;
    /// `fetch_usage` shows how much is used.
    #[error("{0}")]
    LimitReached(String),
    /// The transfer was stopped with `TransferWatch::cancel`. The chunks already
    /// received are kept, so receiving the same share again picks up from there.
    #[error("{0}")]
    Cancelled(String),
}

#[derive(Debug, uniffi::Record)]
pub struct ShareSummary {
    pub share_id: Vec<u8>,
    pub chunk_count: u32,
    /// Fingerprint of the device on the other end, for the user to compare with
    /// what that device shows. Empty when no transfer took place.
    pub peer_fingerprint: String,
    /// The device on the other end; empty when no transfer took place. Pass it to
    /// `save_peer_as_contact` to trust it by name next time.
    pub peer_device_id: Vec<u8>,
    /// The contact that device belongs to, if any.
    pub peer_contact_name: Option<String>,
    /// Where a received file was saved: under the sender's file name, made safe
    /// and not over an existing file, in the output directory. Empty for a send.
    pub path: String,
    /// The sender's file name, which only the recipients can read; empty for a
    /// send, or if the sender gave none (the file is then `share-<id>`).
    pub file_name: String,
    /// A MIME type guessed from the file name, for opening or saving the file;
    /// empty for a send.
    pub media_type: String,
}

#[derive(Debug, uniffi::Record)]
pub struct ContactInfo {
    pub contact_id: Vec<u8>,
    pub name: String,
    /// "first_use", "fingerprint" or "qr".
    pub verification: String,
    /// Set for account contacts.
    pub user_id: Option<Vec<u8>>,
    pub devices: Vec<ContactDeviceInfo>,
}

#[derive(Debug, uniffi::Record)]
pub struct ContactDeviceInfo {
    pub device_id: Vec<u8>,
    pub name: String,
    pub fingerprint: String,
    pub revoked: bool,
}

/// The account this device belongs to, from its verified device chain.
#[derive(Debug, uniffi::Record)]
pub struct AccountInfo {
    pub user_id: Vec<u8>,
    pub devices: Vec<AccountDeviceInfo>,
}

#[derive(Debug, uniffi::Record)]
pub struct AccountDeviceInfo {
    pub device_id: Vec<u8>,
    pub name: String,
    pub is_this_device: bool,
}

/// A clipboard item from another of the user's devices.
#[derive(Debug, uniffi::Record)]
pub struct ClipboardClip {
    /// For example `text/plain` or `image/png`.
    pub mime: String,
    pub data: Vec<u8>,
    pub sender_device_id: Vec<u8>,
    /// Sender's clock; for display only.
    pub created_at: u64,
    /// Server sequence; poll `GET /v1/clipboard?after=` with `clipboard_last_seq`.
    pub seq: u64,
}

/// How to reach a device, as it published it with `publish_presence`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PresenceInfo {
    pub device_id: Vec<u8>,
    pub relay_url: Option<String>,
    pub endpoints: Vec<String>,
}

/// A signal from one of this account's devices or a contact's device.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SignalInfo {
    pub sender_device_id: Vec<u8>,
    pub sender_name: String,
    /// The contact the sender belongs to; `None` for this account's own devices.
    pub contact_id: Option<Vec<u8>>,
    pub kind: String,
    pub body: Vec<u8>,
    /// When the sender signed it, in Unix seconds.
    pub sent_at: u64,
}

/// Where this device stands with its account on the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AccountStatus {
    /// This device has no account and has not left one.
    NoAccount,
    /// This device is an active device of its account.
    Active,
    /// The account was deleted, from this device or another one; this device has
    /// left it. Contacts, shares and documents stay on the device.
    Deleted,
    /// Another device of the account removed this one; it has left the account.
    Removed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DocumentKind {
    Note,
    Folder,
    /// The op that created it has not arrived yet.
    Pending,
}

#[derive(Debug, uniffi::Record)]
pub struct DocumentSummary {
    pub doc_id: Vec<u8>,
    pub kind: DocumentKind,
    pub title: String,
    /// The `after` for `GET /v1/sync/docs/{doc_id}/ops`.
    pub last_op_seq: u64,
}

/// One file in a synced folder. Its body is kept on the server for the account's
/// devices, or, when the account's storage is full, moves as an ordinary share.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FolderFile {
    /// Relative, `/`-separated.
    pub path: String,
    pub size: u64,
    /// BLAKE3 of the file's contents, 32 bytes.
    pub content_hash: Vec<u8>,
    /// The share carrying the body, once sent.
    pub share_id: Option<Vec<u8>>,
    pub modified: u64,
    /// The body is kept on the server, so every device of the account can fetch
    /// it. Ignored by `put_folder_files`, which keeps an unchanged file's body.
    pub kept_on_server: bool,
}

/// How much the account keeps on the server for its folders.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct KeptStorage {
    pub files: u32,
    pub used_bytes: u64,
    pub quota_bytes: u64,
}

/// A document op waiting to be posted.
#[derive(Debug, uniffi::Record)]
pub struct SyncOpUpload {
    pub id: i64,
    pub doc_id: Vec<u8>,
    /// Body of `POST /v1/sync/docs/{doc_id}/ops`.
    pub item: Vec<u8>,
    /// For a snapshot, add `?snapshot_through=` with this value.
    pub snapshot_through: Option<u64>,
}

#[derive(Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SyncOpResult {
    Applied,
    AlreadyApplied,
    /// Unusable here and recorded as seen; a later snapshot carries its changes.
    Skipped {
        reason: String,
    },
}

/// The device a join request is for. Show its name and fingerprint, and approve
/// only if the fingerprint matches the one on the new device's screen.
#[derive(Debug, uniffi::Record)]
pub struct JoinRequestInfo {
    pub device_id: Vec<u8>,
    pub name: String,
    pub fingerprint: String,
    /// The account it asks to join.
    pub user_id: Vec<u8>,
}

/// What one `sync_documents` call did.
#[derive(Debug, uniffi::Record)]
pub struct DocumentSyncReport {
    /// Ops this device posted.
    pub posted: u32,
    /// Ops from other devices applied here.
    pub applied: u32,
    /// Ops that could not be used; their documents recover at the next snapshot.
    pub skipped: Vec<SkippedOp>,
    /// Documents that changed here; refresh any open view of them.
    pub changed_doc_ids: Vec<Vec<u8>>,
}

#[derive(Debug, uniffi::Record)]
pub struct SkippedOp {
    pub doc_id: Vec<u8>,
    pub reason: String,
}

/// A share link as its owner sees it.
#[derive(Debug, uniffi::Record)]
pub struct ShareLinkInfo {
    pub link_id: Vec<u8>,
    /// The full link, key included. The server does not know it. The device that made the
    /// link keeps it, sealed with its key; on others there is none.
    pub url: Option<String>,
    /// The file's name, known where `url` is.
    pub name: Option<String>,
    pub size_bytes: u64,
    pub chunk_count: u32,
    /// As the server formats it, for display.
    pub expires_at: String,
    pub download_count: u32,
    pub max_downloads: Option<u32>,
}

/// A share link downloaded by `open_share_link`.
#[derive(Debug, uniffi::Record)]
pub struct OpenedLink {
    /// Where the file was saved.
    pub path: String,
    /// The name the sender gave it, before it was made safe for the file system.
    pub file_name: String,
    pub size_bytes: u64,
}

/// A file uploaded to the server mailbox.
#[derive(Debug, uniffi::Record)]
pub struct MailboxSendInfo {
    pub share_id: Vec<u8>,
    pub chunk_count: u32,
    /// Ciphertext bytes uploaded, counted against the mailbox quota.
    pub size_bytes: u64,
    /// Devices the share was sealed to.
    pub recipient_devices: u32,
}

/// A mailbox share waiting for this device.
#[derive(Debug, uniffi::Record)]
pub struct MailboxEntry {
    pub share_id: Vec<u8>,
    pub sender_device_id: Vec<u8>,
    /// Who sent it: the contact's name, or the device's name when it is one of
    /// this account's own devices. `None` when it is neither: such a share cannot
    /// be received until the sender is added as a contact.
    pub sender_name: Option<String>,
    /// The file's name, once the sender's signature proved it. `None` when the sender is
    /// not known here, as then nothing tells whether it is genuine.
    pub file_name: Option<String>,
    pub size_bytes: u64,
    pub chunk_count: u32,
    /// Set when the share carries a file of a synced folder: that folder's title.
    /// Apps open such files from the folder, not the inbox.
    pub folder_title: Option<String>,
}

/// How a file splits for a share link, so the app can reserve the link
/// (`POST /v1/links`) before encrypting.
#[derive(Debug, uniffi::Record)]
pub struct LinkLayout {
    pub chunk_count: u32,
    /// Total ciphertext bytes (`size_bytes`).
    pub size_bytes: u64,
    /// Cipher id for `POST /v1/links`.
    pub cipher: u16,
}

/// An encrypted file ready to upload as a share link.
#[derive(Debug, uniffi::Record)]
pub struct LinkPackage {
    /// Upload file `i` to `/v1/links/<id>/chunks/<i>`, then `POST …/complete`.
    pub chunk_paths: Vec<String>,
    pub chunk_count: u32,
    pub size_bytes: u64,
    /// The link to share, key included in its `#fragment`. Treat it like the file:
    /// anyone holding it can download and read the file until it expires.
    pub url: String,
}

/// One recipient's delivery state for a sent share.
#[derive(Debug, uniffi::Record)]
pub struct RecipientStatusInfo {
    pub device_id: Vec<u8>,
    pub contact_name: Option<String>,
    /// "queued", "connecting", "sending", "awaiting_receipt", "done", "revoked" or
    /// "failed".
    pub state: String,
    /// Why the last attempt did not finish, if it did not.
    pub reason: Option<String>,
    /// Unix seconds.
    pub updated_at: u64,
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

/// The platform's background upload service: a background `URLSession` on iOS
/// and macOS, WorkManager on Android. It keeps uploading staged mailbox chunks
/// while the app is suspended or after it was stopped. Set it with
/// `SharelyClient::set_background_uploader`.
#[uniffi::export(with_foreign)]
pub trait BackgroundUploader: Send + Sync {
    /// Queue an HTTP `PUT` of the file at `staged_path` (the body is the file's
    /// bytes, `application/octet-stream`) to `url`, and return once it is queued.
    /// The URL carries its own signature, needs no token and stops working 15
    /// minutes after it was issued. When the upload ends, successfully or not,
    /// report it with `SharelyClient::background_upload_finished`. The same chunk
    /// may be queued again by `resume_background_sends`; uploading it twice is
    /// harmless. This is never called while the client holds a lock, so it may
    /// call back into the client.
    fn enqueue(
        &self,
        share_id: Vec<u8>,
        chunk_index: u32,
        staged_path: String,
        url: String,
    ) -> Result<(), SharelyError>;
}

/// How far a transfer has come. Byte counts are estimates from the chunk size:
/// only the last chunk may be smaller, so `bytes_done` and `total_bytes` can be
/// up to one chunk high.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TransferProgress {
    /// Chunks held, including any kept from an earlier attempt or another route; in a
    /// send, also those just sent.
    pub chunks_done: u32,
    pub chunk_count: u32,
    pub bytes_done: u64,
    pub total_bytes: u64,
    /// From 0 to 1; 1 for an empty file.
    pub fraction: f64,
}

impl From<sharely_core::Progress> for TransferProgress {
    fn from(progress: sharely_core::Progress) -> Self {
        let chunk_size = u64::from(progress.chunk_size);
        TransferProgress {
            chunks_done: progress.chunks_done,
            chunk_count: progress.chunk_count,
            bytes_done: u64::from(progress.chunks_done) * chunk_size,
            total_bytes: u64::from(progress.chunk_count) * chunk_size,
            fraction: if progress.chunk_count == 0 {
                1.0
            } else {
                f64::from(progress.chunks_done) / f64::from(progress.chunk_count)
            },
        }
    }
}

/// A file someone unknown wants to send, for the user to take or not.
#[derive(Debug, Clone, uniffi::Record)]
pub struct OfferedFile {
    pub device_id: Vec<u8>,
    /// What the other device calls itself. Nothing proves it; `people_met` knows whose
    /// device it is, if it is in an account.
    pub said_name: String,
    /// Made safe; empty if the sender gave none.
    pub file_name: String,
    /// At most; the last chunk may be shorter.
    pub size_bytes: u64,
}

impl OfferedFile {
    fn of(offer: &OfferedShare) -> Self {
        let name = offer.manifest.as_ref().map(|manifest| &manifest.name);
        Self {
            device_id: offer.sender.device_id.to_vec(),
            said_name: offer.sender.name.chars().take(60).collect(),
            file_name: name
                .map_or_else(String::new, |name| sharely_core::link::safe_file_name(name)),
            size_bytes: u64::from(offer.header.chunk_count) * u64::from(offer.header.chunk_size),
        }
    }
}

/// Asks the user whether to take a file, for `receive_file_asking`.
#[uniffi::export(with_foreign)]
pub trait StrangerAsker: Send + Sync {
    fn take(&self, file: OfferedFile) -> bool;
}

/// Told how a receive or a send is going. Implemented by the app.
#[uniffi::export(with_foreign)]
pub trait TransferListener: Send + Sync {
    /// Called on the thread running the transfer: once the share is known, then
    /// after each chunk. Return quickly; this must not call back into the client.
    fn progress(&self, progress: TransferProgress);
}

/// Progress and cancellation for one receive or send. Create one, pass it to the
/// transfer, and call `cancel` from any thread to stop it: a receive waiting for
/// a sender, or in the middle of a share, ends with `SharelyError::Cancelled`.
/// Use a new one for each transfer; once cancelled it stays cancelled.
#[derive(uniffi::Object)]
pub struct TransferWatch {
    watch: sharely_core::Watch,
}

#[uniffi::export]
impl TransferWatch {
    #[uniffi::constructor(default(listener = None))]
    pub fn new(listener: Option<Arc<dyn TransferListener>>) -> Arc<Self> {
        let watch = match listener {
            Some(listener) => sharely_core::Watch::with_listener(move |progress| {
                listener.progress(progress.into())
            }),
            None => sharely_core::Watch::new(),
        };
        Arc::new(TransferWatch { watch })
    }

    pub fn cancel(&self) {
        self.watch.cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.watch.is_cancelled()
    }

    /// Hold the transfer before its next chunk, or let it go on. `cancel` ends a held one.
    pub fn set_paused(&self, paused: bool) {
        self.watch.set_paused(paused);
    }

    pub fn is_paused(&self) -> bool {
        self.watch.is_paused()
    }
}

/// The watch a transfer reports to: the caller's, or one nobody looks at.
fn watch_of(watch: &Option<Arc<TransferWatch>>) -> Arc<TransferWatch> {
    watch.clone().unwrap_or_else(|| TransferWatch::new(None))
}

/// A mailbox send handed to the platform's background upload service.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BackgroundSendInfo {
    pub share_id: Vec<u8>,
    pub chunk_count: u32,
    /// Chunks the server is known to have.
    pub uploaded_chunks: u32,
    /// Ciphertext bytes, counted against the mailbox quota.
    pub size_bytes: u64,
    /// Devices the share was sealed to.
    pub recipient_devices: u32,
    /// "uploading": chunks are queued, or waiting for `resume_background_sends`
    /// (for example while offline). "complete": the recipients can download it and
    /// the staged files are deleted. "failed": the server refused or no longer has
    /// the share (for example it expired); its staged files are deleted. Send the
    /// file again.
    pub state: String,
    /// Why the last step failed, if it did: a network error while "uploading", or
    /// the server's refusal for "failed".
    pub error: Option<String>,
}

#[derive(Debug, uniffi::Record)]
pub struct ChunkRange {
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, uniffi::Record)]
pub struct PeerInfo {
    /// A random id the receiver picked for this session; it names no device.
    pub device_id: Vec<u8>,
    pub address: String,
    /// Who it is, when it proved to be one of this account's other devices or a
    /// contact's device: the device name, or the contact's name. A hint for
    /// choosing; the transfer itself checks the device again.
    pub name: Option<String>,
    pub is_own_device: bool,
    /// The contact it belongs to, for a contact's device.
    pub contact_id: Option<Vec<u8>>,
    /// What a device that is not known calls itself: its owner's username, or the device's
    /// name. Nothing proves it, so show it as a claim and never trust by it.
    pub said_name: Option<String>,
}

#[derive(Debug, uniffi::Record)]
pub struct RecipientGroupInfo {
    pub group_id: Vec<u8>,
    pub name: String,
    /// Contacts in the group. A send reaches the devices each has at the time.
    pub contact_ids: Vec<Vec<u8>>,
    /// The devices a send to the group reaches now: its contacts' current devices
    /// and its other trusted devices, not this one.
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

/// What `purchase_options` reports.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PurchaseOptionsInfo {
    /// Card checkout through `checkout_url` is available.
    pub card_checkout: bool,
    pub play: Option<StoreProductsInfo>,
    pub storekit: Option<StoreProductsInfo>,
}

/// A store's products, and the token that binds a purchase to this account.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StoreProductsInfo {
    pub product_ids: Vec<String>,
    pub account_token: String,
}

/// A QR code to draw: `size` by `size` modules, row by row, `true` for dark.
/// Leave a light margin of four modules around it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct QrCode {
    pub size: u32,
    pub modules: Vec<bool>,
}

/// Encode text, such as a join request or an account id, as a QR code
/// (error correction level M).
#[uniffi::export]
pub fn qr_code(text: String) -> Result<QrCode, SharelyError> {
    let code = qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::M)
        .map_err(|error| SharelyError::Operation(format!("cannot make a QR code: {error}")))?;
    let size = code.width() as u32;
    let modules = code
        .to_colors()
        .into_iter()
        .map(|color| color == qrcode::Color::Dark)
        .collect();
    Ok(QrCode { size, modules })
}

#[derive(uniffi::Object)]
pub struct SharelyClient {
    engine: Mutex<ShareEngine>,
    /// Where the engine keeps its data, for `transfer_engine`.
    database: PathBuf,
    device: LocalDevice,
    /// Devices met in transfers this session, so the app can save one as a contact.
    recent_peers: Mutex<HashMap<[u8; 16], proto::DeviceRecord>>,
    /// Set by `connect_server`. Holds the login token in memory only.
    server: Mutex<Option<Arc<sharely_net::ServerClient>>>,
    /// Set by `set_background_uploader`.
    uploader: Mutex<Option<Arc<dyn BackgroundUploader>>>,
    /// Set by `set_internet_mode`.
    internet_mode: Mutex<InternetMode>,
    chat: Mutex<chat::ChatState>,
    /// Names of files that wait, so that each header is fetched once.
    inbox_names: Mutex<HashMap<[u8; 16], String>>,
    /// Waiting shares from unknown senders for which the account was already looked up.
    inbox_strangers: Mutex<HashSet<[u8; 16]>>,
}

#[uniffi::export]
impl SharelyClient {
    /// Opens the client without a platform keystore: the device key seed is kept
    /// unsealed in the app's private database. Apps should move to `with_keystore`.
    #[uniffi::constructor]
    pub fn new(database_path: String) -> Result<Arc<Self>, SharelyError> {
        let engine = ShareEngine::open(&database_path).map_err(operation_error)?;
        let device = engine
            .load_or_create_identity(
                "sharely-device",
                |seed| Ok(seed.to_vec()),
                |sealed| Ok(Zeroizing::new(sealed.to_vec())),
            )
            .map_err(operation_error)?;
        Ok(Arc::new(Self {
            engine: Mutex::new(engine),
            database: PathBuf::from(database_path),
            device,
            recent_peers: Mutex::default(),
            server: Mutex::default(),
            uploader: Mutex::default(),
            internet_mode: Mutex::new(InternetMode::Relayed),
            chat: Mutex::default(),
            inbox_names: Mutex::default(),
            inbox_strangers: Mutex::default(),
        }))
    }

    /// Opens the client with the device key seed sealed by the platform keystore.
    /// A database made by `new` has its seed sealed on first open and can no
    /// longer be opened with `new`. If the keystore has lost its key (a restored
    /// backup, a cleared keystore) this fails: the device's keys are gone.
    #[uniffi::constructor]
    pub fn with_keystore(
        database_path: String,
        device_name: String,
        keystore: Arc<dyn KeyStore>,
    ) -> Result<Arc<Self>, SharelyError> {
        let engine = ShareEngine::open(&database_path).map_err(operation_error)?;
        let device = engine
            .load_or_create_sealed_identity(
                &device_name,
                |seed| Ok(keystore.seal(seed.to_vec())?),
                |sealed| Ok(Zeroizing::new(keystore.unseal(sealed.to_vec())?)),
            )
            .map_err(operation_error)?;
        Ok(Arc::new(Self {
            engine: Mutex::new(engine),
            database: PathBuf::from(database_path),
            device,
            recent_peers: Mutex::default(),
            server: Mutex::default(),
            uploader: Mutex::default(),
            internet_mode: Mutex::new(InternetMode::Relayed),
            chat: Mutex::default(),
            inbox_names: Mutex::default(),
            inbox_strangers: Mutex::default(),
        }))
    }

    /// Choose the server this client talks to. The URL must be `https`; plain
    /// `http` is accepted only for localhost. Nothing is sent until a server method
    /// is called. Replaces any earlier server and its login.
    pub fn connect_server(&self, server_url: String) -> Result<(), SharelyError> {
        let server = sharely_net::ServerClient::new(&server_url).map_err(network_error)?;
        *self.server.lock().map_err(operation_error)? = Some(Arc::new(server));
        Ok(())
    }

    /// Create this device's account and register it with the server. The account
    /// is a device chain starting at this device; there is no password. Safe to
    /// call again after a failure: a chain already created locally is uploaded as
    /// it is, and an account the server already holds is adopted.
    pub fn create_account(&self) -> Result<AccountInfo, SharelyError> {
        let server = self.server()?;
        let chain = {
            let engine = self.engine.lock().map_err(operation_error)?;
            match engine.own_chain().map_err(operation_error)? {
                Some(chain) => chain,
                None => {
                    let chain = vec![
                        crypto::chain::genesis(&self.device.keys, &self.device.name, unix_now())
                            .map_err(operation_error)?,
                    ];
                    // Saved before the upload, so a retry sends the same account.
                    engine
                        .set_own_chain(&self.device.keys, &chain)
                        .map_err(operation_error)?;
                    chain
                }
            }
        };
        match server.create_account(&chain) {
            Ok(_) => self.mark_registered(&server)?,
            // Registered by an earlier attempt, or since extended by another device.
            Err(error) if error.status() == Some(409) => return self.refresh_account(),
            Err(error) => return Err(network_error(error)),
        }
        self.own_account()?
            .ok_or_else(|| SharelyError::Operation("account was not saved".into()))
    }

    /// Fetch this account's device chain from the server and apply it, picking up
    /// devices added or revoked elsewhere. The chain is verified and must extend
    /// the one this device already holds.
    ///
    /// If the account was deleted, or another device removed this one, the device
    /// leaves the account and this fails; `account_status` then says which.
    pub fn refresh_account(&self) -> Result<AccountInfo, SharelyError> {
        match self.sync_own_account()? {
            AccountStatus::Active => self
                .own_account()?
                .ok_or_else(|| SharelyError::Operation("account was not saved".into())),
            AccountStatus::Deleted => Err(SharelyError::Operation(
                "This account was deleted, so this device has left it.".into(),
            )),
            AccountStatus::Removed => Err(SharelyError::Operation(
                "Another device removed this one from the account, so it has left it.".into(),
            )),
            AccountStatus::NoAccount => Err(SharelyError::Operation(
                "this device has no account; call create_account".into(),
            )),
        }
    }

    /// Ask the server whether this device is still in its account, and leave the
    /// account locally if it was deleted or this device was removed. A removal
    /// counts only if another device of the account signed it, and a deletion only
    /// if this server held the account before: a server, or a wrong server URL,
    /// cannot make the device leave on its word alone. Call it when the app starts
    /// or comes to the front, and show a notice for `Deleted` and `Removed`.
    pub fn account_status(&self) -> Result<AccountStatus, SharelyError> {
        let has_account = self
            .engine
            .lock()
            .map_err(operation_error)?
            .own_devices()
            .map_err(operation_error)?
            .is_some();
        if has_account {
            self.sync_own_account()
        } else {
            self.left_account_status()
        }
    }

    /// The last `account_status` without asking the server: `Deleted` or `Removed`
    /// after the device left its account, until `dismiss_account_notice` or until it
    /// creates or joins another account.
    pub fn left_account_status(&self) -> Result<AccountStatus, SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        if engine.own_devices().map_err(operation_error)?.is_some() {
            return Ok(AccountStatus::Active);
        }
        Ok(
            match engine
                .left_own_account()
                .map_err(operation_error)?
                .as_deref()
            {
                Some(LEFT_DELETED) => AccountStatus::Deleted,
                Some(LEFT_REMOVED) => AccountStatus::Removed,
                _ => AccountStatus::NoAccount,
            },
        )
    }

    /// Stop reporting that this device left its last account, once the user has
    /// seen the notice.
    pub fn dismiss_account_notice(&self) -> Result<(), SharelyError> {
        self.engine
            .lock()
            .map_err(operation_error)?
            .dismiss_left_own_account()
            .map_err(operation_error)
    }

    /// Step 1 of adding this device to an existing account: a request to carry to
    /// a device already in the account (as a QR code, or pasted). `user_id` is the
    /// account's id, shown on that device. Show `device_info().fingerprint` next to
    /// it so the user can compare.
    pub fn join_request(&self, user_id: Vec<u8>) -> Result<String, SharelyError> {
        let user_id: [u8; 32] = user_id
            .try_into()
            .map_err(|_| SharelyError::Operation("user id must be 32 bytes".into()))?;
        sharely_core::account::join_request(&self.device.keys, &self.device.name, &user_id)
            .map_err(operation_error)
    }

    /// Read a join request on the approving device, to show what it would add.
    pub fn describe_join_request(&self, request: String) -> Result<JoinRequestInfo, SharelyError> {
        let (user_id, device, _) =
            sharely_core::account::read_join_request(&request).map_err(operation_error)?;
        Ok(JoinRequestInfo {
            fingerprint: sharely_core::account::device_fingerprint(&device),
            device_id: device.device_id.to_vec(),
            name: device.name,
            user_id: user_id.to_vec(),
        })
    }

    /// Step 2, on a device already in the account: add the requesting device to
    /// the account's chain and upload it. Approve only after the user compared
    /// fingerprints. Documents are re-sent as snapshots the new device can read.
    pub fn approve_device(&self, request: String) -> Result<AccountInfo, SharelyError> {
        let server = self.server()?;
        let user_id = self.own_user_id()?;
        // Pick up devices added elsewhere first, so the new chain extends the
        // server's.
        self.refresh_account()?;
        let (chain, _) = self
            .engine
            .lock()
            .map_err(operation_error)?
            .approve_join(&self.device.keys, &request, unix_now())
            .map_err(operation_error)?;
        server
            .update_chain(&user_id, &chain)
            .map_err(network_error)?;
        let engine = self.engine.lock().map_err(operation_error)?;
        let set = engine
            .set_own_chain(&self.device.keys, &chain)
            .map_err(operation_error)?;
        Ok(account_info(&set, &self.device))
    }

    /// Remove another device from the account, for example a lost phone. It can
    /// no longer sign in, and nothing sent after this reaches it; what it already
    /// received stays on it. Unsent document edits are re-sealed for the devices
    /// left. Call `sync_documents` afterwards to send them.
    pub fn revoke_device(&self, device_id: Vec<u8>) -> Result<AccountInfo, SharelyError> {
        let device_id = id16(device_id, "device id")?;
        let server = self.server()?;
        let user_id = self.own_user_id()?;
        self.refresh_account()?;
        self.check_not_key_device(&device_id)?;
        let chain = self
            .engine
            .lock()
            .map_err(operation_error)?
            .revoke_device(&self.device.keys, &device_id, unix_now())
            .map_err(operation_error)?;
        server
            .update_chain(&user_id, &chain)
            .map_err(network_error)?;
        let engine = self.engine.lock().map_err(operation_error)?;
        let set = engine
            .set_own_chain(&self.device.keys, &chain)
            .map_err(operation_error)?;
        Ok(account_info(&set, &self.device))
    }

    /// Delete the account and everything it stored on the server: its devices,
    /// shares and links, clipboard, synced documents and plan. It cannot be
    /// undone. This device then has no account; its contacts, received files and
    /// local copies of documents stay. The account's other devices can no longer
    /// sign in. A subscription bought through an app store must be cancelled
    /// there.
    pub fn delete_account(&self) -> Result<(), SharelyError> {
        let server = self.server()?;
        let user_id = self.own_user_id()?;
        server
            .delete_account(&self.device.keys, &user_id)
            .map_err(network_error)?;
        self.engine
            .lock()
            .map_err(operation_error)?
            .forget_own_account()
            .map_err(operation_error)
    }

    /// Step 3, on the new device once its request was approved: fetch the
    /// account's chain, which must list this device, and join the account.
    pub fn join_account(&self, user_id: Vec<u8>) -> Result<AccountInfo, SharelyError> {
        let user_id: [u8; 32] = user_id
            .try_into()
            .map_err(|_| SharelyError::Operation("user id must be 32 bytes".into()))?;
        let server = self.server()?;
        let (chain, set) = server.fetch_chain(&user_id).map_err(network_error)?;
        if !set.is_active(&self.device.keys.public().device_id()) {
            return Err(SharelyError::Operation(
                "this device has not been approved yet".into(),
            ));
        }
        let engine = self.engine.lock().map_err(operation_error)?;
        let set = engine
            .set_own_chain(&self.device.keys, &chain)
            .map_err(operation_error)?;
        engine
            .mark_own_account_registered(server.base_url())
            .map_err(operation_error)?;
        Ok(account_info(&set, &self.device))
    }

    /// Log this device in to the server by signing a challenge with its device
    /// key. Other server methods do this on their own; call it to check that the
    /// server knows this device.
    pub fn sign_in(&self) -> Result<(), SharelyError> {
        let server = self.server()?;
        server.sign_in(&self.device.keys).map_err(network_error)?;
        self.mark_registered(&server)
    }

    /// Register this device's push token so the server can wake it when a mailbox
    /// share, clipboard item or note change is waiting. `platform` is "apns" (iOS
    /// and macOS) or "fcm" (Android). Pushes carry no content: the app fetches
    /// what is waiting with its own sign-in. Call it at every launch and whenever
    /// the platform hands out a new token; it replaces any earlier one.
    pub fn register_push_token(&self, platform: String, token: String) -> Result<(), SharelyError> {
        if !matches!(platform.as_str(), "apns" | "fcm") {
            return Err(SharelyError::Operation(
                "push platform must be \"apns\" or \"fcm\"".into(),
            ));
        }
        if token.is_empty() || token.len() > MAX_PUSH_TOKEN_BYTES {
            return Err(SharelyError::Operation(format!(
                "push token must be 1 to {MAX_PUSH_TOKEN_BYTES} bytes"
            )));
        }
        let server = self.server()?;
        self.own_user_id()?;
        server
            .register_push(&self.device.keys, &platform, &token)
            .map_err(network_error)
    }

    /// Stop push wake-ups for this device, for example when the user turns
    /// notifications off. Removing a device or deleting the account does this too.
    pub fn unregister_push_token(&self) -> Result<(), SharelyError> {
        let server = self.server()?;
        self.own_user_id()?;
        server
            .unregister_push(&self.device.keys)
            .map_err(network_error)
    }

    /// Send one opt-in crash report to this account's server. The app must only
    /// call this when the user enabled crash reporting. `message` is the exception
    /// type and `stack` its frames: never pass file contents, keys, chat messages,
    /// contacts or chunks. Reports without an account or server are refused, and
    /// the server keeps them for 30 days.
    pub fn submit_crash_report(
        &self,
        app: String,
        version: String,
        message: String,
        stack: String,
        occurred_at: u64,
    ) -> Result<(), SharelyError> {
        let server = self.server()?;
        self.own_user_id()?;
        let occurred_at = i64::try_from(occurred_at).map_err(|_| {
            SharelyError::Operation("crash report time is too far in the future".into())
        })?;
        server
            .submit_crash_report(
                &self.device.keys,
                &app,
                &version,
                &message,
                &stack,
                occurred_at,
            )
            .map_err(network_error)
    }

    /// Tell this account's devices and contacts how to reach this device directly
    /// for `ttl_seconds` (30 to 3600): a relay URL and up to 16 direct addresses.
    /// Publish again before it expires to stay reachable. The server and any
    /// signed-in device can read it, so it is only a hint: a connection must still
    /// prove this device's key.
    pub fn publish_presence(
        &self,
        relay_url: Option<String>,
        endpoints: Vec<String>,
        ttl_seconds: u32,
    ) -> Result<(), SharelyError> {
        if !(MIN_PRESENCE_TTL_SECS..=MAX_PRESENCE_TTL_SECS).contains(&ttl_seconds) {
            return Err(SharelyError::Operation(format!(
                "presence lasts {MIN_PRESENCE_TTL_SECS} to {MAX_PRESENCE_TTL_SECS} seconds"
            )));
        }
        if let Some(url) = &relay_url
            && !(url.starts_with("https://") || url.starts_with("http://"))
        {
            return Err(SharelyError::Operation(
                "relay URL must start with https:// or http://".into(),
            ));
        }
        if endpoints.len() > MAX_PRESENCE_ENDPOINTS {
            return Err(SharelyError::Operation(format!(
                "at most {MAX_PRESENCE_ENDPOINTS} endpoints"
            )));
        }
        let server = self.server()?;
        self.own_user_id()?;
        server
            .put_presence(
                &self.device.keys,
                relay_url.as_deref(),
                &endpoints,
                ttl_seconds,
            )
            .map_err(network_error)
    }

    /// Stop advertising how to reach this device, for example when the app goes
    /// to the background.
    pub fn withdraw_presence(&self) -> Result<(), SharelyError> {
        let server = self.server()?;
        self.own_user_id()?;
        server
            .delete_presence(&self.device.keys)
            .map_err(network_error)
    }

    /// How to reach one of this account's devices or a contact's device, if it
    /// has published its presence. `None` if it has not, or it expired. Refuses
    /// devices this one does not know.
    pub fn device_presence(
        &self,
        device_id: Vec<u8>,
    ) -> Result<Option<PresenceInfo>, SharelyError> {
        let device_id = device_id_arg(device_id)?;
        let server = self.server()?;
        self.known_signal_peer(&device_id)?;
        let presence = server
            .get_presence(&self.device.keys, &device_id)
            .map_err(network_error)?;
        Ok(presence.map(|presence| PresenceInfo {
            device_id: device_id.to_vec(),
            relay_url: presence.relay_url,
            endpoints: presence.endpoints,
        }))
    }

    /// Send a signal to one of this account's devices or a contact's device,
    /// through the server, for example to set up a direct connection. `kind` is 1
    /// to 64 characters of a-z, 0-9, '.', '-' and '_'; `body` is at most 16 KiB.
    /// It is signed by this device but not encrypted, so the server can read it.
    /// The recipient gets it from `receive_signals` within 15 minutes, or never.
    pub fn send_signal(
        &self,
        device_id: Vec<u8>,
        kind: String,
        body: Vec<u8>,
    ) -> Result<(), SharelyError> {
        let device_id = device_id_arg(device_id)?;
        let server = self.server()?;
        self.known_signal_peer(&device_id)?;
        let signed = sharely_core::signal::sign_signal(
            &self.device.keys,
            &device_id,
            &kind,
            &body,
            unix_now(),
        )
        .map_err(operation_error)?;
        server
            .send_signal(&self.device.keys, &device_id, &kind, &signed)
            .map_err(network_error)
    }

    /// Fetch the signals waiting for this device, oldest first, and remove them
    /// from the server. Only signals signed by one of this account's devices or a
    /// contact's device, addressed to this device and at most 15 minutes old are
    /// returned; the rest are dropped. Call it again while it returns signals,
    /// since one call takes at most 100.
    pub fn receive_signals(&self) -> Result<Vec<SignalInfo>, SharelyError> {
        let server = self.server()?;
        self.own_user_id()?;
        let queued = server
            .list_signals(&self.device.keys)
            .map_err(network_error)?;
        let now = unix_now();
        let mut received = Vec::new();
        for signal in queued {
            let opened = {
                let engine = self.engine.lock().map_err(operation_error)?;
                engine
                    .open_signal(
                        &self.device.keys,
                        &signal.sender,
                        &signal.kind,
                        &signal.signed,
                        now,
                    )
                    .ok()
                    .map(|(record, opened)| {
                        let contact_id = engine
                            .contact_for_device(&record.device_id)
                            .ok()
                            .flatten()
                            .map(|contact| contact.id.to_vec());
                        (record, opened, contact_id)
                    })
            };
            // Removed before it is returned; if removing fails, the call fails and
            // the signal is offered again next time instead of being lost.
            server
                .acknowledge_signal(&self.device.keys, signal.signal_id)
                .map_err(network_error)?;
            let Some((record, opened, contact_id)) = opened else {
                continue;
            };
            let first = self
                .engine
                .lock()
                .map_err(operation_error)?
                .first_sighting(&signal.signed, opened.sent_at, now)
                .map_err(operation_error)?;
            if !first {
                continue;
            }
            received.push(SignalInfo {
                sender_device_id: record.device_id.to_vec(),
                sender_name: record.name,
                contact_id,
                kind: opened.kind,
                body: opened.body,
                sent_at: opened.sent_at,
            });
        }
        Ok(received)
    }

    /// Fetch the account's plan and limits from the server and cache them. Read
    /// the cached copy offline with `get_entitlement` and the hex user id.
    pub fn fetch_entitlement(&self) -> Result<EntitlementInfo, SharelyError> {
        let server = self.server()?;
        let user_id = self.own_user_id()?;
        let entitlement = server
            .entitlement(&self.device.keys)
            .map_err(network_error)?;
        let engine = self.engine.lock().map_err(operation_error)?;
        engine
            .save_entitlement(&hex(&user_id), &entitlement)
            .map_err(operation_error)?;
        Ok(entitlement_info(entitlement))
    }

    /// What this server sells and how: whether card checkout is available
    /// (`checkout_url`), and for Google Play and the App Store the product ids
    /// and the account token to buy with. Pass `play.account_token` to Play
    /// Billing as the obfuscated account id, and `storekit.account_token` to
    /// StoreKit as the `appAccountToken` (it is a UUID); the server refuses
    /// purchases made without them.
    pub fn purchase_options(&self) -> Result<PurchaseOptionsInfo, SharelyError> {
        let server = self.server()?;
        let options = server
            .purchase_options(&self.device.keys)
            .map_err(network_error)?;
        let store = |store: Option<sharely_net::StoreOptions>| {
            store.map(|store| StoreProductsInfo {
                product_ids: store.product_ids,
                account_token: store.account_token,
            })
        };
        Ok(PurchaseOptionsInfo {
            card_checkout: options.stripe,
            play: store(options.play),
            storekit: store(options.storekit),
        })
    }

    /// Hand a completed store purchase to the server and cache the plan it
    /// grants. `provider` is `play`, with the purchase token, or `storekit`,
    /// with the transaction's `jwsRepresentation`. The server checks the
    /// purchase with the store (and acknowledges Play purchases), so call this
    /// for every purchase the store reports, including restored ones and ones
    /// delivered while the app was closed.
    pub fn submit_purchase(
        &self,
        provider: String,
        token: String,
    ) -> Result<EntitlementInfo, SharelyError> {
        if !matches!(provider.as_str(), "play" | "storekit") {
            return Err(SharelyError::Operation(
                "provider must be play or storekit".into(),
            ));
        }
        let server = self.server()?;
        let user_id = self.own_user_id()?;
        let entitlement = server
            .submit_purchase(&self.device.keys, &provider, &token)
            .map_err(network_error)?;
        let engine = self.engine.lock().map_err(operation_error)?;
        engine
            .save_entitlement(&hex(&user_id), &entitlement)
            .map_err(operation_error)?;
        Ok(entitlement_info(entitlement))
    }

    /// A card checkout page (Stripe) for the paid plan, for desktop and the
    /// web. Open it in the browser, then call `fetch_entitlement` when the user
    /// comes back. Mobile apps buy through their store instead.
    pub fn checkout_url(&self) -> Result<String, SharelyError> {
        self.server()?
            .checkout_url(&self.device.keys)
            .map_err(network_error)
    }

    /// The card billing portal (Stripe), where someone who paid by card
    /// changes their card or cancels. Store subscriptions are managed in the
    /// store's own settings.
    pub fn billing_portal_url(&self) -> Result<String, SharelyError> {
        self.server()?
            .billing_portal_url(&self.device.keys)
            .map_err(network_error)
    }

    /// Upload a file to the server mailbox for every device of a contact. The
    /// contact's devices download it later with `receive_from_mailbox`, even if
    /// none of them is online now.
    pub fn send_to_contact_via_mailbox(
        &self,
        source_path: String,
        chunk_size: u32,
        contact_id: Vec<u8>,
    ) -> Result<MailboxSendInfo, SharelyError> {
        self.recorded(
            Draft::send(Route::Mailbox, &source_path, self.contact_name(&contact_id)),
            |draft, info: &MailboxSendInfo| draft.share_id(&info.share_id),
            || {
                let contact_id = id16(contact_id, "contact id")?;
                self.send_via_mailbox(
                    source_path,
                    MailboxSource::New { chunk_size },
                    &Watch::default(),
                    |engine, _| engine.contact_recipients(&contact_id),
                )
            },
        )
    }

    /// Put a share this device started over the LAN or the internet (same
    /// `share_id`, same `source_path`) in the server mailbox for one of this
    /// account's devices or a contact's device, for example when the receiver
    /// left the network before it finished. The receiver's `receive_from_mailbox`
    /// into the folder it was receiving into then fetches only the chunks it
    /// does not have yet. Refused if the file changed since the share was made.
    pub fn send_share_via_mailbox(
        &self,
        share_id: Vec<u8>,
        source_path: String,
        device_id: Vec<u8>,
    ) -> Result<MailboxSendInfo, SharelyError> {
        self.recorded(
            Draft::send(
                Route::Mailbox,
                &source_path,
                self.device_contact_name(&device_id),
            ),
            |draft, info: &MailboxSendInfo| draft.share_id(&info.share_id),
            || {
                let share_id = id16(share_id, "share id")?;
                let device_id = id16(device_id, "device id")?;
                if device_id == self.device.keys.public().device_id() {
                    return Err(SharelyError::Operation(
                        "a share cannot be sent to this device itself".into(),
                    ));
                }
                self.send_via_mailbox(
                    source_path,
                    MailboxSource::Existing(share_id),
                    &Watch::default(),
                    |engine, _| {
                        let record = engine.known_device(&device_id)?.ok_or_else(|| {
                            anyhow::anyhow!(
                                "that device is neither one of this account's nor a contact's"
                            )
                        })?;
                        Ok(vec![public_keys(&record)?])
                    },
                )
            },
        )
    }

    /// Upload a file to the server mailbox for this account's other devices.
    pub fn send_to_own_devices_via_mailbox(
        &self,
        source_path: String,
        chunk_size: u32,
    ) -> Result<MailboxSendInfo, SharelyError> {
        self.recorded(
            Draft::send(Route::Mailbox, &source_path, Some("Your devices".into())),
            |draft, info: &MailboxSendInfo| draft.share_id(&info.share_id),
            || {
                self.send_via_mailbox(
                    source_path,
                    MailboxSource::New { chunk_size },
                    &Watch::default(),
                    |engine, me| {
                        let devices = engine.own_other_devices(me)?;
                        anyhow::ensure!(!devices.is_empty(), "this account has no other devices");
                        Ok(devices)
                    },
                )
            },
        )
    }

    /// Upload a file to the server mailbox for every device in a recipient group
    /// that this device still trusts.
    pub fn send_to_group_via_mailbox(
        &self,
        source_path: String,
        chunk_size: u32,
        group_id: Vec<u8>,
    ) -> Result<MailboxSendInfo, SharelyError> {
        self.recorded(
            Draft::send(Route::Mailbox, &source_path, self.group_name(&group_id)),
            |draft, info: &MailboxSendInfo| draft.share_id(&info.share_id),
            || {
                let group_id = id16(group_id, "group id")?;
                self.send_via_mailbox(
                    source_path,
                    MailboxSource::New { chunk_size },
                    &Watch::default(),
                    |engine, me| engine.group_recipients(&group_id, me),
                )
            },
        )
    }

    /// Set the platform's background upload service, used by the
    /// `send_..._in_background` calls and `resume_background_sends`. Set it at
    /// every launch, before resuming.
    pub fn set_background_uploader(
        &self,
        uploader: Arc<dyn BackgroundUploader>,
    ) -> Result<(), SharelyError> {
        *self.uploader.lock().map_err(operation_error)? = Some(uploader);
        Ok(())
    }

    /// Like `send_to_contact_via_mailbox`, but the upload continues while the app
    /// is suspended: the file is encrypted into chunk files under
    /// `staging_directory` (an app cache folder; the file needs that much free
    /// space again), and each chunk is handed to the background uploader. Report
    /// each finished upload with `background_upload_finished`; the share reaches
    /// the recipients once every chunk is in. If the server cannot be reached the
    /// send is kept as "uploading" for `resume_background_sends`.
    pub fn send_to_contact_in_background(
        &self,
        source_path: String,
        chunk_size: u32,
        contact_id: Vec<u8>,
        staging_directory: String,
    ) -> Result<BackgroundSendInfo, SharelyError> {
        let name = self.contact_name(&contact_id);
        let contact_id = id16(contact_id, "contact id")?;
        self.send_in_background(
            source_path,
            chunk_size,
            staging_directory,
            name,
            |engine, _| engine.contact_recipients(&contact_id),
        )
    }

    /// Like `send_to_group_via_mailbox`, through the background uploader. See
    /// `send_to_contact_in_background`.
    pub fn send_to_group_in_background(
        &self,
        source_path: String,
        chunk_size: u32,
        group_id: Vec<u8>,
        staging_directory: String,
    ) -> Result<BackgroundSendInfo, SharelyError> {
        let name = self.group_name(&group_id);
        let group_id = id16(group_id, "group id")?;
        self.send_in_background(
            source_path,
            chunk_size,
            staging_directory,
            name,
            |engine, me| engine.group_recipients(&group_id, me),
        )
    }

    /// Like `send_to_own_devices_via_mailbox`, through the background uploader.
    /// See `send_to_contact_in_background`.
    pub fn send_to_own_devices_in_background(
        &self,
        source_path: String,
        chunk_size: u32,
        staging_directory: String,
    ) -> Result<BackgroundSendInfo, SharelyError> {
        let name = Some("Your devices".into());
        self.send_in_background(
            source_path,
            chunk_size,
            staging_directory,
            name,
            |engine, me| {
                let devices = engine.own_other_devices(me)?;
                anyhow::ensure!(!devices.is_empty(), "this account has no other devices");
                Ok(devices)
            },
        )
    }

    /// Report that the background uploader finished a chunk, with the HTTP status
    /// it got (0 if no response arrived). Once every chunk is in, the share is
    /// completed on the server and its staged files are deleted. An expired URL
    /// (403) is replaced and the chunk queued again at once; other failures wait
    /// for `resume_background_sends`.
    pub fn background_upload_finished(
        &self,
        share_id: Vec<u8>,
        chunk_index: u32,
        http_status: u16,
    ) -> Result<BackgroundSendInfo, SharelyError> {
        let share_id = id16(share_id, "share id")?;
        let send = if (200..300).contains(&http_status) {
            self.engine
                .lock()
                .map_err(operation_error)?
                .mark_background_chunk_uploaded(&share_id, chunk_index)
                .map_err(operation_error)?
        } else {
            self.background_send(&share_id)?
        }
        .ok_or_else(|| SharelyError::Operation("no background send with this share id".into()))?;
        match http_status {
            200..=299 if send.uploaded.len() as u32 == send.header.chunk_count => {
                Ok(self.hand_off(send, &[]))
            }
            403 => Ok(self.hand_off(send, &[chunk_index])),
            404 => {
                // The share expired or was withdrawn on the server.
                let error = "the server no longer has this share";
                self.drop_background_send(&send, error);
                Ok(background_send_failure(&send, "failed", Some(error.into())))
            }
            _ => Ok(background_send_info(&send, "uploading")),
        }
    }

    /// Hand every unfinished background send to the uploader again with fresh
    /// URLs: at launch (after `set_background_uploader`), when the network comes
    /// back, or after an upload failed. Chunks still queued from before may be
    /// queued twice; that is harmless.
    pub fn resume_background_sends(&self) -> Result<Vec<BackgroundSendInfo>, SharelyError> {
        let sends = self
            .engine
            .lock()
            .map_err(operation_error)?
            .background_sends()
            .map_err(operation_error)?;
        Ok(sends
            .into_iter()
            .map(|send| {
                let pending = pending_chunks(&send);
                self.hand_off(send, &pending)
            })
            .collect())
    }

    /// Hand one unfinished background send to the uploader again, as
    /// `resume_background_sends` does for all of them.
    pub fn retry_background_send(
        &self,
        share_id: Vec<u8>,
    ) -> Result<BackgroundSendInfo, SharelyError> {
        let send = self
            .background_send(&id16(share_id, "share id")?)?
            .ok_or_else(|| {
                SharelyError::Operation("no background send with this share id".into())
            })?;
        let pending = pending_chunks(&send);
        Ok(self.hand_off(send, &pending))
    }

    /// Background sends not yet complete, oldest first.
    pub fn background_sends(&self) -> Result<Vec<BackgroundSendInfo>, SharelyError> {
        Ok(self
            .engine
            .lock()
            .map_err(operation_error)?
            .background_sends()
            .map_err(operation_error)?
            .iter()
            .map(|send| background_send_info(send, "uploading"))
            .collect())
    }

    /// Stop a background send: withdraw the share from the server and delete the
    /// staged files. Uploads still queued fail with 404; ignore their reports.
    pub fn cancel_background_send(&self, share_id: Vec<u8>) -> Result<(), SharelyError> {
        let share_id = id16(share_id, "share id")?;
        let send = self.background_send(&share_id)?.ok_or_else(|| {
            SharelyError::Operation("no background send with this share id".into())
        })?;
        if send.created {
            match self
                .server()?
                .delete_mailbox_share(&self.device.keys, &share_id)
            {
                Ok(()) => {}
                Err(error) if error.status() == Some(404) => {}
                Err(error) => return Err(network_error(error)),
            }
        }
        self.engine
            .lock()
            .map_err(operation_error)?
            .finish_background_send(&share_id)
            .map_err(operation_error)?;
        Ok(())
    }

    /// Mailbox shares waiting for this device.
    pub fn mailbox_inbox(&self) -> Result<Vec<MailboxEntry>, SharelyError> {
        let server = self.server()?;
        let entries = server
            .mailbox_inbox(&self.device.keys)
            .map_err(network_error)?;
        self.meet_new_senders(&entries)?;
        let (folder_shares, senders) = {
            let engine = self.engine.lock().map_err(operation_error)?;
            let senders = entries
                .iter()
                .map(|entry| {
                    let device = engine.known_device(&entry.sender_device);
                    Ok((
                        device.map_err(operation_error)?,
                        sender_name(&engine, &entry.sender_device)?,
                    ))
                })
                .collect::<Result<Vec<_>, SharelyError>>()?;
            (folder_shares(&engine)?, senders)
        };
        let waiting: HashSet<[u8; 16]> = entries.iter().map(|entry| entry.share_id).collect();
        self.inbox_names
            .lock()
            .map_err(operation_error)?
            .retain(|share, _| waiting.contains(share));
        entries
            .into_iter()
            .zip(senders)
            .map(|(entry, (sender, sender_name))| {
                Ok(MailboxEntry {
                    folder_title: folder_shares.get(&entry.share_id).cloned(),
                    file_name: sender
                        .and_then(|sender| self.waiting_file_name(&entry.share_id, &sender)),
                    share_id: entry.share_id.to_vec(),
                    sender_device_id: entry.sender_device.to_vec(),
                    sender_name,
                    size_bytes: entry.size_bytes,
                    chunk_count: entry.chunk_count,
                })
            })
            .collect()
    }

    /// Take a share off this device's inbox without fetching it. Other recipients keep
    /// theirs; the server deletes its copy once nobody waits for it.
    pub fn dismiss_mailbox_share(&self, share_id: Vec<u8>) -> Result<(), SharelyError> {
        let share_id = id16(share_id, "share id")?;
        self.server()?
            .mark_mailbox_downloaded(&self.device.keys, &share_id)
            .map_err(network_error)?;
        Ok(())
    }

    /// Download a mailbox share into `output_directory` as `share-<share id hex>`,
    /// verify it, and tell the server it arrived. Only shares from this account's
    /// devices or a contact's are accepted. Calling it again after a failure
    /// fetches only the chunks still missing.
    #[uniffi::method(default(watch = None))]
    pub fn receive_from_mailbox(
        &self,
        share_id: Vec<u8>,
        output_directory: String,
        watch: Option<Arc<TransferWatch>>,
    ) -> Result<ShareSummary, SharelyError> {
        self.receive_mailbox_share(share_id, output_directory, watch, None)
    }

    /// Encrypt a file and upload it as a share link anyone with the link can open
    /// in a browser. Chunks are staged in `work_directory` (an app cache
    /// directory) and removed as they are uploaded. `expires_days` is capped by the
    /// plan; `max_downloads` of `None` means unlimited until expiry.
    pub fn create_share_link(
        &self,
        source_path: String,
        chunk_size: u32,
        expires_days: Option<u32>,
        max_downloads: Option<u32>,
        work_directory: String,
    ) -> Result<ShareLinkInfo, SharelyError> {
        self.recorded(
            Draft::send(
                Route::Link,
                &source_path,
                Some("Anyone with the link".into()),
            ),
            |draft, link: &ShareLinkInfo| draft.share_id(&link.link_id),
            || {
                let server = self.server()?;
                let keys = &self.device.keys;
                let reserved = std::cell::Cell::new(None);
                let work = Path::new(&work_directory)
                    .join(format!("sharely-link-{}", hex(&crypto::random_key()[..8])));
                let result = sharely_core::link::upload_link(
                    Path::new(&source_path),
                    chunk_size,
                    &work,
                    |chunk_count, size_bytes| {
                        let link = server.create_link(
                            keys,
                            &sharely_net::LinkRequest {
                                size_bytes,
                                chunk_size,
                                chunk_count,
                                cipher: sharely_core::link::LINK_CIPHER.id(),
                                expires_days,
                                max_downloads,
                            },
                        )?;
                        reserved.set(Some(link.link_id));
                        Ok(link.link_id)
                    },
                    |link_id, index, ciphertext| {
                        Ok(server.upload_link_chunk(keys, link_id, index, ciphertext)?)
                    },
                    |link_id| {
                        server.complete_link(keys, link_id)?;
                        Ok(())
                    },
                );
                let uploaded = match result {
                    Ok(uploaded) => uploaded,
                    Err(error) => {
                        // Free the plan's link slot. If this fails too, the link expires.
                        if let Some(link_id) = reserved.get() {
                            let _ = server.delete_link(keys, &link_id);
                        }
                        return Err(engine_error(error));
                    }
                };
                let info = server
                    .list_links(keys)
                    .map_err(network_error)?
                    .into_iter()
                    .find(|link| link.link_id == uploaded.link_id)
                    .ok_or_else(|| SharelyError::Operation("the new link is not listed".into()))?;
                let url = sharely_core::link::link_url(
                    server.base_url(),
                    &uploaded.link_id,
                    &uploaded.key,
                    &uploaded.file_name,
                );
                let kept = KeptLink {
                    id: hex(&uploaded.link_id),
                    name: uploaded.file_name.clone(),
                    url,
                };
                {
                    let engine = self.engine.lock().map_err(operation_error)?;
                    let mut links = kept_links(&engine, &self.device)?;
                    links.insert(0, kept.clone());
                    links.truncate(MOST_KEPT_LINKS);
                    keep_links(&engine, &self.device, &links)?;
                }
                Ok(share_link_info(info, Some(kept)))
            },
        )
    }

    /// This account's unexpired share links. Their URLs are not available: the
    /// key exists only in the link given out when it was created.
    pub fn list_share_links(&self) -> Result<Vec<ShareLinkInfo>, SharelyError> {
        let links = self
            .server()?
            .list_links(&self.device.keys)
            .map_err(network_error)?;
        let engine = self.engine.lock().map_err(operation_error)?;
        let mut kept = kept_links(&engine, &self.device)?;
        let known = kept.len();
        // Forget those that ran out or were deleted.
        kept.retain(|one| links.iter().any(|link| hex(&link.link_id) == one.id));
        if kept.len() < known {
            keep_links(&engine, &self.device, &kept)?;
        }
        Ok(links
            .into_iter()
            .filter(|link| link.completed)
            .map(|link| {
                let id = hex(&link.link_id);
                let mine = kept.iter().find(|one| one.id == id).cloned();
                share_link_info(link, mine)
            })
            .collect())
    }

    /// Revoke a share link. Its ciphertext is deleted from the server.
    pub fn delete_share_link(&self, link_id: Vec<u8>) -> Result<(), SharelyError> {
        let link_id = id16(link_id, "link id")?;
        self.server()?
            .delete_link(&self.device.keys, &link_id)
            .map_err(network_error)
    }

    /// Download and decrypt a share link into `output_directory`, under the name
    /// in the link made safe for the file system and never overwriting a file.
    /// Works for links from any Sharely server, which must be `https`. Opening a
    /// link counts against its download limit.
    pub fn open_share_link(
        &self,
        url: String,
        output_directory: String,
    ) -> Result<OpenedLink, SharelyError> {
        self.recorded(
            Draft::receive(Route::Link),
            |draft, opened: &OpenedLink| draft.saved(&opened.path, &opened.file_name),
            || {
                let link = sharely_core::link::parse_link_url(&url).map_err(operation_error)?;
                let origin = url
                    .split_once('#')
                    .map_or(url.as_str(), |(before, _)| before)
                    .rsplit_once("/l/")
                    .map(|(origin, _)| origin)
                    .ok_or_else(|| SharelyError::Operation("not a share link".into()))?;
                let server = sharely_net::ServerClient::new(origin).map_err(network_error)?;
                let layout = server.public_link(&link.link_id).map_err(network_error)?;
                let directory = PathBuf::from(output_directory);
                std::fs::create_dir_all(&directory).map_err(operation_error)?;
                let name = sharely_core::link::safe_file_name(&link.file_name);
                let partial = directory.join(format!(".{}.part", hex(&link.link_id)));
                let result = sharely_core::link::download_link(
                    &link,
                    layout.cipher,
                    layout.chunk_size,
                    layout.chunk_count,
                    &partial,
                    |index| Ok(server.public_link_chunk(&link.link_id, index)?),
                );
                let size_bytes = match result {
                    Ok(size) => size,
                    Err(error) => {
                        let _ = std::fs::remove_file(&partial);
                        return Err(engine_error(error));
                    }
                };
                let path = sharely_core::link::unused_path(&directory, &name);
                std::fs::rename(&partial, &path).map_err(operation_error)?;
                Ok(OpenedLink {
                    path: path.to_string_lossy().into_owned(),
                    file_name: link.file_name.clone(),
                    size_bytes,
                })
            },
        )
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
            .file_share(Path::new(&source_path), chunk_size, share_id, &self.device)
            .map_err(operation_error)?;
        Ok(ShareSummary {
            share_id: prepared.header.id.to_vec(),
            chunk_count: prepared.header.chunk_count,
            peer_fingerprint: String::new(),
            peer_device_id: Vec::new(),
            peer_contact_name: None,
            path: String::new(),
            file_name: String::new(),
            media_type: String::new(),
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

    /// Find receivers on the local network. Each search sends a fresh challenge;
    /// receivers sign it, and those that are this account's devices or contacts'
    /// devices come back named. Others show only their address.
    pub fn discover_peers(&self, timeout_ms: u32) -> Result<Vec<PeerInfo>, SharelyError> {
        let timeout = Duration::from_millis(u64::from(timeout_ms.min(10_000)));
        let mut challenge = [0u8; 16];
        challenge.copy_from_slice(&crypto::random_key()[..16]);
        let peers =
            discover_lan_peers_with_challenge(timeout, challenge).map_err(operation_error)?;
        let known = self.known_nearby_devices()?;
        Ok(peers
            .into_iter()
            .map(|peer| {
                let found = recognise(&challenge, &peer, &known);
                PeerInfo {
                    device_id: peer.device_id.to_vec(),
                    address: peer.address.to_string(),
                    name: found.map(|device| device.name.clone()),
                    is_own_device: found.is_some_and(|device| device.contact_id.is_none()),
                    contact_id: found.and_then(|device| device.contact_id.map(|id| id.to_vec())),
                    said_name: match found {
                        Some(_) => None,
                        None => peer.name.as_deref().and_then(people::claimed_name),
                    },
                }
            })
            .collect())
    }

    /// Send to whichever device answers at `peer_address`. `watch` reports progress and
    /// can cancel, as for the receives.
    #[uniffi::method(default(watch = None))]
    pub fn send_file(
        &self,
        source_path: String,
        chunk_size: u32,
        share_id: Vec<u8>,
        peer_address: String,
        watch: Option<Arc<TransferWatch>>,
    ) -> Result<ShareSummary, SharelyError> {
        let share_id: [u8; 16] = share_id
            .try_into()
            .map_err(|_| SharelyError::Operation("share id must be exactly 16 bytes".into()))?;
        self.send_with_trust(
            source_path,
            chunk_size,
            share_id,
            peer_address,
            watch,
            |_| Ok(TrustPolicy::FirstUse),
        )
    }

    /// Send only if the device at `peer_address` is one of the contact's devices.
    #[uniffi::method(default(watch = None))]
    pub fn send_file_to_contact(
        &self,
        source_path: String,
        chunk_size: u32,
        share_id: Vec<u8>,
        peer_address: String,
        contact_id: Vec<u8>,
        watch: Option<Arc<TransferWatch>>,
    ) -> Result<ShareSummary, SharelyError> {
        let contact_id = id16(contact_id, "contact id")?;
        let share_id: [u8; 16] = id16(share_id, "share id")?;
        self.send_with_trust(
            source_path,
            chunk_size,
            share_id,
            peer_address,
            watch,
            |engine| engine.trust_for_contact(&contact_id),
        )
    }

    /// Send only if the device at `peer_address` is another active device of
    /// this account.
    #[uniffi::method(default(watch = None))]
    pub fn send_file_to_own_device(
        &self,
        source_path: String,
        chunk_size: u32,
        share_id: Vec<u8>,
        peer_address: String,
        watch: Option<Arc<TransferWatch>>,
    ) -> Result<ShareSummary, SharelyError> {
        let share_id: [u8; 16] = id16(share_id, "share id")?;
        let device = &self.device;
        self.send_with_trust(
            source_path,
            chunk_size,
            share_id,
            peer_address,
            watch,
            |engine| engine.trust_for_own_devices(device),
        )
    }

    /// Receive one share, accepting it only from another device of this account
    /// or a device of a saved contact.
    #[uniffi::method(default(watch = None))]
    pub fn receive_file_from_known_devices(
        &self,
        output_directory: String,
        device_id: Vec<u8>,
        watch: Option<Arc<TransferWatch>>,
    ) -> Result<ShareSummary, SharelyError> {
        let device = &self.device;
        self.receive_with_trust(output_directory, device_id, watch, false, |engine| {
            engine.trust_for_known_devices(device)
        })
    }

    /// Receive one share from any device, trusting it on first use. `watch`
    /// reports progress and can cancel, as for the other receives.
    #[uniffi::method(default(watch = None))]
    pub fn receive_file(
        &self,
        output_directory: String,
        device_id: Vec<u8>,
        watch: Option<Arc<TransferWatch>>,
    ) -> Result<ShareSummary, SharelyError> {
        self.receive_with_trust(output_directory, device_id, watch, true, |_| {
            Ok(TrustPolicy::FirstUse)
        })
    }

    /// Receive one share: at once from a device `receive_file_from_known_devices` would
    /// take it from, and from any other only if `asker` says so. Returns nothing if it does
    /// not. `asker` is asked on the calling thread and may take its time, and the client can
    /// be used meanwhile; it has to answer once `watch` is cancelled.
    #[uniffi::method(default(watch = None))]
    pub fn receive_file_asking(
        &self,
        output_directory: String,
        device_id: Vec<u8>,
        asker: Arc<dyn StrangerAsker>,
        watch: Option<Arc<TransferWatch>>,
    ) -> Result<Option<ShareSummary>, SharelyError> {
        let watch = watch_of(&watch);
        let device_id = id16(device_id, "device id")?;
        let me = self.introduced()?;
        let accepted = std::cell::Cell::new(false);
        let refused = std::cell::Cell::new(false);
        let received = self.recorded_if(
            || accepted.get(),
            Draft::receive(Route::Nearby),
            nearby_draft,
            || {
                let (summary, peer) = receive_file(
                    &Mutex::new(self.transfer_engine()?),
                    &me,
                    PathBuf::from(output_directory),
                    device_id,
                    true,
                    |_| Ok(TrustPolicy::FirstUse),
                    &watch.watch,
                    |offer| {
                        let known = self
                            .engine
                            .lock()
                            .map_err(|_| anyhow::anyhow!("engine lock poisoned"))?
                            .known_device(&offer.sender.device_id)?
                            .is_some();
                        let yes = known || asker.take(OfferedFile::of(offer));
                        watch.watch.check()?;
                        accepted.set(yes);
                        refused.set(!yes);
                        Ok(yes)
                    },
                )
                .map_err(transfer_error)?;
                self.remember(peer)?;
                Ok(summary)
            },
        );
        if refused.get() {
            return Ok(None);
        }
        received.map(Some)
    }

    /// Receive one share, accepting it only from a device of a saved contact.
    #[uniffi::method(default(watch = None))]
    pub fn receive_file_from_contacts(
        &self,
        output_directory: String,
        device_id: Vec<u8>,
        watch: Option<Arc<TransferWatch>>,
    ) -> Result<ShareSummary, SharelyError> {
        self.receive_with_trust(output_directory, device_id, watch, false, |engine| {
            engine.trust_for_all_contacts()
        })
    }

    /// Add a device as a contact from the 64-byte public key its `device_info`
    /// shows. Set `verified` once the user compared fingerprints on both screens.
    pub fn add_contact(
        &self,
        name: String,
        public_key: Vec<u8>,
        verified: bool,
    ) -> Result<ContactInfo, SharelyError> {
        let public_key: [u8; 64] = public_key
            .try_into()
            .map_err(|_| SharelyError::Operation("public key must be exactly 64 bytes".into()))?;
        let mut signing = [0u8; 32];
        let mut encryption = [0u8; 32];
        signing.copy_from_slice(&public_key[..32]);
        encryption.copy_from_slice(&public_key[32..]);
        let keys = crypto::keys::DevicePublicKeys {
            signing,
            encryption,
        };
        let record = proto::DeviceRecord {
            device_id: keys.device_id(),
            signing_public: signing,
            encryption_public: encryption,
            name: name.clone(),
        };
        let engine = self.engine.lock().map_err(operation_error)?;
        engine
            .add_device_contact(&name, record, verification(verified))
            .map_err(operation_error)
            .and_then(|contact| contact_info(&contact))
    }

    /// Save a device met in a transfer during this session as a contact.
    pub fn save_peer_as_contact(
        &self,
        device_id: Vec<u8>,
        name: String,
        verified: bool,
    ) -> Result<ContactInfo, SharelyError> {
        let device_id = id16(device_id, "device id")?;
        let record = self
            .recent_peers
            .lock()
            .map_err(operation_error)?
            .get(&device_id)
            .cloned()
            .ok_or_else(|| {
                SharelyError::Operation("no transfer with that device in this session".into())
            })?;
        let engine = self.engine.lock().map_err(operation_error)?;
        engine
            .add_device_contact(&name, record, verification(verified))
            .map_err(operation_error)
            .and_then(|contact| contact_info(&contact))
    }

    pub fn list_contacts(&self) -> Result<Vec<ContactInfo>, SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        engine
            .contacts()
            .map_err(operation_error)?
            .iter()
            .filter(|contact| !people::only_from_a_group(&engine, contact))
            .map(contact_info)
            .collect()
    }

    /// Record that the user compared this contact's fingerprint on both screens.
    pub fn verify_contact(&self, contact_id: Vec<u8>) -> Result<ContactInfo, SharelyError> {
        let contact_id = id16(contact_id, "contact id")?;
        let engine = self.engine.lock().map_err(operation_error)?;
        engine
            .mark_contact_verified(&contact_id, Verification::Fingerprint)
            .map_err(operation_error)
            .and_then(|contact| contact_info(&contact))
    }

    pub fn rename_contact(
        &self,
        contact_id: Vec<u8>,
        name: String,
    ) -> Result<ContactInfo, SharelyError> {
        let contact_id = id16(contact_id, "contact id")?;
        let engine = self.engine.lock().map_err(operation_error)?;
        engine
            .rename_contact(&contact_id, &name)
            .map_err(operation_error)
            .and_then(|contact| contact_info(&contact))
    }

    pub fn remove_contact(&self, contact_id: Vec<u8>) -> Result<bool, SharelyError> {
        let contact_id = id16(contact_id, "contact id")?;
        let engine = self.engine.lock().map_err(operation_error)?;
        engine.remove_contact(&contact_id).map_err(operation_error)
    }

    /// Add a contact from a code scanned off their screen: an account id (hex,
    /// as the People and Account screens show it) or a device key. Recorded as
    /// verified by QR. For someone who is already a contact, use
    /// `verify_contact_by_qr` instead.
    pub fn add_contact_from_qr(
        &self,
        name: String,
        code: String,
    ) -> Result<ContactInfo, SharelyError> {
        match parse_contact_code(&code)? {
            ContactCode::Account(user_id) => {
                self.add_account_contact_with(name, user_id, Verification::Qr)
            }
            ContactCode::Device(mut record) => {
                record.name = name.clone();
                let engine = self.engine.lock().map_err(operation_error)?;
                engine
                    .add_device_contact(&name, record, Verification::Qr)
                    .map_err(operation_error)
                    .and_then(|contact| contact_info(&contact))
            }
        }
    }

    /// Mark a contact verified by QR after scanning a code off their screen. The
    /// code must be this contact's account id, or the key of one of its current
    /// devices; anything else is refused, so a wrong scan verifies nothing.
    pub fn verify_contact_by_qr(
        &self,
        contact_id: Vec<u8>,
        code: String,
    ) -> Result<ContactInfo, SharelyError> {
        let contact_id = id16(contact_id, "contact id")?;
        let engine = self.engine.lock().map_err(operation_error)?;
        let contact = engine.contact(&contact_id).map_err(operation_error)?;
        let matches = match parse_contact_code(&code)? {
            ContactCode::Account(user_id) => contact.user_id == Some(user_id),
            ContactCode::Device(record) => contact.devices.iter().any(|device| {
                !device.revoked
                    && device.record.device_id == record.device_id
                    && device.record.signing_public == record.signing_public
                    && device.record.encryption_public == record.encryption_public
            }),
        };
        if !matches {
            return Err(SharelyError::Operation(format!(
                "that code does not belong to {}",
                contact.name
            )));
        }
        engine
            .mark_contact_verified(&contact_id, Verification::Qr)
            .map_err(operation_error)
            .and_then(|contact| contact_info(&contact))
    }

    /// Add another person's account as a contact, from the account id their
    /// Account screen shows. The server sends the account's device chain, which
    /// must hash to that id, so it cannot hand over someone else's devices. Set
    /// `verified` when the id came from that person directly (in person, or over
    /// a channel you trust), not from someone else.
    pub fn add_account_contact(
        &self,
        name: String,
        user_id: Vec<u8>,
        verified: bool,
    ) -> Result<ContactInfo, SharelyError> {
        let user_id: [u8; 32] = user_id
            .try_into()
            .map_err(|_| SharelyError::Operation("account id must be 32 bytes".into()))?;
        self.add_account_contact_with(name, user_id, verification(verified))
    }

    /// Fetch an account contact's device chain again, picking up devices they
    /// added or removed. The new chain must extend the known one.
    pub fn refresh_contact(&self, contact_id: Vec<u8>) -> Result<ContactInfo, SharelyError> {
        let contact_id = id16(contact_id, "contact id")?;
        let user_id = {
            let engine = self.engine.lock().map_err(operation_error)?;
            engine
                .contact(&contact_id)
                .map_err(operation_error)?
                .user_id
                .ok_or_else(|| {
                    SharelyError::Operation(
                        "this contact is a single device, not an account".into(),
                    )
                })?
        };
        let server = self.server()?;
        let (chain, _) = server.fetch_chain(&user_id).map_err(network_error)?;
        let engine = self.engine.lock().map_err(operation_error)?;
        engine
            .update_account_contact(&contact_id, &chain)
            .map_err(operation_error)
            .and_then(|contact| contact_info(&contact))
    }

    /// Record the device chain of the account this device belongs to (entries as
    /// `GET /v1/accounts/{user_id}/chain` returns them, hex-decoded). Later chains must
    /// extend the stored one, so revoked devices stay revoked.
    pub fn set_own_chain(&self, chain: Vec<Vec<u8>>) -> Result<AccountInfo, SharelyError> {
        let chain = chain
            .iter()
            .map(|entry| proto::decode(entry))
            .collect::<Result<Vec<proto::ChainEntry>, _>>()
            .map_err(|_| SharelyError::Operation("invalid chain entry".into()))?;
        let engine = self.engine.lock().map_err(operation_error)?;
        let set = engine
            .set_own_chain(&self.device.keys, &chain)
            .map_err(operation_error)?;
        Ok(account_info(&set, &self.device))
    }

    /// The account this device belongs to, if it has joined one.
    pub fn own_account(&self) -> Result<Option<AccountInfo>, SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        Ok(engine
            .own_devices()
            .map_err(operation_error)?
            .map(|set| account_info(&set, &self.device)))
    }

    /// The clipboard sync setting; off until the user turns it on.
    pub fn clipboard_sync_enabled(&self) -> Result<bool, SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        engine.clipboard_sync_enabled().map_err(operation_error)
    }

    pub fn set_clipboard_sync(&self, enabled: bool) -> Result<(), SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        engine.set_clipboard_sync(enabled).map_err(operation_error)
    }

    /// Newest clipboard sequence applied: the `after` for `GET /v1/clipboard`.
    pub fn clipboard_last_seq(&self) -> Result<u64, SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        engine.clipboard_last_seq().map_err(operation_error)
    }

    /// Encrypt a copied item (up to 1 MB) for the account's other devices. Post the
    /// result as the body of `POST /v1/clipboard`.
    pub fn seal_clipboard(&self, mime: String, data: Vec<u8>) -> Result<Vec<u8>, SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        engine
            .seal_clip(&self.device.keys, &mime, &data)
            .map_err(operation_error)
    }

    /// Apply an item from `GET /v1/clipboard` (its body, and its
    /// `sharely-clipboard-seq` header). `None` when sync is off or the item is not
    /// newer than the last one applied.
    pub fn accept_clipboard(
        &self,
        seq: u64,
        item: Vec<u8>,
    ) -> Result<Option<ClipboardClip>, SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        let clip = engine
            .accept_clip(&self.device.keys, seq, &item)
            .map_err(chain_error)?;
        Ok(clip.map(|clip| ClipboardClip {
            mime: clip.mime,
            data: clip.data.to_vec(),
            sender_device_id: clip.sender.to_vec(),
            created_at: clip.created_at,
            seq: clip.seq,
        }))
    }

    /// Encrypt a copied item and send it to the account's other devices through
    /// the server. Returns its server sequence. Fails when clipboard sync is off.
    pub fn send_clipboard(&self, mime: String, data: Vec<u8>) -> Result<u64, SharelyError> {
        let server = self.server()?;
        sharely_core::remote::send_clip(
            || self.engine_guard(),
            &self.device.keys,
            &RemoteSync {
                client: self,
                server: &server,
            },
            &mime,
            &data,
        )
        .map_err(engine_error)
    }

    /// Wait up to `wait_seconds` (at most 20) for a clipboard item from another of
    /// the account's devices, and apply it. `None` when sync is off or nothing new
    /// arrived; call again in a loop while the app is in the foreground.
    pub fn receive_clipboard(
        &self,
        wait_seconds: u64,
    ) -> Result<Option<ClipboardClip>, SharelyError> {
        let server = self.server()?;
        let clip = sharely_core::remote::receive_clip(
            || self.engine_guard(),
            &self.device.keys,
            &RemoteSync {
                client: self,
                server: &server,
            },
            wait_seconds,
        )
        .map_err(engine_error)?;
        Ok(clip.map(|clip| ClipboardClip {
            mime: clip.mime,
            data: clip.data.to_vec(),
            sender_device_id: clip.sender.to_vec(),
            created_at: clip.created_at,
            seq: clip.seq,
        }))
    }

    /// Remove the account's clipboard item from the server, for example when the
    /// user turns clipboard sync off.
    pub fn clear_server_clipboard(&self) -> Result<(), SharelyError> {
        self.server()?
            .clear_clipboard(&self.device.keys)
            .map_err(network_error)
    }

    /// Post this device's document edits, then wait up to `wait_seconds` (at most
    /// 20; none if anything was posted) for edits from other devices and apply
    /// them. Call after local edits, on a `sync_doc` push, and in a loop while a
    /// document is open.
    pub fn sync_documents(&self, wait_seconds: u64) -> Result<DocumentSyncReport, SharelyError> {
        let server = self.server()?;
        let report = sharely_core::remote::sync_documents(
            || self.engine_guard(),
            &self.device.keys,
            &RemoteSync {
                client: self,
                server: &server,
            },
            wait_seconds,
        )
        .map_err(engine_error)?;
        Ok(DocumentSyncReport {
            posted: report.posted,
            applied: report.applied,
            skipped: report
                .skipped
                .into_iter()
                .map(|(doc_id, reason)| SkippedOp {
                    doc_id: doc_id.to_vec(),
                    reason,
                })
                .collect(),
            changed_doc_ids: report.changed.iter().map(|id| id.to_vec()).collect(),
        })
    }

    /// Create a synced note; returns its document id.
    pub fn create_note(&self, title: String) -> Result<Vec<u8>, SharelyError> {
        self.create_document(sharely_core::documents::DocKind::Note, &title)
    }

    /// Create a synced folder; returns its document id.
    pub fn create_folder(&self, title: String) -> Result<Vec<u8>, SharelyError> {
        self.create_document(sharely_core::documents::DocKind::Folder, &title)
    }

    pub fn list_documents(&self) -> Result<Vec<DocumentSummary>, SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        Ok(engine
            .documents()
            .map_err(operation_error)?
            .into_iter()
            .map(|info| DocumentSummary {
                doc_id: info.doc_id.to_vec(),
                kind: match info.kind {
                    Some(sharely_core::documents::DocKind::Note) => DocumentKind::Note,
                    Some(sharely_core::documents::DocKind::Folder) => DocumentKind::Folder,
                    None => DocumentKind::Pending,
                },
                title: info.title,
                last_op_seq: info.last_op_seq,
            })
            .collect())
    }

    pub fn rename_document(&self, doc_id: Vec<u8>, title: String) -> Result<(), SharelyError> {
        self.edit_document(doc_id, |doc| doc.set_title(&title))
    }

    /// Delete a document on every device of the account.
    pub fn delete_document(&self, doc_id: Vec<u8>) -> Result<(), SharelyError> {
        let doc_id = id16(doc_id, "document id")?;
        let released = {
            let engine = self.engine.lock().map_err(operation_error)?;
            // A deleted folder's kept bodies go too.
            let released: Vec<[u8; 16]> = engine
                .document(&doc_id)
                .and_then(|doc| match doc.kind() {
                    Some(sharely_core::documents::DocKind::Folder) => doc.files(),
                    _ => Ok(Default::default()),
                })
                .map_err(operation_error)?
                .into_values()
                .filter_map(|entry| entry.kept.map(|kept| kept.file_id))
                .collect();
            engine
                .delete_document(&self.device.keys, &doc_id)
                .map_err(operation_error)?;
            released
        };
        self.release_kept_files(released);
        Ok(())
    }

    /// Queue a snapshot that compacts the document's history on the server. Run it
    /// about monthly per document.
    pub fn compact_document(&self, doc_id: Vec<u8>) -> Result<(), SharelyError> {
        let doc_id = id16(doc_id, "document id")?;
        let engine = self.engine.lock().map_err(operation_error)?;
        engine
            .compact_document(&self.device.keys, &doc_id)
            .map_err(operation_error)
    }

    pub fn note_text(&self, doc_id: Vec<u8>) -> Result<String, SharelyError> {
        let doc_id = id16(doc_id, "document id")?;
        let engine = self.engine.lock().map_err(operation_error)?;
        let doc = engine.document(&doc_id).map_err(operation_error)?;
        doc.text().map_err(operation_error)
    }

    /// Save what the user made of a note in an editor. `base` is the text the editor
    /// last got from here. Edits from other devices that arrived since are merged in,
    /// not overwritten. Returns the text as it is now: show it, and use it as the
    /// next `base`.
    pub fn save_note_text(
        &self,
        doc_id: Vec<u8>,
        base: String,
        text: String,
    ) -> Result<String, SharelyError> {
        self.edit_document(doc_id, |doc| {
            doc.save_text(&base, &text)?;
            doc.text()
        })
    }

    /// Replace a note's text with a new one, whatever it is now. The difference is
    /// recorded as edits, so concurrent edits elsewhere in the text that have not
    /// arrived yet survive; ones that have are replaced. For an editor, use
    /// `save_note_text`.
    pub fn set_note_text(&self, doc_id: Vec<u8>, text: String) -> Result<(), SharelyError> {
        self.edit_document(doc_id, |doc| doc.set_text(&text))
    }

    /// Delete `delete` characters at `position` and insert `insert` there. Positions
    /// count Unicode scalar values.
    pub fn splice_note(
        &self,
        doc_id: Vec<u8>,
        position: u64,
        delete: u64,
        insert: String,
    ) -> Result<(), SharelyError> {
        let position = usize::try_from(position).map_err(operation_error)?;
        let delete = usize::try_from(delete).map_err(operation_error)?;
        self.edit_document(doc_id, |doc| doc.splice_text(position, delete, &insert))
    }

    pub fn folder_files(&self, doc_id: Vec<u8>) -> Result<Vec<FolderFile>, SharelyError> {
        let doc_id = id16(doc_id, "document id")?;
        let engine = self.engine.lock().map_err(operation_error)?;
        let doc = engine.document(&doc_id).map_err(operation_error)?;
        Ok(doc
            .files()
            .map_err(operation_error)?
            .into_iter()
            .map(|(path, entry)| FolderFile {
                path,
                size: entry.size,
                content_hash: entry.content_hash.to_vec(),
                share_id: entry.share_id.map(|id| id.to_vec()),
                modified: entry.modified,
                kept_on_server: entry.kept.is_some(),
            })
            .collect())
    }

    /// Add or replace files in a synced folder, as one edit.
    pub fn put_folder_files(
        &self,
        doc_id: Vec<u8>,
        files: Vec<FolderFile>,
    ) -> Result<(), SharelyError> {
        let entries = files
            .into_iter()
            .map(|file| {
                let content_hash: [u8; 32] = file.content_hash.try_into().map_err(|_| {
                    SharelyError::Operation("content hash must be exactly 32 bytes".into())
                })?;
                let share_id = file.share_id.map(|id| id16(id, "share id")).transpose()?;
                Ok((
                    file.path,
                    sharely_core::documents::FileEntry {
                        size: file.size,
                        content_hash,
                        share_id,
                        kept: None,
                        modified: file.modified,
                    },
                ))
            })
            .collect::<Result<Vec<_>, SharelyError>>()?;
        self.put_entries(doc_id, entries, true, |_| Ok(()))
    }

    /// Remove files from a synced folder, as one edit. Returns how many existed.
    pub fn remove_folder_files(
        &self,
        doc_id: Vec<u8>,
        paths: Vec<String>,
    ) -> Result<u32, SharelyError> {
        let mut released = Vec::new();
        let removed = self.edit_document(doc_id, |doc| {
            let mut removed = 0;
            for path in &paths {
                if let Some(kept) = doc.file(path)?.and_then(|entry| entry.kept) {
                    released.push(kept.file_id);
                }
                removed += u32::from(doc.remove_file(path)?);
            }
            Ok(removed)
        })?;
        self.release_kept_files(released);
        Ok(removed)
    }

    /// Add a file to a synced folder at `path` (relative, `/`-separated), or
    /// replace the file there. A copy of the body is kept in `body_directory`
    /// (an app folder, the same for every call), and the body is encrypted and
    /// kept on the server, where every device of the account, including ones
    /// added later, can fetch it. If the account's storage is full, it is sent
    /// through the mailbox to the account's current devices instead; with no other
    /// device yet the entry then has no share: call `resend_folder_file` later.
    pub fn add_folder_file(
        &self,
        doc_id: Vec<u8>,
        source_path: String,
        path: String,
        body_directory: String,
        chunk_size: u32,
    ) -> Result<FolderFile, SharelyError> {
        self.add_folder_file_if(
            doc_id,
            source_path,
            path,
            body_directory,
            chunk_size,
            |_| Ok(()),
        )
    }

    /// The local path of a folder file's body, downloading it into
    /// `body_directory` first if this device does not have it: from the server's
    /// kept copy, or from the mailbox. The download is checked against the
    /// content hash in the folder.
    pub fn fetch_folder_file(
        &self,
        doc_id: Vec<u8>,
        path: String,
        body_directory: String,
    ) -> Result<String, SharelyError> {
        let entry = self.folder_entry(doc_id.clone(), &path)?;
        let content_hash = entry.content_hash;
        let body = body_path(&body_directory, &content_hash)?;
        if body.exists() && hash_file(&body)?.0 == content_hash {
            return Ok(body.to_string_lossy().into_owned());
        }
        if let Some(kept) = &entry.kept {
            let fetched = self.fetch_kept_body(kept, entry.size, &content_hash, &body);
            match fetched {
                Ok(()) => return Ok(body.to_string_lossy().into_owned()),
                // Fall back to the mailbox copy, if there is one.
                Err(error) if entry.share_id.is_none() => {
                    return Err(match error {
                        SharelyError::Operation(message) => SharelyError::Operation(format!(
                            "{message} (resend it from a device that has it)"
                        )),
                        other => other,
                    });
                }
                Err(_) => {}
            }
        }
        let file = folder_file_info(&path, &entry);
        let share_id = file.share_id.ok_or_else(|| {
            SharelyError::Operation(
                "this file was added before this device joined; resend it from a device that has it"
                    .into(),
            )
        })?;
        let incoming = PathBuf::from(&body_directory).join("incoming");
        let summary = self
            .receive_from_mailbox(share_id, incoming.to_string_lossy().into_owned(), None)
            .map_err(|error| match error {
                SharelyError::Network(message) => SharelyError::Network(format!(
                    "{message} (if this device already downloaded it, or it expired, resend it from a device that has it)"
                )),
                other => other,
            })?;
        let received = PathBuf::from(&summary.path);
        if hash_file(&received)?.0 != content_hash {
            let _ = std::fs::remove_file(&received);
            return Err(SharelyError::Operation(
                "the downloaded file does not match the folder entry".into(),
            ));
        }
        std::fs::rename(&received, &body).map_err(operation_error)?;
        Ok(body.to_string_lossy().into_owned())
    }

    /// Upload a folder file's body again: kept on the server as a new copy (the
    /// old one is deleted), or through the mailbox to this account's other devices
    /// if the account's storage is full. For a file added before bodies were kept,
    /// when the server lost its copy, or after the mailbox copy expired. This
    /// device must hold the body (see `fetch_folder_file`).
    pub fn resend_folder_file(
        &self,
        doc_id: Vec<u8>,
        path: String,
        body_directory: String,
        chunk_size: u32,
    ) -> Result<FolderFile, SharelyError> {
        let mut entry = self.folder_entry(doc_id.clone(), &path)?;
        let body = body_path(&body_directory, &entry.content_hash)?;
        if !body.exists() || hash_file(&body)?.0 != entry.content_hash {
            return Err(SharelyError::Operation(
                "this device does not have the file; open it first".into(),
            ));
        }
        let previous = entry.kept.take();
        match self.keep_folder_body(&body, entry.size, chunk_size)? {
            Some(kept) => {
                entry.kept = Some(kept);
                entry.share_id = None;
            }
            None => {
                let share_id = self.send_folder_body(&body, chunk_size)?.ok_or_else(|| {
                    SharelyError::Operation(
                        "the account's storage is full and it has no other devices".into(),
                    )
                })?;
                entry.share_id = Some(id16(share_id, "share id")?);
            }
        }
        let file = folder_file_info(&path, &entry);
        self.put_entries(doc_id, vec![(path, entry)], false, |_| Ok(()))?;
        self.release_kept_files(previous.map(|kept| kept.file_id).into_iter().collect());
        Ok(file)
    }

    /// Delete kept files on the server that no folder on this device lists any
    /// more, for example after a device was offline while files were removed.
    /// Sync documents first. Files kept less than `min_age_seconds` ago are left
    /// alone, since another device's folder edit naming them may not have arrived
    /// yet: apps pass 600 or more. Returns how many were deleted.
    pub fn prune_kept_files(&self, min_age_seconds: u32) -> Result<u32, SharelyError> {
        let server = self.server()?;
        self.own_user_id()?;
        let listed = server
            .list_kept_files(&self.device.keys)
            .map_err(network_error)?;
        let referenced = self
            .engine
            .lock()
            .map_err(operation_error)?
            .referenced_kept_files()
            .map_err(operation_error)?;
        let cutoff = unix_now() as i64 - i64::from(min_age_seconds);
        let mut deleted = 0;
        for file in listed.files {
            if referenced.contains(&file.file_id) || file.created_at > cutoff {
                continue;
            }
            if server
                .delete_kept_file(&self.device.keys, &file.file_id)
                .map_err(network_error)?
            {
                deleted += 1;
            }
        }
        Ok(deleted)
    }

    /// How much the account keeps on the server for its folders, and its quota.
    pub fn kept_storage(&self) -> Result<KeptStorage, SharelyError> {
        let server = self.server()?;
        self.own_user_id()?;
        let listed = server
            .list_kept_files(&self.device.keys)
            .map_err(network_error)?;
        Ok(KeptStorage {
            files: u32::try_from(listed.files.len()).unwrap_or(u32::MAX),
            used_bytes: listed.used_bytes,
            quota_bytes: listed.quota_bytes,
        })
    }

    /// Document ops waiting to be posted, oldest first. Post each, then call
    /// `mark_sync_op_posted` with its id.
    pub fn pending_sync_ops(&self) -> Result<Vec<SyncOpUpload>, SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        Ok(engine
            .pending_sync_ops()
            .map_err(operation_error)?
            .into_iter()
            .map(|op| SyncOpUpload {
                id: op.id,
                doc_id: op.doc_id.to_vec(),
                item: op.item,
                snapshot_through: op.snapshot_through,
            })
            .collect())
    }

    pub fn mark_sync_op_posted(&self, id: i64) -> Result<bool, SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        engine.mark_sync_op_posted(id).map_err(operation_error)
    }

    /// Apply an op from `GET /v1/sync/docs/{doc_id}/ops` (its `seq` and hex-decoded
    /// `op`). Fails with `StaleAccountChain` when the sender is not in the cached chain.
    pub fn accept_sync_op(
        &self,
        doc_id: Vec<u8>,
        seq: u64,
        item: Vec<u8>,
    ) -> Result<SyncOpResult, SharelyError> {
        let doc_id = id16(doc_id, "document id")?;
        let engine = self.engine.lock().map_err(operation_error)?;
        let outcome = engine
            .accept_sync_op(&self.device.keys, &doc_id, seq, &item)
            .map_err(chain_error)?;
        Ok(match outcome {
            sharely_core::documents::OpOutcome::Applied => SyncOpResult::Applied,
            sharely_core::documents::OpOutcome::AlreadyApplied => SyncOpResult::AlreadyApplied,
            sharely_core::documents::OpOutcome::Skipped(reason) => SyncOpResult::Skipped { reason },
        })
    }

    pub fn document_last_seq(&self, doc_id: Vec<u8>) -> Result<u64, SharelyError> {
        let doc_id = id16(doc_id, "document id")?;
        let engine = self.engine.lock().map_err(operation_error)?;
        engine.document_last_seq(&doc_id).map_err(operation_error)
    }

    /// The `after` for `GET /v1/sync/changes`.
    pub fn sync_cursor(&self) -> Result<u64, SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        engine.sync_cursor().map_err(operation_error)
    }

    /// Store the `cursor` from `GET /v1/sync/changes` once its documents are fetched.
    pub fn set_sync_cursor(&self, cursor: u64) -> Result<(), SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        engine.set_sync_cursor(cursor).map_err(operation_error)
    }

    /// Chunk count and ciphertext size of a file for a share link.
    pub fn link_layout(
        &self,
        source_path: String,
        chunk_size: u32,
    ) -> Result<LinkLayout, SharelyError> {
        let len = std::fs::metadata(&source_path)
            .map_err(operation_error)?
            .len();
        let (chunk_count, size_bytes) =
            sharely_core::link::link_layout(len, chunk_size).map_err(operation_error)?;
        Ok(LinkLayout {
            chunk_count,
            size_bytes,
            cipher: sharely_core::link::LINK_CIPHER.id(),
        })
    }

    /// Encrypt a file for the link id the server reserved, writing one chunk file per
    /// chunk into `output_directory`, and build the link for `base_url` (the server's
    /// origin). The key exists only inside the returned link.
    pub fn prepare_link(
        &self,
        source_path: String,
        chunk_size: u32,
        link_id: Vec<u8>,
        output_directory: String,
        base_url: String,
    ) -> Result<LinkPackage, SharelyError> {
        let link_id = id16(link_id, "link id")?;
        let source = Path::new(&source_path);
        let upload = sharely_core::link::prepare_link_upload(
            source,
            chunk_size,
            &link_id,
            Path::new(&output_directory),
        )
        .map_err(operation_error)?;
        let name = source
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(LinkPackage {
            chunk_paths: upload
                .chunk_paths
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect(),
            chunk_count: upload.chunk_count,
            size_bytes: upload.size_bytes,
            url: sharely_core::link::link_url(&base_url, &link_id, &upload.key, &name),
        })
    }

    /// Delivery state of a sent share for each device it was sent to.
    pub fn recipient_statuses(
        &self,
        share_id: Vec<u8>,
    ) -> Result<Vec<RecipientStatusInfo>, SharelyError> {
        let share_id = id16(share_id, "share id")?;
        let engine = self.engine.lock().map_err(operation_error)?;
        Ok(engine
            .recipient_statuses(&share_id)
            .map_err(operation_error)?
            .into_iter()
            .map(|view| RecipientStatusInfo {
                device_id: view.status.recipient.to_vec(),
                contact_name: view.contact.map(|contact| contact.name),
                state: view.status.state.as_str().into(),
                reason: view.status.reason,
                updated_at: view.status.updated_at,
            })
            .collect())
    }

    /// Make a group from devices. Each device of a saved contact makes that contact
    /// a member, so the group follows the devices the contact adds or removes
    /// later; this account's own devices are kept by id. Every device must be a
    /// contact's or this account's.
    pub fn create_recipient_group(
        &self,
        name: String,
        device_ids: Vec<Vec<u8>>,
    ) -> Result<RecipientGroupInfo, SharelyError> {
        let parsed = device_ids
            .into_iter()
            .map(|id| id16(id, "device id"))
            .collect::<Result<Vec<_>, _>>()?;
        let engine = self.engine.lock().map_err(operation_error)?;
        let group = engine
            .create_recipient_group(&name, &parsed)
            .map_err(operation_error)?;
        self.recipient_group_info(&engine, group)
    }

    /// Make a group of saved contacts. A send to it reaches the devices each
    /// contact has at the time.
    pub fn create_contact_group(
        &self,
        name: String,
        contact_ids: Vec<Vec<u8>>,
    ) -> Result<RecipientGroupInfo, SharelyError> {
        let parsed = contact_ids
            .into_iter()
            .map(|id| id16(id, "contact id"))
            .collect::<Result<Vec<_>, _>>()?;
        let engine = self.engine.lock().map_err(operation_error)?;
        for contact_id in &parsed {
            engine.contact(contact_id).map_err(operation_error)?;
        }
        let group = engine
            .create_contact_group(&name, &parsed, &[])
            .map_err(operation_error)?;
        self.recipient_group_info(&engine, group)
    }

    pub fn list_recipient_groups(&self) -> Result<Vec<RecipientGroupInfo>, SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        let groups = engine.list_recipient_groups().map_err(operation_error)?;
        groups
            .into_iter()
            .map(|group| self.recipient_group_info(&engine, group))
            .collect()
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
}

impl SharelyClient {
    fn recipient_group_info(
        &self,
        engine: &ShareEngine,
        group: proto::RecipientGroup,
    ) -> Result<RecipientGroupInfo, SharelyError> {
        let devices = engine
            .group_devices(&group, &self.device.keys.public().device_id())
            .map_err(operation_error)?;
        Ok(RecipientGroupInfo {
            group_id: group.id.to_vec(),
            name: group.name,
            contact_ids: group.contact_ids.iter().map(|id| id.to_vec()).collect(),
            device_ids: devices
                .iter()
                .map(|device| device.device_id().to_vec())
                .collect(),
        })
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

/// The shares arriving now, by receiver, so that one that comes two ways at once is
/// written by one of them at a time.
static ARRIVING: Mutex<Vec<([u8; 16], [u8; 16])>> = Mutex::new(Vec::new());

struct Arriving(([u8; 16], [u8; 16]));

impl Arriving {
    fn wait(device: &LocalDevice, share_id: [u8; 16], watch: &Watch) -> anyhow::Result<Self> {
        let key = (device.keys.public().device_id(), share_id);
        loop {
            watch.check()?;
            {
                let mut arriving = ARRIVING.lock().unwrap_or_else(|e| e.into_inner());
                if !arriving.contains(&key) {
                    arriving.push(key);
                    return Ok(Self(key));
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Arriving {
    fn drop(&mut self) {
        let mut arriving = ARRIVING.lock().unwrap_or_else(|e| e.into_inner());
        arriving.retain(|key| *key != self.0);
    }
}

impl SharelyClient {
    /// An engine of its own for a transfer, on the same database: a long or paused one must
    /// not keep everything else in the app waiting.
    fn transfer_engine(&self) -> Result<ShareEngine, SharelyError> {
        ShareEngine::open(&self.database).map_err(operation_error)
    }

    fn send_with_trust(
        &self,
        source_path: String,
        chunk_size: u32,
        share_id: [u8; 16],
        peer_address: String,
        watch: Option<Arc<TransferWatch>>,
        trust: impl FnOnce(&ShareEngine) -> anyhow::Result<TrustPolicy>,
    ) -> Result<ShareSummary, SharelyError> {
        self.recorded(
            Draft::send(Route::Nearby, &source_path, None),
            |draft, summary: &ShareSummary| {
                draft.share_id(&summary.share_id);
                draft.peer(&summary.peer_device_id, summary.peer_contact_name.as_ref());
            },
            || {
                let watch = watch_of(&watch);
                let me = self.introduced()?;
                let engine = self.transfer_engine()?;
                let trust = trust(&engine).map_err(operation_error)?;
                let (summary, peer) = send_file(
                    &engine,
                    &me,
                    Path::new(&source_path),
                    chunk_size,
                    share_id,
                    &peer_address,
                    &trust,
                    &watch.watch,
                )
                .map_err(transfer_error)?;
                self.remember(peer)?;
                Ok(summary)
            },
        )
    }

    fn receive_with_trust(
        &self,
        output_directory: String,
        device_id: Vec<u8>,
        watch: Option<Arc<TransferWatch>>,
        // Whether everyone who looks is told who waits here.
        named: bool,
        trust: impl Fn(&ShareEngine) -> anyhow::Result<TrustPolicy>,
    ) -> Result<ShareSummary, SharelyError> {
        let watch = watch_of(&watch);
        // Until a sender connects there is no transfer to remember.
        let connected = std::cell::Cell::new(false);
        self.recorded_if(
            || connected.get(),
            Draft::receive(Route::Nearby),
            nearby_draft,
            || {
                let device_id = id16(device_id, "device id")?;
                // Say at once if there is nobody to receive from.
                trust(&*self.engine.lock().map_err(operation_error)?).map_err(operation_error)?;
                let me = self.introduced()?;
                let (summary, peer) = receive_file(
                    &Mutex::new(self.transfer_engine()?),
                    &me,
                    PathBuf::from(output_directory),
                    device_id,
                    named,
                    &trust,
                    &watch.watch,
                    |_| {
                        connected.set(true);
                        Ok(true)
                    },
                )
                .map_err(transfer_error)?;
                self.remember(peer)?;
                Ok(summary)
            },
        )
    }

    /// Devices discovery can name: this account's other active devices and
    /// contacts' active devices.
    fn known_nearby_devices(&self) -> Result<Vec<NearbyDevice>, SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        let my_id = self.device.keys.public().device_id();
        let mut known = Vec::new();
        if let Some(set) = engine.own_devices().map_err(operation_error)? {
            for record in set
                .active
                .values()
                .filter(|record| record.device_id != my_id)
            {
                known.push(NearbyDevice {
                    signing: record.signing_public,
                    name: record.name.clone(),
                    contact_id: None,
                });
            }
        }
        for contact in engine.contacts().map_err(operation_error)? {
            let several = contact
                .devices
                .iter()
                .filter(|device| !device.revoked)
                .count()
                > 1;
            for device in contact.devices.iter().filter(|device| !device.revoked) {
                known.push(NearbyDevice {
                    signing: device.record.signing_public,
                    name: if several {
                        format!("{} ({})", contact.name, device.record.name)
                    } else {
                        contact.name.clone()
                    },
                    contact_id: Some(contact.id),
                });
            }
        }
        Ok(known)
    }

    fn remember(&self, peer: proto::DeviceRecord) -> Result<(), SharelyError> {
        self.keep_claimed_name(&peer);
        self.recent_peers
            .lock()
            .map_err(operation_error)?
            .insert(peer.device_id, peer);
        Ok(())
    }
}

/// Which share a mailbox send uploads.
enum MailboxSource {
    /// A new share of the file, with a new id.
    New { chunk_size: u32 },
    /// A share this device already started (`SharelyClient::send_share_via_mailbox`).
    Existing([u8; 16]),
}

/// The contact's name for a contact's device, the device's own name for one of
/// this account's devices, and `None` for a device this one does not trust.
fn sender_name(engine: &ShareEngine, device_id: &[u8; 16]) -> Result<Option<String>, SharelyError> {
    let Some(device) = engine.known_device(device_id).map_err(operation_error)? else {
        return Ok(None);
    };
    Ok(Some(
        engine
            .contact_for_device(device_id)
            .map_err(operation_error)?
            .map_or(device.name, |contact| contact.name),
    ))
}

/// The known device whose key signed this peer's answer to `challenge`, if any.
fn recognise<'a>(
    challenge: &[u8; 16],
    peer: &transport::LanPeer,
    known: &'a [NearbyDevice],
) -> Option<&'a NearbyDevice> {
    let signature = peer.presence?;
    let message = lan_presence_message(challenge, &peer.device_id, peer.address.port());
    known.iter().find(|device| {
        crypto::keys::verify(
            &device.signing,
            crypto::keys::SignContext::LanPresence,
            &message,
            &signature,
        )
        .is_ok()
    })
}

struct NearbyDevice {
    signing: [u8; 32],
    name: String,
    /// `None` for this account's own devices.
    contact_id: Option<sharely_core::ContactId>,
}

enum ContactCode {
    Account([u8; 32]),
    Device(proto::DeviceRecord),
}

/// A scanned contact code: an account id (32 bytes) or a device key (64 bytes),
/// in hex.
fn parse_contact_code(code: &str) -> Result<ContactCode, SharelyError> {
    let not_a_code = || SharelyError::Operation("that is not a Sharely contact code".into());
    let code = code.trim();
    if !code.len().is_multiple_of(2) || !code.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(not_a_code());
    }
    let bytes: Vec<u8> = (0..code.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&code[i..i + 2], 16).map_err(|_| not_a_code()))
        .collect::<Result<_, _>>()?;
    match bytes.len() {
        32 => Ok(ContactCode::Account(bytes.try_into().expect("32 bytes"))),
        64 => {
            let mut signing = [0u8; 32];
            let mut encryption = [0u8; 32];
            signing.copy_from_slice(&bytes[..32]);
            encryption.copy_from_slice(&bytes[32..]);
            let keys = crypto::keys::DevicePublicKeys {
                signing,
                encryption,
            };
            Ok(ContactCode::Device(proto::DeviceRecord {
                device_id: keys.device_id(),
                signing_public: signing,
                encryption_public: encryption,
                name: String::new(),
            }))
        }
        _ => Err(not_a_code()),
    }
}

/// Which mailbox shares carry synced-folder files, with the folder's title.
fn folder_shares(engine: &ShareEngine) -> Result<HashMap<[u8; 16], String>, SharelyError> {
    let mut shares = HashMap::new();
    for info in engine.documents().map_err(operation_error)? {
        if info.kind != Some(sharely_core::documents::DocKind::Folder) {
            continue;
        }
        let doc = engine.document(&info.doc_id).map_err(operation_error)?;
        for (_, entry) in doc.files().map_err(operation_error)? {
            if let Some(share_id) = entry.share_id {
                shares.insert(share_id, info.title.clone());
            }
        }
    }
    Ok(shares)
}

/// BLAKE3 and length of a file, read in pieces.
fn folder_file_info(path: &str, entry: &sharely_core::documents::FileEntry) -> FolderFile {
    FolderFile {
        path: path.to_owned(),
        size: entry.size,
        content_hash: entry.content_hash.to_vec(),
        share_id: entry.share_id.map(|id| id.to_vec()),
        modified: entry.modified,
        kept_on_server: entry.kept.is_some(),
    }
}

/// How many chunks a kept body of `size` bytes has; an empty file has one.
fn kept_chunk_count(size: u64, chunk_size: u32) -> Result<u32, SharelyError> {
    let count = size.div_ceil(u64::from(chunk_size)).max(1);
    u32::try_from(count)
        .ok()
        .filter(|count| *count <= MAX_KEPT_CHUNKS)
        .ok_or_else(|| SharelyError::Operation("the file has too many chunks".into()))
}

fn hash_file(path: &Path) -> Result<([u8; 32], u64), SharelyError> {
    let mut file = std::fs::File::open(path).map_err(operation_error)?;
    let mut hasher = blake3::Hasher::new();
    let size = std::io::copy(&mut file, &mut hasher).map_err(operation_error)?;
    Ok((hasher.finalize().into(), size))
}

/// Where a folder body is kept: named by its content hash.
fn body_path(body_directory: &str, content_hash: &[u8; 32]) -> Result<PathBuf, SharelyError> {
    let directory = PathBuf::from(body_directory);
    std::fs::create_dir_all(&directory).map_err(operation_error)?;
    Ok(directory.join(hex(content_hash)))
}

fn verification(verified: bool) -> Verification {
    if verified {
        Verification::Fingerprint
    } else {
        Verification::FirstUse
    }
}

fn id16(bytes: Vec<u8>, what: &str) -> Result<[u8; 16], SharelyError> {
    bytes
        .try_into()
        .map_err(|_| SharelyError::Operation(format!("{what} must be exactly 16 bytes")))
}

fn contact_info(contact: &Contact) -> Result<ContactInfo, SharelyError> {
    Ok(ContactInfo {
        contact_id: contact.id.to_vec(),
        name: contact.name.clone(),
        verification: contact.verification.as_str().into(),
        user_id: contact.user_id.map(|id| id.to_vec()),
        devices: contact
            .devices
            .iter()
            .map(|device| {
                Ok(ContactDeviceInfo {
                    device_id: device.record.device_id.to_vec(),
                    name: device.record.name.clone(),
                    fingerprint: fingerprint(
                        &public_keys(&device.record).map_err(operation_error)?,
                    ),
                    revoked: device.revoked,
                })
            })
            .collect::<Result<_, SharelyError>>()?,
    })
}

fn summary(
    engine: &ShareEngine,
    header: &proto::ShareHeader,
    peer: &proto::DeviceRecord,
) -> anyhow::Result<ShareSummary> {
    Ok(ShareSummary {
        share_id: header.id.to_vec(),
        chunk_count: header.chunk_count,
        peer_fingerprint: fingerprint(&public_keys(peer)?),
        peer_device_id: peer.device_id.to_vec(),
        peer_contact_name: engine
            .contact_for_device(&peer.device_id)?
            .map(|contact| contact.name),
        path: String::new(),
        file_name: String::new(),
        media_type: String::new(),
    })
}

/// Move a completed download to the sender's file name and say where it is.
fn with_received_file(
    mut summary: ShareSummary,
    output: &Path,
    manifest: Option<&proto::FileManifest>,
) -> anyhow::Result<ShareSummary> {
    let saved = sharely_core::place_received_file(output, manifest)?;
    summary.path = saved.to_string_lossy().into_owned();
    if let Some(manifest) = manifest {
        summary.file_name = manifest.name.clone();
        summary.media_type = manifest.media_type.clone();
    } else {
        summary.media_type = "application/octet-stream".into();
    }
    Ok(summary)
}

#[allow(clippy::too_many_arguments)]
fn send_file(
    engine: &ShareEngine,
    device: &LocalDevice,
    source_path: &Path,
    chunk_size: u32,
    share_id: [u8; 16],
    peer_address: &str,
    trust: &TrustPolicy,
    watch: &Watch,
) -> anyhow::Result<(ShareSummary, proto::DeviceRecord)> {
    // The same share id sent again (a retry, or after the mailbox) keeps its key,
    // so the receiver keeps the chunks it has.
    let prepared = engine.file_share(source_path, chunk_size, share_id, device)?;
    watch.check()?;
    let mut connection = TcpConnection::connect(peer_address)?;
    watch.on_cancel(connection.closer()?);
    let sent = block_on(engine.send_file_watched(
        &mut Blocking(connection),
        source_path,
        &prepared,
        device,
        trust,
        watch,
    ));
    watch.clear_hooks();
    let receiver = closed_by_cancel(sent, watch)?;
    Ok((summary(engine, &prepared.header, &receiver)?, receiver))
}

#[allow(clippy::too_many_arguments)]
fn receive_file(
    engine: &Mutex<ShareEngine>,
    device: &LocalDevice,
    output_directory: PathBuf,
    device_id: [u8; 16],
    named: bool,
    trust: impl Fn(&ShareEngine) -> anyhow::Result<TrustPolicy>,
    watch: &Watch,
    take: impl FnOnce(&OfferedShare) -> anyhow::Result<bool>,
) -> anyhow::Result<(ShareSummary, proto::DeviceRecord)> {
    let server = TcpTransport::listen("0.0.0.0:0")?;
    let address = server.local_addr()?;
    // A copy of the keys for the advertiser's thread, to sign presence answers.
    let keys = crypto::keys::DeviceKeys::from_seed(&device.keys.to_seed()[..])?;
    let sign: transport::PresenceSigner =
        Box::new(move |message| keys.sign(crypto::keys::SignContext::LanPresence, message));
    let _advertiser = if named {
        LanAdvertiser::start_with_name(device_id, address.port(), sign, &device.name)?
    } else {
        LanAdvertiser::start_with_presence(device_id, address.port(), sign)?
    };
    receive_file_from_server(
        engine,
        device,
        output_directory,
        &server,
        trust,
        watch,
        take,
    )
}

/// Wait for one sender on `server` and receive its share, unless `take` says no to what it
/// offers. Cancelling `watch` stops the wait, or closes the connection mid-transfer.
/// `engine` is free for other work until the share is taken.
fn receive_file_from_server(
    engine: &Mutex<ShareEngine>,
    device: &LocalDevice,
    output_directory: PathBuf,
    server: &TcpServer,
    trust: impl Fn(&ShareEngine) -> anyhow::Result<TrustPolicy>,
    watch: &Watch,
    take: impl FnOnce(&OfferedShare) -> anyhow::Result<bool>,
) -> anyhow::Result<(ShareSummary, proto::DeviceRecord)> {
    let mut connection = server
        .accept_until(|| watch.is_cancelled())?
        .ok_or(sharely_core::Cancelled)?;
    watch.on_cancel(connection.closer()?);
    let locked = || {
        engine
            .lock()
            .map_err(|_| anyhow::anyhow!("engine lock poisoned"))
    };
    let trust = trust(&*locked()?)?;
    let mut connection = Blocking(connection);
    let received = (|| {
        let offer = block_on(sharely_core::read_offer(&mut connection, device, &trust))?;
        if !take(&offer)? {
            block_on(sharely_core::decline_offer(&mut connection, &offer))?;
            return Err(sharely_core::Declined("not wanted here".into()).into());
        }
        let engine = locked()?;
        block_on(receive_share(
            &engine,
            device,
            output_directory,
            &mut connection,
            offer,
            watch,
        ))
    })();
    // The connection is gone; a late cancel has nothing left to close.
    watch.clear_hooks();
    closed_by_cancel(received, watch)
}

/// A read or write failing because cancel closed the socket is a cancellation.
fn closed_by_cancel<T>(result: anyhow::Result<T>, watch: &Watch) -> anyhow::Result<T> {
    match result {
        Err(error) if watch.is_cancelled() && !sharely_core::watch::is_cancelled(&error) => {
            Err(error.context(sharely_core::Cancelled))
        }
        result => result,
    }
}

fn nearby_draft(draft: &mut Draft, summary: &ShareSummary) {
    draft.share_id(&summary.share_id);
    draft.peer(&summary.peer_device_id, summary.peer_contact_name.as_ref());
    if !summary.path.is_empty() {
        draft.saved(&summary.path, &summary.file_name);
    }
}

/// Receive an offered share from its connection into `output_directory`.
async fn receive_share<C: transport::AsyncConnection>(
    engine: &ShareEngine,
    device: &LocalDevice,
    output_directory: PathBuf,
    connection: &mut C,
    offer: OfferedShare,
    watch: &Watch,
) -> anyhow::Result<(ShareSummary, proto::DeviceRecord)> {
    std::fs::create_dir_all(&output_directory)?;
    let _turn = Arriving::wait(device, offer.header.id, watch)?;
    // The share's own file name, the one `receive_from_mailbox` uses too. A
    // transfer cut short leaves its chunks there for the next attempt, over any
    // route (LAN, internet or mailbox), to keep.
    let received = engine
        .receive_offered(
            connection,
            offer,
            |header| Ok(output_directory.join(received_file_name(&header.id))),
            device,
            watch,
        )
        .await?;
    // Complete: now it moves to the sender's file name.
    let output = output_directory.join(received_file_name(&received.header.id));
    let summary = with_received_file(
        summary(engine, &received.header, &received.sender)?,
        &output,
        received.manifest.as_ref(),
    )?;
    Ok((summary, received.sender))
}

fn account_info(set: &crypto::chain::DeviceSet, me: &LocalDevice) -> AccountInfo {
    let my_id = me.keys.public().device_id();
    AccountInfo {
        user_id: set.user_id.to_vec(),
        devices: set
            .active
            .values()
            .map(|device| AccountDeviceInfo {
                device_id: device.device_id.to_vec(),
                name: device.name.clone(),
                is_this_device: device.device_id == my_id,
            })
            .collect(),
    }
}

impl SharelyClient {
    fn create_document(
        &self,
        kind: sharely_core::documents::DocKind,
        title: &str,
    ) -> Result<Vec<u8>, SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        engine
            .create_document(&self.device.keys, kind, title)
            .map(|doc_id| doc_id.to_vec())
            .map_err(operation_error)
    }

    fn add_account_contact_with(
        &self,
        name: String,
        user_id: [u8; 32],
        verification: Verification,
    ) -> Result<ContactInfo, SharelyError> {
        if self.own_user_id().ok() == Some(user_id) {
            return Err(SharelyError::Operation(
                "that is this device's own account".into(),
            ));
        }
        let server = self.server()?;
        let (chain, _) = server.fetch_chain(&user_id).map_err(network_error)?;
        let engine = self.engine.lock().map_err(operation_error)?;
        engine
            .add_account_contact(&name, &chain, verification)
            .map_err(operation_error)
            .and_then(|contact| contact_info(&contact))
    }

    fn folder_entry(
        &self,
        doc_id: Vec<u8>,
        path: &str,
    ) -> Result<sharely_core::documents::FileEntry, SharelyError> {
        let doc_id = id16(doc_id, "document id")?;
        let engine = self.engine.lock().map_err(operation_error)?;
        engine
            .document(&doc_id)
            .and_then(|doc| doc.file(path))
            .map_err(operation_error)?
            .ok_or_else(|| SharelyError::Operation(format!("no file {path:?} in this folder")))
    }

    /// `add_folder_file`, unless `guard` refuses the folder as it is once the body
    /// has been uploaded.
    fn add_folder_file_if(
        &self,
        doc_id: Vec<u8>,
        source_path: String,
        path: String,
        body_directory: String,
        chunk_size: u32,
        guard: impl FnOnce(&sharely_core::documents::Document) -> anyhow::Result<()>,
    ) -> Result<FolderFile, SharelyError> {
        sharely_core::documents::check_path(&path).map_err(operation_error)?;
        {
            // Fail before uploading if this is not a folder.
            let engine = self.engine.lock().map_err(operation_error)?;
            let doc_id = id16(doc_id.clone(), "document id")?;
            engine
                .document(&doc_id)
                .and_then(|doc| doc.files())
                .map_err(operation_error)?;
        }
        let (content_hash, size) = hash_file(Path::new(&source_path))?;
        let body = body_path(&body_directory, &content_hash)?;
        if !body.exists() {
            let partial = body.with_extension("partial");
            std::fs::copy(&source_path, &partial).map_err(operation_error)?;
            std::fs::rename(&partial, &body).map_err(operation_error)?;
        }
        let kept = self.keep_folder_body(&body, size, chunk_size)?;
        let share_id = match kept {
            Some(_) => None,
            None => self
                .send_folder_body(&body, chunk_size)?
                .map(|id| id16(id, "share id"))
                .transpose()?,
        };
        let entry = sharely_core::documents::FileEntry {
            size,
            content_hash,
            share_id,
            kept,
            modified: unix_now(),
        };
        let file = folder_file_info(&path, &entry);
        let sent = entry.kept.as_ref().map(|kept| kept.file_id);
        self.put_entries(doc_id, vec![(path, entry)], false, guard)
            .inspect_err(|_| self.release_kept_files(sent.into_iter().collect()))?;
        Ok(file)
    }

    /// Write folder entries as one edit. With `keep_bodies`, an entry replacing
    /// one with the same content keeps that entry's kept body; kept bodies the
    /// folder no longer lists are deleted from the server.
    fn put_entries(
        &self,
        doc_id: Vec<u8>,
        mut entries: Vec<(String, sharely_core::documents::FileEntry)>,
        keep_bodies: bool,
        guard: impl FnOnce(&sharely_core::documents::Document) -> anyhow::Result<()>,
    ) -> Result<(), SharelyError> {
        let mut released = Vec::new();
        self.edit_document(doc_id, |doc| {
            guard(doc)?;
            for (path, entry) in &mut entries {
                if let Some(old) = doc.file(path)?
                    && let Some(kept) = old.kept
                {
                    if keep_bodies && entry.kept.is_none() && old.content_hash == entry.content_hash
                    {
                        entry.kept = Some(kept);
                    } else if entry.kept.as_ref() != Some(&kept) {
                        released.push(kept.file_id);
                    }
                }
                doc.put_file(path, entry)?;
            }
            Ok(())
        })?;
        self.release_kept_files(released);
        Ok(())
    }

    /// Delete kept files from the server that no folder lists any more. Best
    /// effort: `prune_kept_files` catches what this misses.
    fn release_kept_files(&self, candidates: Vec<[u8; 16]>) {
        if candidates.is_empty() {
            return;
        }
        let Ok(server) = self.server() else {
            return;
        };
        let referenced = match self
            .engine
            .lock()
            .map_err(operation_error)
            .and_then(|engine| engine.referenced_kept_files().map_err(operation_error))
        {
            Ok(referenced) => referenced,
            Err(_) => return,
        };
        for file_id in candidates {
            if !referenced.contains(&file_id) {
                let _ = server.delete_kept_file(&self.device.keys, &file_id);
            }
        }
    }

    /// Encrypt a folder body with a fresh key and keep it on the server. `None`
    /// if the account's storage is full.
    fn keep_folder_body(
        &self,
        body: &Path,
        size: u64,
        chunk_size: u32,
    ) -> Result<Option<sharely_core::documents::KeptBody>, SharelyError> {
        if chunk_size == 0 || chunk_size as usize > MAX_KEPT_CHUNK_BYTES {
            return Err(SharelyError::Operation(format!(
                "chunk size must be 1 to {MAX_KEPT_CHUNK_BYTES} bytes"
            )));
        }
        let chunk_count = kept_chunk_count(size, chunk_size)?;
        let server = self.server()?;
        self.own_user_id()?;
        let file_id: [u8; 16] = crypto::random_key()[..16]
            .try_into()
            .map_err(operation_error)?;
        let key = crypto::random_key();
        // The cipher adds the same overhead to every chunk.
        let overhead = crypto::encrypt_chunk(&key, &file_id, 0, true, &[])
            .map_err(operation_error)?
            .0
            .len() as u64;
        let ciphertext_size = size + overhead * u64::from(chunk_count);
        match server.create_kept_file(&self.device.keys, &file_id, chunk_count, ciphertext_size) {
            Ok(()) => {}
            Err(error) if error.status() == Some(402) => return Ok(None),
            Err(error) => return Err(network_error(error)),
        }
        let mut source = std::fs::File::open(body).map_err(operation_error)?;
        let mut buffer = Zeroizing::new(Vec::with_capacity(chunk_size as usize));
        for index in 0..chunk_count {
            buffer.clear();
            std::io::Read::read_to_end(
                &mut std::io::Read::take(&mut source, u64::from(chunk_size)),
                &mut buffer,
            )
            .map_err(operation_error)?;
            let is_last = index + 1 == chunk_count;
            if !is_last && buffer.len() != chunk_size as usize {
                return Err(SharelyError::Operation(
                    "the file changed while it was uploaded".into(),
                ));
            }
            let (ciphertext, _) = crypto::encrypt_chunk(&key, &file_id, index, is_last, &buffer)
                .map_err(operation_error)?;
            server
                .upload_kept_chunk(&self.device.keys, &file_id, index, &ciphertext)
                .map_err(network_error)?;
        }
        server
            .complete_kept_file(&self.device.keys, &file_id)
            .map_err(network_error)?;
        Ok(Some(sharely_core::documents::KeptBody {
            file_id,
            key,
            chunk_size,
        }))
    }

    /// Download and decrypt a kept body into `body`, checking it against the
    /// folder's content hash.
    fn fetch_kept_body(
        &self,
        kept: &sharely_core::documents::KeptBody,
        size: u64,
        content_hash: &[u8; 32],
        body: &Path,
    ) -> Result<(), SharelyError> {
        let server = self.server()?;
        let chunk_count = kept_chunk_count(size, kept.chunk_size)?;
        let partial = body.with_extension("partial");
        let mut output = std::fs::File::create(&partial).map_err(operation_error)?;
        let mut hasher = blake3::Hasher::new();
        let written = (|| {
            for index in 0..chunk_count {
                let ciphertext = server
                    .download_kept_chunk(&self.device.keys, &kept.file_id, index)
                    .map_err(network_error)?;
                let is_last = index + 1 == chunk_count;
                let plaintext =
                    crypto::decrypt_chunk(&kept.key, &kept.file_id, index, is_last, &ciphertext)
                        .map_err(|_| {
                            SharelyError::Operation("the kept copy could not be decrypted".into())
                        })?;
                hasher.update(&plaintext);
                std::io::Write::write_all(&mut output, &plaintext).map_err(operation_error)?;
            }
            output.sync_all().map_err(operation_error)
        })();
        if let Err(error) = written {
            let _ = std::fs::remove_file(&partial);
            return Err(error);
        }
        if hasher.finalize().as_bytes() != content_hash {
            let _ = std::fs::remove_file(&partial);
            return Err(SharelyError::Operation(
                "the kept copy does not match the folder entry".into(),
            ));
        }
        std::fs::rename(&partial, body).map_err(operation_error)
    }

    /// Upload a folder body for this account's other devices; `None` if there are none.
    fn send_folder_body(
        &self,
        body: &Path,
        chunk_size: u32,
    ) -> Result<Option<Vec<u8>>, SharelyError> {
        let others = {
            let engine = self.engine.lock().map_err(operation_error)?;
            engine
                .own_other_devices(&self.device)
                .map_err(operation_error)?
                .len()
        };
        if others == 0 {
            return Ok(None);
        }
        let sent =
            self.send_to_own_devices_via_mailbox(body.to_string_lossy().into_owned(), chunk_size)?;
        Ok(Some(sent.share_id))
    }

    fn edit_document<T>(
        &self,
        doc_id: Vec<u8>,
        edit: impl FnOnce(&mut sharely_core::documents::Document) -> anyhow::Result<T>,
    ) -> Result<T, SharelyError> {
        let doc_id = id16(doc_id, "document id")?;
        let engine = self.engine.lock().map_err(operation_error)?;
        engine
            .edit_document(&self.device.keys, &doc_id, edit)
            .map_err(operation_error)
    }
}

/// `StaleAccountChain` for items from devices missing from the cached chain.
fn chain_error(error: anyhow::Error) -> SharelyError {
    if error.is::<sharely_core::account::UnknownSender>() {
        SharelyError::StaleAccountChain(error.to_string())
    } else {
        operation_error(error)
    }
}

/// `SyncServer` over the HTTP client, for `sharely_core::remote`.
struct RemoteSync<'a> {
    client: &'a SharelyClient,
    server: &'a sharely_net::ServerClient,
}

impl sharely_core::remote::SyncServer for RemoteSync<'_> {
    fn post_clip(&self, item: &[u8]) -> anyhow::Result<u64> {
        Ok(self.server.post_clipboard(&self.client.device.keys, item)?)
    }

    fn poll_clip(&self, after: u64, wait: u64) -> anyhow::Result<Option<(u64, Vec<u8>)>> {
        Ok(self
            .server
            .poll_clipboard(&self.client.device.keys, after, wait)?)
    }

    fn post_op(
        &self,
        doc_id: &[u8; 16],
        item: &[u8],
        snapshot_through: Option<u64>,
    ) -> anyhow::Result<u64> {
        Ok(self
            .server
            .post_sync_op(&self.client.device.keys, doc_id, item, snapshot_through)?)
    }

    fn changes(&self, after: u64, wait: u64) -> anyhow::Result<(Vec<[u8; 16]>, u64)> {
        Ok(self
            .server
            .sync_changes(&self.client.device.keys, after, wait)?)
    }

    fn ops(&self, doc_id: &[u8; 16], after: u64) -> anyhow::Result<sharely_core::remote::OpPage> {
        Ok(self
            .server
            .sync_ops(&self.client.device.keys, doc_id, after)?)
    }

    fn refresh_chain(&self) -> anyhow::Result<()> {
        self.client
            .refresh_account()
            .map(|_| ())
            .map_err(|error| anyhow::anyhow!(error.to_string()))
    }

    fn is_refusal(&self, error: &anyhow::Error) -> bool {
        error
            .downcast_ref::<sharely_net::NetError>()
            .and_then(sharely_net::NetError::status)
            == Some(403)
    }
}

impl SharelyClient {
    fn engine_guard(&self) -> anyhow::Result<std::sync::MutexGuard<'_, ShareEngine>> {
        self.engine
            .lock()
            .map_err(|_| anyhow::anyhow!("engine lock poisoned"))
    }

    fn server(&self) -> Result<Arc<sharely_net::ServerClient>, SharelyError> {
        self.server
            .lock()
            .map_err(operation_error)?
            .clone()
            .ok_or_else(|| SharelyError::Operation("no server set; call connect_server".into()))
    }

    /// Refuse a presence lookup or signal for a device this one does not trust.
    fn known_signal_peer(&self, device_id: &[u8; 16]) -> Result<(), SharelyError> {
        self.own_user_id()?;
        self.engine
            .lock()
            .map_err(operation_error)?
            .known_device(device_id)
            .map_err(operation_error)?
            .map(|_| ())
            .ok_or_else(|| {
                SharelyError::Operation(
                    "not one of this account's devices or a contact's device".into(),
                )
            })
    }

    /// Fetch the own account's chain and apply it, or leave the account if the
    /// server shows it was deleted or this device was removed.
    fn sync_own_account(&self) -> Result<AccountStatus, SharelyError> {
        let server = self.server()?;
        let user_id = self.own_user_id()?;
        let fetched = server.fetch_chain(&user_id);
        let engine = self.engine.lock().map_err(operation_error)?;
        // Signed out while the answer was on its way: it must not bring the account back.
        let still = engine.own_devices().map_err(operation_error)?;
        if still.is_none_or(|own| own.user_id != user_id) {
            return Ok(AccountStatus::NoAccount);
        }
        let chain = match fetched {
            Ok((chain, _)) => chain,
            Err(error)
                if error.status() == Some(404)
                    && engine
                        .own_account_registered(server.base_url())
                        .map_err(operation_error)? =>
            {
                engine
                    .leave_own_account(LEFT_DELETED)
                    .map_err(operation_error)?;
                server.sign_out();
                return Ok(AccountStatus::Deleted);
            }
            Err(error) => return Err(network_error(error)),
        };
        if engine
            .removed_from_own_account(&self.device.keys, &chain)
            .map_err(operation_error)?
        {
            engine
                .leave_own_account(LEFT_REMOVED)
                .map_err(operation_error)?;
            server.sign_out();
            return Ok(AccountStatus::Removed);
        }
        engine
            .set_own_chain(&self.device.keys, &chain)
            .map_err(operation_error)?;
        engine
            .mark_own_account_registered(server.base_url())
            .map_err(operation_error)?;
        Ok(AccountStatus::Active)
    }

    fn mark_registered(&self, server: &sharely_net::ServerClient) -> Result<(), SharelyError> {
        self.engine
            .lock()
            .map_err(operation_error)?
            .mark_own_account_registered(server.base_url())
            .map_err(operation_error)
    }

    fn own_user_id(&self) -> Result<[u8; 32], SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        engine
            .own_devices()
            .map_err(operation_error)?
            .map(|set| set.user_id)
            .ok_or_else(|| {
                SharelyError::Operation("this device has no account; call create_account".into())
            })
    }
}

impl SharelyClient {
    /// Look the account up again if a file waits from a device this one does not know. It
    /// may be one of the account's own, added while this one was closed. Once for each
    /// file: those from strangers stay unknown. Best effort, as the file waits either way.
    fn meet_new_senders(&self, waiting: &[sharely_net::InboxEntry]) -> Result<(), SharelyError> {
        let strangers = {
            let engine = self.engine.lock().map_err(operation_error)?;
            if engine.own_devices().map_err(operation_error)?.is_none() {
                return Ok(());
            }
            let mut strangers = HashSet::new();
            for entry in waiting {
                let known = engine.known_device(&entry.sender_device);
                if known.map_err(operation_error)?.is_none() {
                    strangers.insert(entry.share_id);
                }
            }
            strangers
        };
        let looked_up =
            strangers.is_subset(&*self.inbox_strangers.lock().map_err(operation_error)?);
        if looked_up || self.sync_own_account().is_ok() {
            *self.inbox_strangers.lock().map_err(operation_error)? = strangers;
        }
        Ok(())
    }

    /// `author` is the account that sent it, if its sender need not be a contact.
    /// The name of a file that waits, from its header. Nothing if that cannot be fetched
    /// now or is not genuine: the file is listed all the same.
    fn waiting_file_name(
        &self,
        share_id: &[u8; 16],
        sender: &proto::DeviceRecord,
    ) -> Option<String> {
        if let Some(name) = self.inbox_names.lock().ok()?.get(share_id) {
            return Some(name.clone());
        }
        let keys = &self.device.keys;
        let header = self.server().ok()?.mailbox_header(keys, share_id).ok()?;
        let sender = public_keys(sender).ok()?;
        let key = sharely_core::envelope::open_header(&header, keys, &sender).ok()?;
        let name = sharely_core::envelope::manifest::open_file_manifest(&header, &key)?.name;
        let name = sharely_core::link::safe_file_name(&name);
        let mut names = self.inbox_names.lock().ok()?;
        names.insert(*share_id, name.clone());
        Some(name)
    }

    fn receive_mailbox_share(
        &self,
        share_id: Vec<u8>,
        output_directory: String,
        watch: Option<Arc<TransferWatch>>,
        author: Option<[u8; 32]>,
    ) -> Result<ShareSummary, SharelyError> {
        let watch = watch_of(&watch);
        self.recorded(
            {
                let mut draft = Draft::receive(Route::Mailbox);
                draft.share_id(&share_id);
                draft
            },
            |draft, summary: &ShareSummary| {
                draft.share_id(&summary.share_id);
                draft.peer(&summary.peer_device_id, summary.peer_contact_name.as_ref());
                if !summary.path.is_empty() {
                    draft.saved(&summary.path, &summary.file_name);
                }
            },
            || {
                let share_id = id16(share_id, "share id")?;
                let server = self.server()?;
                let keys = &self.device.keys;
                let header = server
                    .mailbox_header(keys, &share_id)
                    .map_err(network_error)?;
                let directory = PathBuf::from(output_directory);
                std::fs::create_dir_all(&directory).map_err(operation_error)?;
                let output = directory.join(received_file_name(&share_id));
                // Someone who is no contact, but whose account the caller vouches for.
                let author = match author {
                    Some(user) => self.devices_of(&user)?.active.remove(&header.sender),
                    None => None,
                };
                let received = {
                    let _turn = Arriving::wait(&self.device, share_id, &watch.watch)
                        .map_err(transfer_error)?;
                    self.transfer_engine()?
                        .receive_via_mailbox_from(
                            author,
                            &header,
                            &output,
                            &self.device,
                            |index| Ok(server.download_mailbox_chunk(keys, &share_id, index)?),
                            &watch.watch,
                        )
                        .map_err(transfer_error)?
                };
                server
                    .mark_mailbox_downloaded(keys, &share_id)
                    .map_err(network_error)?;
                let peer = received.sender.clone();
                let contact = {
                    let engine = self.engine.lock().map_err(operation_error)?;
                    engine
                        .contact_for_device(&peer.device_id)
                        .map_err(operation_error)?
                };
                let summary = ShareSummary {
                    share_id: share_id.to_vec(),
                    chunk_count: received.header.chunk_count,
                    peer_fingerprint: fingerprint(&public_keys(&peer).map_err(operation_error)?),
                    peer_device_id: peer.device_id.to_vec(),
                    peer_contact_name: contact.map(|contact| contact.name),
                    path: String::new(),
                    file_name: String::new(),
                    media_type: String::new(),
                };
                let summary = with_received_file(summary, &output, received.manifest.as_ref())
                    .map_err(operation_error)?;
                self.remember(peer)?;
                Ok(summary)
            },
        )
    }
}

impl SharelyClient {
    fn send_via_mailbox(
        &self,
        source_path: String,
        share: MailboxSource,
        watch: &Watch,
        recipients: impl FnOnce(
            &ShareEngine,
            &LocalDevice,
        ) -> anyhow::Result<Vec<crypto::keys::DevicePublicKeys>>,
    ) -> Result<MailboxSendInfo, SharelyError> {
        let server = self.server()?;
        let keys = &self.device.keys;
        let share_id: [u8; 16] = match share {
            MailboxSource::New { .. } => crypto::random_key()[..16]
                .try_into()
                .map_err(operation_error)?,
            MailboxSource::Existing(share_id) => share_id,
        };
        let engine = self.transfer_engine()?;
        let source = Path::new(&source_path);
        let existing = match share {
            MailboxSource::New { .. } => None,
            MailboxSource::Existing(share_id) => Some(
                engine
                    .existing_file_share(&share_id, source, &self.device)
                    .map_err(operation_error)?
                    .ok_or_else(|| {
                        SharelyError::Operation(
                            "no share with that id was started from this file on this device, \
                             or the file has changed since"
                                .into(),
                        )
                    })?,
            ),
        };
        let recipients = recipients(&engine, &self.device).map_err(operation_error)?;
        let created = std::cell::Cell::new(false);
        // Chunks go up in order, so the next one's index is how many are there.
        let progress = std::cell::Cell::new(sharely_core::Progress {
            chunks_done: 0,
            chunk_count: 0,
            chunk_size: 0,
        });
        let create = |header: &proto::ShareHeader, size: u64| {
            watch.check()?;
            server.create_mailbox_share(keys, header, size)?;
            created.set(true);
            progress.set(sharely_core::Progress {
                chunks_done: 0,
                chunk_count: header.chunk_count,
                chunk_size: header.chunk_size,
            });
            watch.report(progress.get());
            Ok(())
        };
        let upload = |index: u32, ciphertext: &[u8]| {
            watch.check()?;
            server.upload_mailbox_chunk(keys, &share_id, index, ciphertext)?;
            progress.set(sharely_core::Progress {
                chunks_done: index + 1,
                ..progress.get()
            });
            watch.report(progress.get());
            Ok(())
        };
        let complete = || Ok(server.complete_mailbox_share(keys, &share_id)?);
        let result = match (&share, &existing) {
            (_, Some(prepared)) => engine.send_prepared_via_mailbox(
                source,
                prepared,
                &self.device,
                &recipients,
                create,
                upload,
                complete,
            ),
            (MailboxSource::New { chunk_size }, None) => engine.send_via_mailbox(
                source,
                *chunk_size,
                share_id,
                &self.device,
                &recipients,
                create,
                upload,
                complete,
            ),
            (MailboxSource::Existing(_), None) => unreachable!("checked above"),
        };
        match result {
            Ok(share) => Ok(MailboxSendInfo {
                share_id: share_id.to_vec(),
                chunk_count: share.header.chunk_count,
                size_bytes: share.size_bytes,
                recipient_devices: recipients.len() as u32,
            }),
            Err(error) => {
                // Release the quota held by a half-uploaded share. If this fails
                // too, the server expires it.
                if created.get() {
                    let _ = server.delete_mailbox_share(keys, &share_id);
                }
                Err(transfer_error(error))
            }
        }
    }
}

impl SharelyClient {
    fn background_uploader(&self) -> Result<Arc<dyn BackgroundUploader>, SharelyError> {
        self.uploader
            .lock()
            .map_err(operation_error)?
            .clone()
            .ok_or_else(|| {
                SharelyError::Operation(
                    "no background uploader; call set_background_uploader".into(),
                )
            })
    }

    fn background_send(
        &self,
        share_id: &[u8; 16],
    ) -> Result<Option<sharely_core::mailbox::BackgroundSend>, SharelyError> {
        Ok(self
            .engine
            .lock()
            .map_err(operation_error)?
            .background_sends()
            .map_err(operation_error)?
            .into_iter()
            .find(|send| send.header.id == *share_id))
    }

    fn send_in_background(
        &self,
        source_path: String,
        chunk_size: u32,
        staging_directory: String,
        peer_name: Option<String>,
        recipients: impl FnOnce(
            &ShareEngine,
            &LocalDevice,
        ) -> anyhow::Result<Vec<crypto::keys::DevicePublicKeys>>,
    ) -> Result<BackgroundSendInfo, SharelyError> {
        self.server()?;
        self.background_uploader()?;
        let send = {
            let engine = self.engine.lock().map_err(operation_error)?;
            let recipients = recipients(&engine, &self.device).map_err(operation_error)?;
            engine
                .stage_background_send(
                    Path::new(&source_path),
                    chunk_size,
                    &self.device,
                    &recipients,
                    peer_name.as_deref(),
                    Path::new(&staging_directory),
                )
                .map_err(engine_error)?
        };
        let pending = pending_chunks(&send);
        let info = self.hand_off(send, &pending);
        if info.state == "failed" {
            return Err(SharelyError::Operation(format!(
                "the server refused the share; nothing was sent: {}",
                info.error.as_deref().unwrap_or("no detail")
            )));
        }
        Ok(info)
    }

    /// Create the share on the server if that has not happened yet, then queue
    /// `chunks` with fresh upload URLs, or complete the share once every chunk is
    /// in. Errors are reported in the result: unreachable server or uploader,
    /// "uploading" (kept for `resume_background_sends`); refused, "failed" (dropped).
    fn hand_off(
        &self,
        send: sharely_core::mailbox::BackgroundSend,
        chunks: &[u32],
    ) -> BackgroundSendInfo {
        let share_id = send.header.id;
        let result = (|| -> anyhow::Result<Option<Vec<(u32, String)>>> {
            let server = self.server()?;
            let keys = &self.device.keys;
            if !send.created {
                match server.create_mailbox_share(keys, &send.header, send.size_bytes) {
                    Ok(()) => {}
                    // Created before the app was stopped, but not yet recorded.
                    Err(error) if error.status() == Some(409) => {}
                    Err(error) => return Err(error.into()),
                }
                self.engine_guard()?
                    .mark_background_send_created(&share_id)?;
            }
            if send.uploaded.len() as u32 == send.header.chunk_count {
                server.complete_mailbox_share(keys, &share_id)?;
                return Ok(None);
            }
            let chunks: Vec<u32> = chunks
                .iter()
                .copied()
                .filter(|index| !send.uploaded.contains(index))
                .collect();
            let (_, urls) = server.mailbox_chunk_urls(keys, &share_id, true, &chunks)?;
            Ok(Some(urls))
        })();
        let urls = match result {
            Ok(Some(urls)) => urls,
            Ok(None) => {
                self.end_background_send(&send, None);
                return background_send_info(&send, "complete");
            }
            Err(error) => {
                let transient = error
                    .chain()
                    .find_map(|cause| cause.downcast_ref::<sharely_net::NetError>())
                    .is_none_or(|error| {
                        matches!(error, sharely_net::NetError::Transport(_))
                            || error.status().is_some_and(|status| status >= 500)
                    });
                let message = Some(format!("{error:#}"));
                if transient {
                    return background_send_failure(&send, "uploading", message);
                }
                self.drop_background_send(&send, &format!("{error:#}"));
                return background_send_failure(&send, "failed", message);
            }
        };
        // No lock is held here: the uploader may call back into the client.
        if let Ok(uploader) = self.background_uploader() {
            for (index, url) in urls {
                let path = sharely_core::mailbox::background_chunk_path(&send.stage_dir, index);
                let queued = uploader.enqueue(
                    share_id.to_vec(),
                    index,
                    path.to_string_lossy().into_owned(),
                    url,
                );
                if let Err(error) = queued {
                    return background_send_failure(&send, "uploading", Some(error.to_string()));
                }
            }
        }
        background_send_info(&send, "uploading")
    }

    /// Withdraw a send the server refused or lost, and delete its staged files.
    fn drop_background_send(&self, send: &sharely_core::mailbox::BackgroundSend, error: &str) {
        if send.created
            && let Ok(server) = self.server()
        {
            let _ = server.delete_mailbox_share(&self.device.keys, &send.header.id);
        }
        self.end_background_send(send, Some(error.into()));
    }

    /// Forget a send that is over and add it to the history. Two reports can end it at
    /// once; only one records it.
    fn end_background_send(
        &self,
        send: &sharely_core::mailbox::BackgroundSend,
        error: Option<String>,
    ) {
        let ended = self
            .engine_guard()
            .and_then(|engine| engine.finish_background_send(&send.header.id));
        if matches!(ended, Ok(true)) {
            self.record_background_send(send, error);
        }
    }
}

fn pending_chunks(send: &sharely_core::mailbox::BackgroundSend) -> Vec<u32> {
    (0..send.header.chunk_count)
        .filter(|index| !send.uploaded.contains(index))
        .collect()
}

fn background_send_info(
    send: &sharely_core::mailbox::BackgroundSend,
    state: &str,
) -> BackgroundSendInfo {
    background_send_failure(send, state, None)
}

fn background_send_failure(
    send: &sharely_core::mailbox::BackgroundSend,
    state: &str,
    error: Option<String>,
) -> BackgroundSendInfo {
    BackgroundSendInfo {
        share_id: send.header.id.to_vec(),
        chunk_count: send.header.chunk_count,
        uploaded_chunks: send.uploaded.len() as u32,
        size_bytes: send.size_bytes,
        recipient_devices: send.recipient_devices,
        state: state.into(),
        error,
    }
}

/// A link this device made, to show it again. The server knows neither name nor key.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct KeptLink {
    id: String,
    name: String,
    url: String,
}

const KEPT_LINKS: &str = "links-made";
const MOST_KEPT_LINKS: usize = 200;

/// Sealed with the device's key, since a link opens its file for anyone.
fn kept_links(engine: &ShareEngine, me: &LocalDevice) -> Result<Vec<KeptLink>, SharelyError> {
    let open = |text: String| {
        let sealed = login::unhex(&text)?;
        let plain = crypto::login::open(&me.keys.storage_key(), KEPT_LINKS.as_bytes(), &sealed)?;
        serde_json::from_slice(&plain).ok()
    };
    let stored = engine.setting(KEPT_LINKS).map_err(operation_error)?;
    Ok(stored.and_then(open).unwrap_or_default())
}

fn keep_links(
    engine: &ShareEngine,
    me: &LocalDevice,
    links: &[KeptLink],
) -> Result<(), SharelyError> {
    let plain = Zeroizing::new(serde_json::to_vec(links).map_err(operation_error)?);
    let mut nonce = [0u8; crypto::login::NONCE_LEN];
    nonce.copy_from_slice(&crypto::random_key()[..crypto::login::NONCE_LEN]);
    let key = me.keys.storage_key();
    let sealed = crypto::login::seal(&key, KEPT_LINKS.as_bytes(), &nonce, &plain);
    engine
        .set_setting(KEPT_LINKS, &hex(&sealed))
        .map_err(operation_error)
}

fn share_link_info(link: sharely_net::LinkInfo, kept: Option<KeptLink>) -> ShareLinkInfo {
    let (name, url) = kept.map(|one| (one.name, one.url)).unzip();
    ShareLinkInfo {
        link_id: link.link_id.to_vec(),
        url,
        name,
        size_bytes: link.size_bytes,
        chunk_count: link.chunk_count,
        expires_at: link.expires_at,
        download_count: link.download_count,
        max_downloads: link.max_downloads,
    }
}

/// An error from the engine, keeping a network failure inside it recognizable.
fn engine_error(error: anyhow::Error) -> SharelyError {
    match error
        .chain()
        .find_map(|cause| cause.downcast_ref::<sharely_net::NetError>())
    {
        Some(sharely_net::NetError::Transport(_)) => SharelyError::Network(format!("{error:#}")),
        Some(sharely_net::NetError::Api { status, message }) => {
            match usage::limit_explanation(*status, message) {
                Some(explanation) => SharelyError::LimitReached(explanation),
                None => SharelyError::Operation(format!("{error:#}")),
            }
        }
        _ => SharelyError::Operation(format!("{error:#}")),
    }
}

const LEFT_DELETED: &str = "deleted";
const LEFT_REMOVED: &str = "removed";

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn network_error(error: sharely_net::NetError) -> SharelyError {
    match &error {
        sharely_net::NetError::Transport(_) => SharelyError::Network(error.to_string()),
        sharely_net::NetError::Api { status, message } => {
            match usage::limit_explanation(*status, message) {
                Some(explanation) => SharelyError::LimitReached(explanation),
                None => SharelyError::Operation(error.to_string()),
            }
        }
        _ => SharelyError::Operation(error.to_string()),
    }
}

/// A receive's error: `Cancelled` if it was cancelled, otherwise as
/// `engine_error`.
fn transfer_error(error: anyhow::Error) -> SharelyError {
    if sharely_core::watch::is_cancelled(&error) {
        SharelyError::Cancelled(sharely_core::Cancelled.to_string())
    } else {
        engine_error(error)
    }
}

fn operation_error(error: impl std::fmt::Display) -> SharelyError {
    SharelyError::Operation(error.to_string())
}

/// Kept files: the server's chunk limits, less the cipher's overhead.
const MAX_KEPT_CHUNK_BYTES: usize = 16 * 1024 * 1024 - 64;
const MAX_KEPT_CHUNKS: u32 = 1_000_000;

/// The longest push token the server stores.
const MAX_PUSH_TOKEN_BYTES: usize = 4096;
const MIN_PRESENCE_TTL_SECS: u32 = 30;
const MAX_PRESENCE_TTL_SECS: u32 = 3600;
const MAX_PRESENCE_ENDPOINTS: usize = 16;

fn device_id_arg(device_id: Vec<u8>) -> Result<[u8; 16], SharelyError> {
    device_id
        .try_into()
        .map_err(|_| SharelyError::Operation("device id must be exactly 16 bytes".into()))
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
        let other = SharelyClient::new(
            directory
                .join("other.sqlite")
                .to_string_lossy()
                .into_owned(),
        )
        .unwrap();
        let contact = client
            .add_contact("Mum".into(), other.device_info().public_key, true)
            .unwrap();

        // Devices that are nobody's cannot be members.
        assert!(
            client
                .create_recipient_group("Family".into(), vec![vec![1u8; 16]])
                .is_err()
        );
        let group = client
            .create_recipient_group("Family".into(), vec![other.device_info().device_id])
            .unwrap();
        assert_eq!(group.name, "Family");
        assert_eq!(group.contact_ids, vec![contact.contact_id.clone()]);
        assert_eq!(group.device_ids, vec![other.device_info().device_id]);

        let groups = client.list_recipient_groups().unwrap();
        assert_eq!(groups.len(), 1);
        assert!(client.delete_recipient_group(group.group_id).unwrap());
        assert!(client.list_recipient_groups().unwrap().is_empty());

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
        // Saved under the sender's file name once complete.
        let output = output_directory.join("source.bin");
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
            let (summary, _) = receive_file_from_server(
                &client.engine,
                &client.device,
                receiver_directory,
                &server,
                |_| Ok(TrustPolicy::FirstUse),
                &Watch::default(),
                |_| Ok(true),
            )
            .unwrap();
            (receiver_output, summary, client.device_info().fingerprint)
        });

        let sender = SharelyClient::new(sender_database.to_string_lossy().into_owned()).unwrap();
        let summary = {
            let engine = sender.engine.lock().unwrap();
            send_file(
                &engine,
                &sender.device,
                &source,
                8,
                [11; 16],
                &address,
                &TrustPolicy::FirstUse,
                &Watch::default(),
            )
            .unwrap()
            .0
        };
        let (received_path, received, receiver_fingerprint) = receiver.join().unwrap();

        assert_eq!(summary.chunk_count, 4);
        // Each side sees the other's fingerprint, which users compare on screen.
        assert_eq!(summary.peer_fingerprint, receiver_fingerprint);
        assert_eq!(received.peer_fingerprint, sender.device_info().fingerprint);
        assert_eq!(received.path, received_path.to_string_lossy());
        assert_eq!(received.file_name, "source.bin");
        assert_eq!(std::fs::read(received_path).unwrap(), payload);
        drop(sender);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_file_nobody_wants_is_refused_before_it_is_sent() {
        let directory = std::env::temp_dir().join(format!("sharely-refuse-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let source = directory.join("plan.txt");
        std::fs::write(&source, vec![7; 1000]).unwrap();
        let client = |name: &str| {
            let database = directory.join(format!("{name}.sqlite"));
            SharelyClient::new(database.to_string_lossy().into_owned()).unwrap()
        };
        let (sender, receiver) = (client("sender"), client("receiver"));
        let output = directory.join("received");
        for wanted in [false, true] {
            let server = TcpTransport::listen("127.0.0.1:0").unwrap();
            let address = server.local_addr().unwrap().to_string();
            std::thread::scope(|scope| {
                let receiving = scope.spawn(|| {
                    receive_file_from_server(
                        &receiver.engine,
                        &receiver.device,
                        output.clone(),
                        &server,
                        |_| Ok(TrustPolicy::FirstUse),
                        &Watch::default(),
                        |offer| {
                            // The client can be used while the user thinks about it.
                            assert!(receiver.engine.try_lock().is_ok());
                            let file = OfferedFile::of(offer);
                            assert_eq!(file.file_name, "plan.txt");
                            assert_eq!(file.device_id, sender.device_info().device_id);
                            assert!(file.size_bytes >= 1000);
                            Ok(wanted)
                        },
                    )
                });
                let sent = sender.send_file(
                    source.to_string_lossy().into_owned(),
                    512,
                    vec![21; 16],
                    address,
                    None,
                );
                let received = receiving.join().unwrap();
                assert_eq!(received.is_ok(), wanted);
                match sent {
                    Ok(_) => assert!(wanted),
                    Err(error) => {
                        assert!(!wanted);
                        assert!(error.to_string().contains("said no"), "{error}");
                    }
                }
                assert_eq!(output.join("plan.txt").exists(), wanted);
            });
        }
        let _ = std::fs::remove_dir_all(&directory);
    }

    /// Records progress, and cancels its watch once `cancel_after` chunks are in.
    struct Recorder {
        seen: Mutex<Vec<TransferProgress>>,
        cancel_after: Option<u32>,
        watch: std::sync::OnceLock<Arc<TransferWatch>>,
    }

    impl TransferListener for Recorder {
        fn progress(&self, progress: TransferProgress) {
            let done = progress.chunks_done;
            self.seen.lock().unwrap().push(progress);
            if self.cancel_after.is_some_and(|after| done >= after)
                && let Some(watch) = self.watch.get()
            {
                watch.cancel();
            }
        }
    }

    fn recorder(cancel_after: Option<u32>) -> (Arc<Recorder>, Arc<TransferWatch>) {
        let recorder = Arc::new(Recorder {
            seen: Mutex::default(),
            cancel_after,
            watch: std::sync::OnceLock::new(),
        });
        let watch = TransferWatch::new(Some(recorder.clone()));
        recorder.watch.set(watch.clone()).ok().unwrap();
        (recorder, watch)
    }

    /// Send `payload` in 8-byte chunks to a receiver reporting to `watch`, and
    /// return the receiver's result.
    fn watched_transfer(
        directory: &Path,
        payload: &[u8],
        watch: Arc<TransferWatch>,
    ) -> Result<ShareSummary, SharelyError> {
        transfer_watched_at_both_ends(directory, payload, watch, TransferWatch::new(None)).1
    }

    /// The same, with what became of the send and of the receive.
    fn transfer_watched_at_both_ends(
        directory: &Path,
        payload: &[u8],
        watch: Arc<TransferWatch>,
        sending: Arc<TransferWatch>,
    ) -> (
        Result<ShareSummary, SharelyError>,
        Result<ShareSummary, SharelyError>,
    ) {
        std::fs::create_dir_all(directory).unwrap();
        let source = directory.join("source.bin");
        std::fs::write(&source, payload).unwrap();
        let server = TcpTransport::listen("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap().to_string();
        let receiver_database = directory.join("receiver.sqlite");
        let output_directory = directory.join("received");
        let receiver = std::thread::spawn(move || {
            let client =
                SharelyClient::new(receiver_database.to_string_lossy().into_owned()).unwrap();
            receive_file_from_server(
                &client.engine,
                &client.device,
                output_directory,
                &server,
                |_| Ok(TrustPolicy::FirstUse),
                &watch.watch,
                |_| Ok(true),
            )
            .map(|(summary, _)| summary)
            .map_err(transfer_error)
        });
        let sender = SharelyClient::new(
            directory
                .join("sender.sqlite")
                .to_string_lossy()
                .into_owned(),
        )
        .unwrap();
        let sent = {
            let engine = sender.engine.lock().unwrap();
            // A cancelled receiver hangs up, so the sender may fail.
            send_file(
                &engine,
                &sender.device,
                &source,
                8,
                [12; 16],
                &address,
                &TrustPolicy::FirstUse,
                &sending.watch,
            )
            .map(|(summary, _)| summary)
            .map_err(transfer_error)
        };
        (sent, receiver.join().unwrap())
    }

    #[test]
    fn a_watched_send_reports_each_chunk() {
        let directory =
            std::env::temp_dir().join(format!("sharely-ffi-sending-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let (recorder, sending) = recorder(None);
        let (sent, received) = transfer_watched_at_both_ends(
            &directory,
            &[7u8; 30],
            TransferWatch::new(None),
            sending,
        );
        assert_eq!(sent.unwrap().chunk_count, 4);
        received.unwrap();
        let seen = recorder.seen.lock().unwrap();
        let done: Vec<u32> = seen.iter().map(|progress| progress.chunks_done).collect();
        assert_eq!(done, vec![0, 1, 2, 3, 4]);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn cancelling_a_send_stops_it_at_both_ends() {
        let directory =
            std::env::temp_dir().join(format!("sharely-ffi-stop-send-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let (recorder, sending) = recorder(Some(2));
        let (sent, received) = transfer_watched_at_both_ends(
            &directory,
            &[9u8; 80],
            TransferWatch::new(None),
            sending,
        );
        assert!(matches!(sent, Err(SharelyError::Cancelled(_))), "{sent:?}");
        assert!(received.is_err());
        assert_eq!(recorder.seen.lock().unwrap().last().unwrap().chunks_done, 2);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_watched_receive_reports_each_chunk() {
        let directory =
            std::env::temp_dir().join(format!("sharely-ffi-progress-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let (recorder, watch) = recorder(None);
        let summary = watched_transfer(&directory, &[7u8; 30], watch).unwrap();
        assert_eq!(summary.chunk_count, 4);
        let seen = recorder.seen.lock().unwrap();
        let done: Vec<u32> = seen.iter().map(|progress| progress.chunks_done).collect();
        assert_eq!(done, vec![0, 1, 2, 3, 4]);
        let last = seen.last().unwrap();
        assert_eq!(
            (last.chunk_count, last.total_bytes, last.fraction),
            (4, 32, 1.0)
        );
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn cancelling_mid_transfer_stops_the_receive_and_keeps_its_chunks() {
        let directory =
            std::env::temp_dir().join(format!("sharely-ffi-cancel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let (recorder, watch) = recorder(Some(2));
        let error = watched_transfer(&directory, &[9u8; 80], watch.clone()).unwrap_err();
        assert!(matches!(error, SharelyError::Cancelled(_)), "{error:?}");
        assert!(watch.is_cancelled());
        let done = recorder.seen.lock().unwrap().last().unwrap().chunks_done;
        assert!((2..10).contains(&done), "{done}");
        // The partial file stays under the share's own name for the next attempt.
        let partial = std::fs::read_dir(directory.join("received"))
            .unwrap()
            .filter_map(Result::ok)
            .any(|entry| entry.file_name().to_string_lossy().starts_with("share-"));
        assert!(partial);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn cancelling_stops_a_receive_waiting_for_a_sender() {
        let directory =
            std::env::temp_dir().join(format!("sharely-ffi-cancel-wait-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let client =
            SharelyClient::new(directory.join("r.sqlite").to_string_lossy().into_owned()).unwrap();
        let watch = TransferWatch::new(None);
        let canceller = watch.clone();
        let cancelling = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            canceller.cancel();
        });
        let started = std::time::Instant::now();
        let server = TcpTransport::listen("127.0.0.1:0").unwrap();
        let client = Arc::new(client);
        let other = client.clone();
        let others = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(50));
            // The wait does not keep the app from its other work.
            other.list_contacts().unwrap();
            assert!(started.elapsed() < std::time::Duration::from_millis(190));
        });
        let error = {
            receive_file_from_server(
                &client.engine,
                &client.device,
                directory.join("received"),
                &server,
                |_| Ok(TrustPolicy::FirstUse),
                &watch.watch,
                |_| Ok(true),
            )
            .map_err(transfer_error)
            .unwrap_err()
        };
        assert!(matches!(error, SharelyError::Cancelled(_)), "{error:?}");
        assert!(started.elapsed() < std::time::Duration::from_secs(3));
        cancelling.join().unwrap();
        others.join().unwrap();
        drop(client);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn discovery_names_only_known_devices_that_answered_this_challenge() {
        use crypto::keys::{DeviceKeys, SignContext};
        let laptop = DeviceKeys::generate();
        let stranger = DeviceKeys::generate();
        let known = vec![NearbyDevice {
            signing: laptop.public().signing,
            name: "laptop".into(),
            contact_id: None,
        }];
        let challenge = [4u8; 16];
        let answer = |keys: &DeviceKeys, challenge: &[u8; 16], port: u16| transport::LanPeer {
            device_id: [9; 16],
            address: format!("192.168.1.20:{port}").parse().unwrap(),
            presence: Some(keys.sign(
                SignContext::LanPresence,
                &lan_presence_message(challenge, &[9; 16], port),
            )),
            name: None,
        };
        let found = recognise(&challenge, &answer(&laptop, &challenge, 4000), &known);
        assert_eq!(found.map(|device| device.name.as_str()), Some("laptop"));
        // A stranger's answer, a replayed answer to an older challenge, an answer
        // moved to another port, and no answer at all are not named.
        assert!(recognise(&challenge, &answer(&stranger, &challenge, 4000), &known).is_none());
        assert!(recognise(&challenge, &answer(&laptop, &[3; 16], 4000), &known).is_none());
        let mut moved = answer(&laptop, &challenge, 4000);
        moved.address.set_port(4001);
        assert!(recognise(&challenge, &moved, &known).is_none());
        moved.presence = None;
        assert!(recognise(&challenge, &moved, &known).is_none());
        // A signature for another purpose does not pass as presence.
        let mut other = answer(&laptop, &challenge, 4000);
        other.presence = Some(laptop.sign(
            SignContext::Pairing,
            &lan_presence_message(&challenge, &[9; 16], 4000),
        ));
        assert!(recognise(&challenge, &other, &known).is_none());
    }

    #[test]
    fn nearby_transfers_reach_own_devices_and_contacts_only() {
        use crypto::chain::{append, device_record, genesis, possession_proof, verify_chain};
        let directory =
            std::env::temp_dir().join(format!("sharely-ffi-own-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let source = directory.join("source.bin");
        std::fs::write(&source, b"to my laptop").unwrap();
        let path = |name: &str| directory.join(name).to_string_lossy().into_owned();
        let phone = SharelyClient::new(path("phone.sqlite")).unwrap();
        let laptop = SharelyClient::new(path("laptop.sqlite")).unwrap();
        let stranger = SharelyClient::new(path("stranger.sqlite")).unwrap();

        // One account with the phone and the laptop.
        let mut chain = vec![genesis(&phone.device.keys, "phone", 1).unwrap()];
        let user_id = verify_chain(&chain).unwrap().user_id;
        let record = device_record(&laptop.device.keys, "laptop");
        let possession = possession_proof(&laptop.device.keys, &user_id, &record).unwrap();
        let add = proto::ChainOp::Add {
            device: record,
            possession,
        };
        let entry = append(&chain, &phone.device.keys, add, 2).unwrap();
        chain.push(entry);
        for client in [&phone, &laptop] {
            client
                .engine
                .lock()
                .unwrap()
                .set_own_chain(&client.device.keys, &chain)
                .unwrap();
        }

        // Without an account there is nobody to send to, before any connection.
        assert!(
            stranger
                .send_file_to_own_device(
                    source.to_string_lossy().into_owned(),
                    64,
                    vec![9; 16],
                    "127.0.0.1:9".into(),
                    None,
                )
                .is_err()
        );

        let run = |receiver: &SharelyClient,
                   known_only: bool,
                   sender: &SharelyClient,
                   own: bool,
                   share: u8| {
            let server = TcpTransport::listen("127.0.0.1:0").unwrap();
            let address = server.local_addr().unwrap().to_string();
            std::thread::scope(|scope| {
                let receiving = scope.spawn(|| {
                    let trust = if known_only {
                        receiver
                            .engine
                            .lock()
                            .unwrap()
                            .trust_for_known_devices(&receiver.device)
                            .unwrap()
                    } else {
                        TrustPolicy::FirstUse
                    };
                    receive_file_from_server(
                        &receiver.engine,
                        &receiver.device,
                        directory.join(format!("in-{share}")),
                        &server,
                        |_| Ok(trust.clone()),
                        &Watch::default(),
                        |_| Ok(true),
                    )
                    .map(|(summary, _)| summary)
                });
                let file = source.to_string_lossy().into_owned();
                let sent = if own {
                    sender.send_file_to_own_device(file, 64, vec![share; 16], address, None)
                } else {
                    sender.send_file(file, 64, vec![share; 16], address, None)
                };
                (sent, receiving.join().unwrap())
            })
        };

        // 1. Phone to laptop, both trusting only known devices.
        let (sent, received) = run(&laptop, true, &phone, true, 1);
        sent.unwrap();
        received.unwrap();
        // 2. "To my devices" refuses a device outside the account.
        let (sent, _) = run(&stranger, false, &phone, true, 2);
        assert!(sent.unwrap_err().to_string().contains("not trusted"));
        // 3. Receiving from known devices refuses a stranger...
        let (sent, received) = run(&laptop, true, &stranger, false, 3);
        assert!(sent.is_err() && received.is_err());
        // 4. ...until the stranger is a contact.
        laptop
            .add_contact("Sam".into(), stranger.device_info().public_key, true)
            .unwrap();
        let (sent, received) = run(&laptop, true, &stranger, false, 4);
        sent.unwrap();
        assert_eq!(received.unwrap().peer_contact_name.as_deref(), Some("Sam"));
        // Close the databases first: Windows will not delete open files.
        drop((phone, laptop, stranger));
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn contacts_gate_transfers_and_status_is_tracked_per_recipient() {
        let directory =
            std::env::temp_dir().join(format!("sharely-ffi-contacts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let source = directory.join("source.bin");
        std::fs::write(&source, b"to a contact").unwrap();
        let path = |name: &str| directory.join(name).to_string_lossy().into_owned();
        let alice = SharelyClient::new(path("alice.sqlite")).unwrap();
        let bob = SharelyClient::new(path("bob.sqlite")).unwrap();
        let carol = SharelyClient::new(path("carol.sqlite")).unwrap();

        // Alice adds Bob from his public key; Bob has no contacts yet.
        let bob_contact = alice
            .add_contact("Bob".into(), bob.device_info().public_key, true)
            .unwrap();
        assert_eq!(bob_contact.verification, "fingerprint");
        assert_eq!(
            bob_contact.devices[0].fingerprint,
            bob.device_info().fingerprint
        );
        assert!(alice.add_contact("Bad".into(), vec![1; 63], false).is_err());

        let run = |receiver: &SharelyClient,
                   only_contacts: bool,
                   sender: &SharelyClient,
                   to: Option<Vec<u8>>,
                   share: u8| {
            let server = TcpTransport::listen("127.0.0.1:0").unwrap();
            let address = server.local_addr().unwrap().to_string();
            std::thread::scope(|scope| {
                let receiving = scope.spawn(|| {
                    let trust = {
                        let engine = receiver.engine.lock().unwrap();
                        if only_contacts {
                            engine.trust_for_all_contacts().unwrap()
                        } else {
                            TrustPolicy::FirstUse
                        }
                    };
                    let result = receive_file_from_server(
                        &receiver.engine,
                        &receiver.device,
                        directory.join(format!("in-{share}")),
                        &server,
                        |_| Ok(trust.clone()),
                        &Watch::default(),
                        |_| Ok(true),
                    );
                    result.map(|(summary, peer)| {
                        receiver.remember(peer).unwrap();
                        summary
                    })
                });
                let sent = match to {
                    Some(contact) => sender.send_file_to_contact(
                        source.to_string_lossy().into_owned(),
                        64,
                        vec![share; 16],
                        address,
                        contact,
                        None,
                    ),
                    None => sender.send_file(
                        source.to_string_lossy().into_owned(),
                        64,
                        vec![share; 16],
                        address,
                        None,
                    ),
                };
                (sent, receiving.join().unwrap())
            })
        };

        // 1. Alice sends to contact Bob; Bob accepts anyone and then saves Alice.
        let (sent, received) = run(&bob, false, &alice, Some(bob_contact.contact_id.clone()), 1);
        let sent = sent.unwrap();
        assert_eq!(sent.peer_contact_name.as_deref(), Some("Bob"));
        let received = received.unwrap();
        // Bob knows what the stranger's device calls itself, and that no account vouches.
        let met = bob.people_met(vec![alice.device_info().device_id]).unwrap();
        assert_eq!(met.len(), 1);
        assert_eq!(met[0].name, alice.device.name);
        assert_eq!(met[0].user_id, None);
        assert_eq!(received.peer_contact_name, None);
        let saved = bob
            .save_peer_as_contact(received.peer_device_id.clone(), "Alice".into(), false)
            .unwrap();
        assert_eq!(saved.verification, "first_use");
        assert_eq!(
            bob.verify_contact(saved.contact_id.clone())
                .unwrap()
                .verification,
            "fingerprint"
        );

        let statuses = alice.recipient_statuses(vec![1; 16]).unwrap();
        assert_eq!(statuses.len(), 1);
        assert_eq!(statuses[0].state, "done");
        assert_eq!(statuses[0].contact_name.as_deref(), Some("Bob"));

        // 2. Bob now accepts only contacts: Carol is refused, Alice gets through.
        let (sent, received) = run(&bob, true, &carol, None, 2);
        assert!(sent.is_err() && received.is_err());
        assert!(!directory.join("in-2").exists(), "nothing is left behind");
        let (sent, received) = run(&bob, true, &alice, Some(bob_contact.contact_id.clone()), 3);
        sent.unwrap();
        assert_eq!(
            received.unwrap().peer_contact_name.as_deref(),
            Some("Alice")
        );

        // 3. Sending "to Bob" refuses a device that is not Bob's.
        let (sent, _) = run(
            &carol,
            false,
            &alice,
            Some(bob_contact.contact_id.clone()),
            4,
        );
        assert!(sent.unwrap_err().to_string().contains("not trusted"));

        assert_eq!(alice.list_contacts().unwrap().len(), 1);
        assert!(alice.remove_contact(bob_contact.contact_id).unwrap());
        assert!(alice.list_contacts().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn prepares_a_link_whose_url_decrypts_the_chunks() {
        let directory =
            std::env::temp_dir().join(format!("sharely-ffi-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let source = directory.join("notes.txt");
        std::fs::write(&source, vec![b'x'; 2500]).unwrap();
        let client =
            SharelyClient::new(directory.join("c.sqlite").to_string_lossy().into_owned()).unwrap();
        let source_path = source.to_string_lossy().into_owned();
        let layout = client.link_layout(source_path.clone(), 1000).unwrap();
        assert_eq!(
            (layout.chunk_count, layout.size_bytes, layout.cipher),
            (3, 2548, 1)
        );
        let package = client
            .prepare_link(
                source_path,
                1000,
                vec![7; 16],
                directory.join("chunks").to_string_lossy().into_owned(),
                "https://share.example".into(),
            )
            .unwrap();
        assert_eq!(package.chunk_paths.len(), 3);
        assert!(
            package
                .url
                .starts_with(&format!("https://share.example/l/{}#k=", "07".repeat(16)))
        );
        let parsed = sharely_core::link::parse_link_url(&package.url).unwrap();
        assert_eq!(parsed.file_name, "notes.txt");
        let last = std::fs::read(&package.chunk_paths[2]).unwrap();
        let plain = crypto::decrypt_chunk(&parsed.key, &[7; 16], 2, true, &last).unwrap();
        assert_eq!(plain.as_slice(), vec![b'x'; 500].as_slice());
        assert!(
            client
                .prepare_link(
                    String::new(),
                    1000,
                    vec![1; 15],
                    String::new(),
                    String::new()
                )
                .is_err()
        );
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn clipboard_items_move_between_two_devices_of_one_account() {
        let directory =
            std::env::temp_dir().join(format!("sharely-ffi-clip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let open = |name: &str| {
            SharelyClient::new(directory.join(name).to_string_lossy().into_owned()).unwrap()
        };
        let (laptop, phone) = (open("laptop.sqlite"), open("phone.sqlite"));
        assert!(laptop.own_account().unwrap().is_none());

        let mut chain = vec![crypto::chain::genesis(&laptop.device.keys, "laptop", 1).unwrap()];
        let user_id = crypto::chain::verify_chain(&chain).unwrap().user_id;
        let record = crypto::chain::device_record(&phone.device.keys, "phone");
        let possession =
            crypto::chain::possession_proof(&phone.device.keys, &user_id, &record).unwrap();
        let op = proto::ChainOp::Add {
            device: record,
            possession,
        };
        chain.push(crypto::chain::append(&chain, &laptop.device.keys, op, 2).unwrap());
        let encoded: Vec<Vec<u8>> = chain.iter().map(|e| proto::encode(e).unwrap()).collect();
        for client in [&laptop, &phone] {
            let account = client.set_own_chain(encoded.clone()).unwrap();
            assert_eq!(account.devices.len(), 2);
            assert_eq!(
                account.devices.iter().filter(|d| d.is_this_device).count(),
                1
            );
            client.set_clipboard_sync(true).unwrap();
        }
        assert!(laptop.set_own_chain(vec![vec![1, 2]]).is_err());

        let item = laptop
            .seal_clipboard("text/plain".into(), b"copied".to_vec())
            .unwrap();
        let clip = phone.accept_clipboard(4, item.clone()).unwrap().unwrap();
        assert_eq!(
            (clip.mime.as_str(), clip.data.as_slice()),
            ("text/plain", &b"copied"[..])
        );
        assert_eq!(clip.sender_device_id, laptop.device_info().device_id);
        assert_eq!(phone.clipboard_last_seq().unwrap(), 4);
        assert!(phone.accept_clipboard(4, item).unwrap().is_none());

        // An item from a device the phone does not know asks for a chain refresh.
        let other = open("other.sqlite");
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let mut header = proto::ShareHeader {
            id: [9; 16],
            kind: proto::ShareKind::Clipboard,
            manifest: Vec::new(),
            cipher: proto::CipherId::ChaCha20Poly1305,
            chunk_size: 1,
            chunk_count: 1,
            sender: [0; 16],
            recipients: Vec::new(),
            created_at: now,
            expires_at: now + 600,
            signature: Vec::new(),
        };
        sharely_core::envelope::seal_header(
            &mut header,
            &other.device.keys,
            &[phone.device.keys.public()],
            &[0; 32],
        )
        .unwrap();
        let forged = proto::encode(&proto::ClipboardItem {
            header,
            ciphertext: vec![0; 17],
        })
        .unwrap();
        assert!(matches!(
            phone.accept_clipboard(5, forged),
            Err(SharelyError::StaleAccountChain(_))
        ));
        assert_eq!(phone.clipboard_last_seq().unwrap(), 4);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn notes_and_folders_sync_between_two_devices() {
        let directory =
            std::env::temp_dir().join(format!("sharely-ffi-docs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let open = |name: &str| {
            SharelyClient::new(directory.join(name).to_string_lossy().into_owned()).unwrap()
        };
        let (laptop, phone) = (open("laptop.sqlite"), open("phone.sqlite"));
        assert!(laptop.create_note("x".into()).is_err(), "needs an account");
        let mut chain = vec![crypto::chain::genesis(&laptop.device.keys, "laptop", 1).unwrap()];
        let user_id = crypto::chain::verify_chain(&chain).unwrap().user_id;
        let record = crypto::chain::device_record(&phone.device.keys, "phone");
        let possession =
            crypto::chain::possession_proof(&phone.device.keys, &user_id, &record).unwrap();
        let op = proto::ChainOp::Add {
            device: record,
            possession,
        };
        chain.push(crypto::chain::append(&chain, &laptop.device.keys, op, 2).unwrap());
        let encoded: Vec<Vec<u8>> = chain.iter().map(|e| proto::encode(e).unwrap()).collect();
        laptop.set_own_chain(encoded.clone()).unwrap();
        phone.set_own_chain(encoded).unwrap();

        let note = laptop.create_note("Groceries".into()).unwrap();
        laptop.set_note_text(note.clone(), "milk".into()).unwrap();
        laptop
            .splice_note(note.clone(), 4, 0, ", eggs".into())
            .unwrap();
        let folder = laptop.create_folder("Photos".into()).unwrap();
        let file = FolderFile {
            path: "a/b.jpg".into(),
            size: 3,
            content_hash: vec![1; 32],
            share_id: Some(vec![2; 16]),
            modified: 5,
            kept_on_server: false,
        };
        laptop
            .put_folder_files(folder.clone(), vec![file.clone()])
            .unwrap();
        assert!(
            laptop
                .put_folder_files(
                    folder.clone(),
                    vec![FolderFile {
                        content_hash: vec![1],
                        ..file.clone()
                    }]
                )
                .is_err()
        );

        // The app's upload and download loop, with the server's numbering.
        let mut seq = 0;
        for op in laptop.pending_sync_ops().unwrap() {
            seq += 1;
            let result = phone.accept_sync_op(op.doc_id, seq, op.item).unwrap();
            assert_eq!(result, SyncOpResult::Applied);
            assert!(laptop.mark_sync_op_posted(op.id).unwrap());
        }
        assert!(laptop.pending_sync_ops().unwrap().is_empty());
        assert_eq!(phone.note_text(note.clone()).unwrap(), "milk, eggs");
        assert_eq!(phone.folder_files(folder.clone()).unwrap(), vec![file]);
        let documents = phone.list_documents().unwrap();
        assert_eq!(documents.len(), 2);
        assert!(
            documents
                .iter()
                .any(|d| d.kind == DocumentKind::Folder && d.title == "Photos")
        );
        assert_eq!(phone.document_last_seq(folder.clone()).unwrap(), seq);
        assert_eq!(
            phone
                .remove_folder_files(folder.clone(), vec!["a/b.jpg".into(), "zz".into()])
                .unwrap(),
            1
        );
        phone
            .rename_document(note.clone(), "Shopping".into())
            .unwrap();
        phone.compact_document(note.clone()).unwrap();
        assert_eq!(phone.pending_sync_ops().unwrap().len(), 3);
        phone.set_sync_cursor(42).unwrap();
        assert_eq!(phone.sync_cursor().unwrap(), 42);
        phone.delete_document(note.clone()).unwrap();
        assert_eq!(phone.list_documents().unwrap().len(), 1);
        assert!(phone.note_text(vec![1; 3]).is_err());
        let _ = std::fs::remove_dir_all(directory);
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

    /// A keystore whose key is gone, as after restoring a backup on another phone.
    struct LostKeyStore;

    impl KeyStore for LostKeyStore {
        fn seal(&self, _: Vec<u8>) -> Result<Vec<u8>, SharelyError> {
            Err(SharelyError::Operation("no key".into()))
        }

        fn unseal(&self, _: Vec<u8>) -> Result<Vec<u8>, SharelyError> {
            Err(SharelyError::Operation("no key".into()))
        }
    }

    #[test]
    fn an_unsealed_seed_is_sealed_once_a_keystore_is_used() {
        let path =
            std::env::temp_dir().join(format!("sharely-ffi-reseal-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let database = path.to_string_lossy().into_owned();
        let stored = || {
            rusqlite::Connection::open(&path)
                .unwrap()
                .query_row("SELECT sealed_seed FROM identity", [], |row| {
                    row.get::<_, Vec<u8>>(0)
                })
                .unwrap()
        };

        // An install from before the app used a keystore.
        let old = SharelyClient::new(database.clone()).unwrap();
        let device_id = old.device_info().device_id;
        drop(old);
        let unsealed = stored();
        assert_eq!(unsealed.len(), 64);

        // A keystore that cannot seal leaves the database as it was.
        assert!(
            SharelyClient::with_keystore(database.clone(), "x".into(), Arc::new(LostKeyStore))
                .is_err()
        );
        assert_eq!(stored(), unsealed);

        // The first open with a keystore keeps the device and seals the seed.
        let sealed =
            SharelyClient::with_keystore(database.clone(), "x".into(), Arc::new(XorKeyStore))
                .unwrap();
        assert_eq!(sealed.device_info().device_id, device_id);
        drop(sealed);
        let now = stored();
        assert!(now.starts_with(b"sharely-sealed-seed/1\0"));
        assert!(!now.windows(64).any(|window| window == unsealed.as_slice()));

        // From now on it needs the keystore, and a lost key cannot open it.
        assert!(SharelyClient::new(database.clone()).is_err());
        assert!(
            SharelyClient::with_keystore(database.clone(), "x".into(), Arc::new(LostKeyStore))
                .is_err()
        );
        let again =
            SharelyClient::with_keystore(database, "x".into(), Arc::new(XorKeyStore)).unwrap();
        assert_eq!(again.device_info().device_id, device_id);
        drop(again);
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

#[cfg(test)]
mod qr_tests {
    use super::*;

    #[test]
    fn a_join_request_fits_in_a_qr_code() {
        let client = SharelyClient::new(
            std::env::temp_dir()
                .join(format!("sharely-qr-{}.sqlite", std::process::id()))
                .to_string_lossy()
                .into_owned(),
        )
        .unwrap();
        let request = client.join_request(vec![7; 32]).unwrap();
        let code = qr_code(request).unwrap();
        assert_eq!(code.modules.len(), (code.size * code.size) as usize);
        // Small enough to scan from a phone screen.
        assert!(
            code.size <= 77,
            "version {} is too dense",
            (code.size - 17) / 4
        );
        // The three finder patterns: dark corners.
        let at = |x: u32, y: u32| code.modules[(y * code.size + x) as usize];
        let last = code.size - 1;
        assert!(at(0, 0) && at(last, 0) && at(0, last));
        assert!(qr_code(String::new()).is_ok());
        assert!(qr_code("x".repeat(10_000)).is_err());
    }
}
