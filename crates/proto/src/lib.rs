use serde::{Deserialize, Serialize};

pub type ShareId = [u8; 16];
pub type GroupId = [u8; 16];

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
    pub manifest: String,
    pub cipher: CipherId,
    pub chunk_size: u32,
    pub chunk_count: u32,
    pub recipients: Vec<RecipientKey>,
    pub created_at: u64,
    pub expires_at: u64,
    pub signature: Vec<u8>,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireMessage {
    Hello {
        version: u16,
        device_id: [u8; 16],
        capabilities: u64,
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
