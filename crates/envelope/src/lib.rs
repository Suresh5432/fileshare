//! Who may read a share and who sent it.
//!
//! The sender wraps the per-share content key to each recipient device's X25519 key
//! (HPKE, bound to the share id) and signs the header and the chunk index with its
//! Ed25519 device key. Receivers sign receipts. Every transfer path goes through
//! these functions; no path ever puts a content key on the wire in the clear.

pub mod base64;
pub mod join;
pub mod manifest;

use anyhow::{Result, anyhow, bail, ensure};
use crypto::KeyBytes;
use crypto::keys::{
    DeviceKeys, DevicePublicKeys, SIGNATURE_LEN, SignContext, WRAPPED_KEY_LEN, wrap_content_key,
};
use proto::{
    ChunkIndex, DeviceId, DeviceRecord, Receipt, ReceiptEvent, RecipientKey, ShareHeader, ShareId,
    SignedReceipt,
};
use zeroize::Zeroizing;

/// Which peer a transfer may talk to.
#[derive(Debug, Clone)]
pub enum TrustPolicy {
    /// Only these devices (own devices from the verified chain, or contacts).
    Known(Vec<DevicePublicKeys>),
    /// Accept whoever identifies itself, and report its fingerprint so the user can
    /// compare it. Protects against passive eavesdroppers, not an active attacker on
    /// the path; pairing or contacts turn this into `Known`.
    FirstUse,
}

impl TrustPolicy {
    pub fn check(&self, peer: &DevicePublicKeys) -> Result<()> {
        match self {
            Self::FirstUse => Ok(()),
            Self::Known(devices) => {
                ensure!(devices.contains(peer), "peer device is not trusted");
                Ok(())
            }
        }
    }
}

pub fn public_keys(record: &DeviceRecord) -> Result<DevicePublicKeys> {
    let keys = DevicePublicKeys {
        signing: record.signing_public,
        encryption: record.encryption_public,
    };
    ensure!(
        keys.device_id() == record.device_id,
        "peer device id does not match its keys"
    );
    Ok(keys)
}

/// A short code users can compare across screens to confirm a peer's identity.
pub fn fingerprint(keys: &DevicePublicKeys) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"sharely/v1/fingerprint");
    hasher.update(&keys.signing);
    hasher.update(&keys.encryption);
    let digest = hasher.finalize();
    digest.as_bytes()[..10]
        .chunks(2)
        .map(|pair| format!("{:02x}{:02x}", pair[0], pair[1]))
        .collect::<Vec<_>>()
        .join("-")
}

fn signature_array(bytes: &[u8]) -> Result<[u8; SIGNATURE_LEN]> {
    bytes
        .try_into()
        .map_err(|_| anyhow!("signature has the wrong length"))
}

fn header_signing_bytes(header: &ShareHeader) -> Result<Vec<u8>> {
    let mut unsigned = header.clone();
    unsigned.signature.clear();
    Ok(proto::encode(&unsigned)?)
}

/// Fill in the sender, wrap the content key to every recipient device, and sign.
pub fn seal_header(
    header: &mut ShareHeader,
    sender: &DeviceKeys,
    recipients: &[DevicePublicKeys],
    content_key: &KeyBytes,
) -> Result<()> {
    ensure!(
        !recipients.is_empty(),
        "a share needs at least one recipient"
    );
    header.sender = sender.public().device_id();
    header.recipients = recipients
        .iter()
        .map(|recipient| {
            Ok(RecipientKey {
                device_id: recipient.device_id(),
                wrapped_key: wrap_content_key(&recipient.encryption, content_key, &header.id)?
                    .to_vec(),
            })
        })
        .collect::<Result<_>>()?;
    header.signature = sender
        .sign(SignContext::ShareHeader, &header_signing_bytes(header)?)
        .to_vec();
    Ok(())
}

/// Check the sender's signature and recover the content key wrapped to `me`.
pub fn open_header(
    header: &ShareHeader,
    me: &DeviceKeys,
    sender: &DevicePublicKeys,
) -> Result<Zeroizing<KeyBytes>> {
    ensure!(
        header.sender == sender.device_id(),
        "share was not sent by the connected device"
    );
    sender
        .verify(
            SignContext::ShareHeader,
            &header_signing_bytes(header)?,
            &signature_array(&header.signature)?,
        )
        .map_err(|_| anyhow!("share header signature is invalid"))?;
    let wrapped = wrapped_key_for(header, &me.public().device_id())?;
    me.unwrap_content_key(wrapped, &header.id)
        .map_err(|error| anyhow!("{error}"))
}

pub fn wrapped_key_for<'a>(header: &'a ShareHeader, device_id: &DeviceId) -> Result<&'a [u8]> {
    let wrapped = header
        .recipients
        .iter()
        .find(|recipient| recipient.device_id == *device_id)
        .map(|recipient| recipient.wrapped_key.as_slice())
        .ok_or_else(|| anyhow!("share is not addressed to this device"))?;
    ensure!(
        wrapped.len() == WRAPPED_KEY_LEN,
        "wrapped key has the wrong length"
    );
    Ok(wrapped)
}

fn index_signing_bytes(index: &ChunkIndex) -> Result<Vec<u8>> {
    Ok(proto::encode(&(
        &index.share_id,
        &index.chunk_hashes,
        &index.root_hash,
    ))?)
}

pub fn sign_index(index: &mut ChunkIndex, sender: &DeviceKeys) -> Result<()> {
    index.signature = sender
        .sign(SignContext::ChunkIndex, &index_signing_bytes(index)?)
        .to_vec();
    Ok(())
}

pub fn verify_index(index: &ChunkIndex, sender: &DevicePublicKeys) -> Result<()> {
    sender
        .verify(
            SignContext::ChunkIndex,
            &index_signing_bytes(index)?,
            &signature_array(&index.signature)?,
        )
        .map_err(|_| anyhow!("chunk index signature is invalid"))
}

/// Encoded `SignedReceipt`, the payload of `WireMessage::Receipt`.
pub fn signed_receipt(
    me: &DeviceKeys,
    share_id: ShareId,
    event: ReceiptEvent,
    at: u64,
) -> Result<Vec<u8>> {
    let receipt = Receipt {
        share_id,
        device_id: me.public().device_id(),
        event,
        at,
    };
    let signature = me
        .sign(SignContext::Receipt, &proto::encode(&receipt)?)
        .to_vec();
    Ok(proto::encode(&SignedReceipt { receipt, signature })?)
}

pub fn verify_receipt(
    signed: &[u8],
    share_id: &ShareId,
    recipient: &DevicePublicKeys,
) -> Result<Receipt> {
    let SignedReceipt { receipt, signature } = proto::decode(signed)?;
    if receipt.share_id != *share_id || receipt.device_id != recipient.device_id() {
        bail!("receipt is for another share or device");
    }
    recipient
        .verify(
            SignContext::Receipt,
            &proto::encode(&receipt)?,
            &signature_array(&signature)?,
        )
        .map_err(|_| anyhow!("receipt signature is invalid"))?;
    Ok(receipt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proto::{CipherId, ShareKind};

    fn header() -> ShareHeader {
        ShareHeader {
            id: [1; 16],
            kind: ShareKind::File,
            manifest: "a.txt".into(),
            cipher: CipherId::ChaCha20Poly1305,
            chunk_size: 1024,
            chunk_count: 2,
            sender: [0; 16],
            recipients: Vec::new(),
            created_at: 0,
            expires_at: 0,
            signature: Vec::new(),
        }
    }

    #[test]
    fn only_addressed_recipients_open_a_signed_header() {
        let sender = DeviceKeys::generate();
        let bob = DeviceKeys::generate();
        let bob_laptop = DeviceKeys::generate();
        let eve = DeviceKeys::generate();
        let key = crypto::random_key();
        let mut header = header();
        seal_header(
            &mut header,
            &sender,
            &[bob.public(), bob_laptop.public()],
            &key,
        )
        .unwrap();

        assert!(
            header
                .recipients
                .iter()
                .all(|r| r.wrapped_key != key.to_vec())
        );
        assert_eq!(*open_header(&header, &bob, &sender.public()).unwrap(), key);
        assert_eq!(
            *open_header(&header, &bob_laptop, &sender.public()).unwrap(),
            key
        );
        assert!(open_header(&header, &eve, &sender.public()).is_err());
        // Someone else's keys cannot stand in for the sender.
        assert!(open_header(&header, &bob, &eve.public()).is_err());
    }

    #[test]
    fn tampered_header_is_rejected() {
        let sender = DeviceKeys::generate();
        let bob = DeviceKeys::generate();
        let mut header = header();
        seal_header(&mut header, &sender, &[bob.public()], &crypto::random_key()).unwrap();
        header.manifest = "malware.exe".into();
        assert!(open_header(&header, &bob, &sender.public()).is_err());
    }

    #[test]
    fn index_and_receipt_signatures() {
        let sender = DeviceKeys::generate();
        let bob = DeviceKeys::generate();
        let mut index = ChunkIndex {
            share_id: [1; 16],
            chunk_hashes: vec![[2; 32]],
            root_hash: [3; 32],
            signature: Vec::new(),
        };
        sign_index(&mut index, &sender).unwrap();
        verify_index(&index, &sender.public()).unwrap();
        index.chunk_hashes[0] = [9; 32];
        assert!(verify_index(&index, &sender.public()).is_err());

        let receipt = signed_receipt(&bob, [1; 16], ReceiptEvent::Downloaded, 5).unwrap();
        assert_eq!(
            verify_receipt(&receipt, &[1; 16], &bob.public())
                .unwrap()
                .event,
            ReceiptEvent::Downloaded
        );
        assert!(verify_receipt(&receipt, &[2; 16], &bob.public()).is_err());
        assert!(verify_receipt(&receipt, &[1; 16], &sender.public()).is_err());
    }

    #[test]
    fn trust_policy() {
        let known = DeviceKeys::generate().public();
        let stranger = DeviceKeys::generate().public();
        assert!(TrustPolicy::Known(vec![known]).check(&known).is_ok());
        assert!(TrustPolicy::Known(vec![known]).check(&stranger).is_err());
        assert!(TrustPolicy::FirstUse.check(&stranger).is_ok());
        assert_eq!(fingerprint(&known).len(), 24);
    }
}
