use serde::{Deserialize, Serialize};

pub type ShareId = [u8; 16];
pub type GroupId = [u8; 16];
pub type DeviceId = [u8; 16];
/// BLAKE3 of the account's genesis chain entry (ADR 0005).
pub type UserId = [u8; 32];

/// A device's public identity as it appears in its account's device chain.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DeviceRecord {
    pub device_id: DeviceId,
    pub signing_public: [u8; 32],
    pub encryption_public: [u8; 32],
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChainOp {
    /// First entry of an account, signed by the device it introduces.
    Genesis {
        device: DeviceRecord,
    },
    /// Adds a device. `possession` is the new device's own signature over the
    /// account and its record, proving it holds the private keys being enrolled.
    Add {
        device: DeviceRecord,
        possession: Vec<u8>,
    },
    Revoke {
        device_id: DeviceId,
    },
}

/// One signed link of an account's device chain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChainEntry {
    pub seq: u64,
    /// BLAKE3 of the previous entry's encoding; all zero for the genesis entry.
    pub prev_hash: [u8; 32],
    pub op: ChainOp,
    pub signer: DeviceId,
    pub created_at: u64,
    pub signature: Vec<u8>,
}

/// What a new device shows as a QR code so an existing device can enroll it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingPayload {
    pub version: u16,
    pub device: DeviceRecord,
    pub nonce: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entitlement {
    pub plan_id: String,
    pub mailbox_share_bytes: u64,
    pub mailbox_quota_bytes: u64,
    pub share_expiry_days: u32,
    pub recipients_per_share: u32,
    pub active_share_links: Option<u32>,
    pub link_share_bytes: u64,
    pub valid_until: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecipientGroup {
    pub id: GroupId,
    pub name: String,
    /// Saved contacts in the group. Sending reaches each one's current devices, so
    /// a device a contact adds later is included.
    #[serde(default)]
    pub contact_ids: Vec<[u8; 16]>,
    /// Devices in the group that belong to no contact (this account's own).
    pub device_ids: Vec<[u8; 16]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CipherId {
    ChaCha20Poly1305,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShareKind {
    Text,
    File,
    /// One clipboard item between a user's own devices. Appended last, so existing
    /// encodings keep their meaning.
    Clipboard,
    /// A change batch or snapshot of a synced document (automerge bytes).
    SyncOp {
        doc: DocId,
    },
}

/// A synced document's id, random per document.
pub type DocId = [u8; 16];

/// A synced-document change batch or snapshot as it travels; same shape as a
/// clipboard item (one encrypted chunk holding automerge bytes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncOpItem {
    pub header: ShareHeader,
    pub ciphertext: Vec<u8>,
}

/// A clipboard item as it travels: a signed header (kind `Clipboard`, one chunk,
/// key wrapped to each of the user's other devices) and that one encrypted chunk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardItem {
    pub header: ShareHeader,
    pub ciphertext: Vec<u8>,
}

/// The plaintext of a clipboard item's chunk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardPayload {
    pub mime: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShareState {
    Queued,
    Connecting,
    Sending,
    AwaitingReceipt,
    Done,
    Revoked,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecipientKey {
    pub device_id: [u8; 16],
    pub wrapped_key: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareHeader {
    pub id: ShareId,
    pub kind: ShareKind,
    /// A `FileManifest` sealed to the recipients with `crypto::manifest`, so only
    /// they can read the file's name and type; empty for shares that are not
    /// files (clipboard items, documents).
    pub manifest: Vec<u8>,
    pub cipher: CipherId,
    pub chunk_size: u32,
    pub chunk_count: u32,
    /// Device that signed this header.
    pub sender: DeviceId,
    pub recipients: Vec<RecipientKey>,
    pub created_at: u64,
    pub expires_at: u64,
    pub signature: Vec<u8>,
}

/// What a file share's recipients learn about the file, sealed in the header.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileManifest {
    /// The sender's file name, without any directory. Receivers make it safe
    /// before using it.
    pub name: String,
    /// A MIME type guessed from the name, such as `image/jpeg`; a hint only.
    pub media_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChunkIndex {
    pub share_id: ShareId,
    pub chunk_hashes: Vec<[u8; 32]>,
    pub root_hash: [u8; 32],
    pub signature: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bitmap {
    pub words: Vec<u64>,
}

impl Bitmap {
    pub fn new(chunk_count: u32) -> Self {
        let len = chunk_count.div_ceil(64) as usize;
        Self {
            words: vec![0; len],
        }
    }

    pub fn set(&mut self, index: u32) {
        if let Some(word) = self.words.get_mut((index / 64) as usize) {
            *word |= 1u64 << (index % 64);
        }
    }

    pub fn is_set(&self, index: u32) -> bool {
        self.words
            .get((index / 64) as usize)
            .is_some_and(|word| word & (1u64 << (index % 64)) != 0)
    }

    pub fn missing_ranges(&self, chunk_count: u32) -> Vec<(u32, u32)> {
        let mut ranges = Vec::new();
        let mut start = None;
        for index in 0..chunk_count {
            if self.is_set(index) {
                if let Some(first) = start.take() {
                    ranges.push((first, index));
                }
            } else if start.is_none() {
                start = Some(index);
            }
        }
        if let Some(first) = start {
            ranges.push((first, chunk_count));
        }
        ranges
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReceiptEvent {
    Delivered,
    Downloaded,
    Declined,
}

/// A short message from one device to another through the server's signal queue,
/// for example to set up a direct connection. Signed by the sender, so the server
/// can neither forge one nor change it; it is not encrypted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signal {
    pub sender: DeviceId,
    pub recipient: DeviceId,
    pub kind: String,
    pub body: Vec<u8>,
    pub sent_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedSignal {
    pub signal: Signal,
    pub signature: Vec<u8>,
}

/// A recipient device's statement about a share. Signed, so status stays correct
/// for transfers the server never carried (spec section 7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub share_id: ShareId,
    pub device_id: DeviceId,
    pub event: ReceiptEvent,
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedReceipt {
    pub receipt: Receipt,
    pub signature: Vec<u8>,
}

/// Messages for pairing two nearby devices without a camera, by comparing a
/// 6-digit code (commit, then reveal, so neither side can choose the code).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PairingMessage {
    Commit {
        commitment: [u8; 32],
    },
    Respond {
        device: DeviceRecord,
        nonce: [u8; 32],
    },
    Reveal {
        device: DeviceRecord,
        nonce: [u8; 32],
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireMessage {
    Hello {
        version: u16,
        device_id: [u8; 16],
        capabilities: u64,
    },
    /// Each side's device keys, exchanged before an offer so the sender can wrap
    /// the content key to the receiver and the receiver can check the signature.
    Identify {
        device: DeviceRecord,
    },
    Offer {
        header: ShareHeader,
    },
    Accept {
        share_id: ShareId,
        have: Bitmap,
    },
    Decline {
        share_id: ShareId,
        reason: String,
    },
    Want {
        share_id: ShareId,
        ranges: Vec<(u32, u32)>,
    },
    Index {
        index: ChunkIndex,
    },
    Receipt {
        share_id: ShareId,
        signed: Vec<u8>,
    },
    ChunkData {
        share_id: ShareId,
        index: u32,
        ciphertext: Vec<u8>,
    },
    Cancel {
        share_id: ShareId,
        reason: String,
    },
}

pub fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>, postcard::Error> {
    postcard::to_allocvec(value)
}

pub fn decode<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T, postcard::Error> {
    postcard::from_bytes(bytes)
}
