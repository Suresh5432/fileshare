//! Pairing a new device, by QR code or by a 6-digit code compared on both screens.
//!
//! QR: the new device shows a `PairingPayload`; scanning it is the authenticated
//! channel, so the existing device can enroll the keys it contains directly.
//!
//! 6-digit code (no camera): a commit-then-reveal exchange. The initiator commits to
//! its keys and nonce before seeing the responder's, so neither side can steer the
//! code, and an attacker in the middle has one guess in a million per attempt.
//! `PairingMessage` carries the three steps.

use proto::{DeviceRecord, PairingPayload};
use rand_core::{OsRng, RngCore};

pub const PAIRING_VERSION: u16 = 1;
const QR_PREFIX: &str = "sharely-pair:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairingError {
    Malformed,
    UnsupportedVersion,
    DeviceIdMismatch,
    CommitmentMismatch,
}

impl std::fmt::Display for PairingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "pairing failed: {self:?}")
    }
}

impl std::error::Error for PairingError {}

pub fn random_nonce() -> [u8; 32] {
    let mut nonce = [0u8; 32];
    OsRng.fill_bytes(&mut nonce);
    nonce
}

fn check_device(device: &DeviceRecord) -> Result<(), PairingError> {
    let derived = crate::keys::DevicePublicKeys {
        signing: device.signing_public,
        encryption: device.encryption_public,
    }
    .device_id();
    if derived == device.device_id {
        Ok(())
    } else {
        Err(PairingError::DeviceIdMismatch)
    }
}

/// Text to render as a QR code on the new device.
pub fn qr_payload(device: DeviceRecord) -> Result<String, PairingError> {
    let payload = PairingPayload {
        version: PAIRING_VERSION,
        device,
        nonce: random_nonce(),
    };
    let bytes = proto::encode(&payload).map_err(|_| PairingError::Malformed)?;
    Ok(format!("{QR_PREFIX}{}", hex_encode(&bytes)))
}

/// Parse and check a scanned QR code.
pub fn parse_qr_payload(text: &str) -> Result<PairingPayload, PairingError> {
    let hex = text
        .trim()
        .strip_prefix(QR_PREFIX)
        .ok_or(PairingError::Malformed)?;
    let bytes = hex_decode(hex).ok_or(PairingError::Malformed)?;
    let payload: PairingPayload = proto::decode(&bytes).map_err(|_| PairingError::Malformed)?;
    if payload.version != PAIRING_VERSION {
        return Err(PairingError::UnsupportedVersion);
    }
    check_device(&payload.device)?;
    Ok(payload)
}

/// Commitment the initiator sends first.
pub fn commitment(device: &DeviceRecord, nonce: &[u8; 32]) -> Result<[u8; 32], PairingError> {
    let bytes = proto::encode(device).map_err(|_| PairingError::Malformed)?;
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"sharely/v1/pairing-commit");
    hasher.update(&bytes);
    hasher.update(nonce);
    Ok(hasher.finalize().into())
}

/// The responder checks the initiator's reveal against the earlier commitment.
pub fn check_reveal(
    commitment_received: &[u8; 32],
    device: &DeviceRecord,
    nonce: &[u8; 32],
) -> Result<(), PairingError> {
    check_device(device)?;
    if commitment(device, nonce)? == *commitment_received {
        Ok(())
    } else {
        Err(PairingError::CommitmentMismatch)
    }
}

/// The 6-digit code both screens show. Both sides pass the same initiator and
/// responder values; any difference in keys or nonces changes the code.
pub fn sas_code(
    initiator: &DeviceRecord,
    initiator_nonce: &[u8; 32],
    responder: &DeviceRecord,
    responder_nonce: &[u8; 32],
) -> Result<String, PairingError> {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"sharely/v1/pairing-sas");
    hasher.update(&proto::encode(initiator).map_err(|_| PairingError::Malformed)?);
    hasher.update(initiator_nonce);
    hasher.update(&proto::encode(responder).map_err(|_| PairingError::Malformed)?);
    hasher.update(responder_nonce);
    let digest = hasher.finalize();
    let mut first = [0u8; 8];
    first.copy_from_slice(&digest.as_bytes()[..8]);
    // 64 bits reduced mod 10^6: the bias is below 2^-44, irrelevant at this size.
    Ok(format!("{:06}", u64::from_be_bytes(first) % 1_000_000))
}

fn hex_encode(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(DIGITS[(byte >> 4) as usize] as char);
        text.push(DIGITS[(byte & 0xf) as usize] as char);
    }
    text
}

fn hex_decode(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::device_record;
    use crate::keys::DeviceKeys;

    #[test]
    fn qr_round_trip() {
        let device = device_record(&DeviceKeys::generate(), "new phone");
        let text = qr_payload(device.clone()).unwrap();
        assert!(text.starts_with(QR_PREFIX));
        assert_eq!(parse_qr_payload(&text).unwrap().device, device);
    }

    #[test]
    fn qr_with_mismatched_device_id_is_rejected() {
        let mut device = device_record(&DeviceKeys::generate(), "phone");
        device.device_id = [7; 16];
        let text = qr_payload(device).unwrap();
        assert_eq!(parse_qr_payload(&text), Err(PairingError::DeviceIdMismatch));
        assert_eq!(
            parse_qr_payload("sharely-pair:zz"),
            Err(PairingError::Malformed)
        );
    }

    #[test]
    fn sas_matches_on_both_sides_and_changes_under_attack() {
        let a = device_record(&DeviceKeys::generate(), "a");
        let b = device_record(&DeviceKeys::generate(), "b");
        let (na, nb) = (random_nonce(), random_nonce());

        let commit = commitment(&a, &na).unwrap();
        check_reveal(&commit, &a, &na).unwrap();
        let code_a = sas_code(&a, &na, &b, &nb).unwrap();
        let code_b = sas_code(&a, &na, &b, &nb).unwrap();
        assert_eq!(code_a, code_b);
        assert_eq!(code_a.len(), 6);

        // A man in the middle substitutes its own keys toward one side.
        let mallory = device_record(&DeviceKeys::generate(), "b");
        assert_ne!(code_a, sas_code(&a, &na, &mallory, &nb).unwrap());
        // Changing the revealed nonce after committing is caught.
        assert_eq!(
            check_reveal(&commit, &a, &random_nonce()),
            Err(PairingError::CommitmentMismatch)
        );
    }
}
