//! Messages between two devices that meet through the server (ADR 0014). Each has a P-256
//! key pair made for the occasion, and the server passes on what it cannot read. Browsers
//! do the same with WebCrypto in `apps/web-link/src/lib/nearby.js`.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use hkdf::Hkdf;
use p256::elliptic_curve::sec1::ToSec1Point;
use p256::{PublicKey, SecretKey};
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::{KeyBytes, random_key};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub struct MeetingKeys {
    secret: SecretKey,
    /// The public key as others are given it: uncompressed, in hex.
    pub open: String,
}

impl MeetingKeys {
    pub fn generate() -> Self {
        // All but one in 2^32 of the random numbers are a valid key.
        let secret = std::iter::repeat_with(|| Zeroizing::new(random_key()))
            .find_map(|bytes| SecretKey::from_slice(bytes.as_slice()).ok())
            .expect("random numbers do not end");
        let open = hex(secret.public_key().to_sec1_point(false).as_bytes());
        Self { secret, open }
    }

    /// The key shared with whoever has `theirs`, or `None` if that is no public key.
    pub fn shared(&self, theirs: &str) -> Option<Zeroizing<KeyBytes>> {
        let bytes = (0..theirs.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(theirs.get(at..at + 2)?, 16).ok())
            .collect::<Option<Vec<u8>>>()?;
        let other = PublicKey::from_sec1_bytes(&bytes).ok()?;
        let secret = p256::ecdh::diffie_hellman(self.secret.to_nonzero_scalar(), other.as_affine());
        let mut both = [self.open.as_str(), theirs];
        both.sort_unstable();
        let info = format!("sharely nearby 1 {}", both.join(" "));
        let mut key = Zeroizing::new([0u8; 32]);
        Hkdf::<Sha256>::new(Some(&[0; 32]), secret.raw_secret_bytes())
            .expand(info.as_bytes(), key.as_mut_slice())
            .ok()?;
        Some(key)
    }
}

/// Bound to who sends it to whom, so it cannot be turned around.
fn direction(from: &str, to: &str) -> String {
    format!("{from}>{to}")
}

/// The nonce, then the sealed message.
pub fn seal(key: &KeyBytes, from: &str, to: &str, message: &[u8]) -> Vec<u8> {
    let nonce: [u8; 12] = random_key()[..12].try_into().expect("12 of 32 bytes");
    let sealed = Aes256Gcm::new(key.into())
        .encrypt(
            &Nonce::from(nonce),
            Payload {
                msg: message,
                aad: direction(from, to).as_bytes(),
            },
        )
        .expect("a message is short");
    [nonce.as_slice(), &sealed].concat()
}

pub fn open(key: &KeyBytes, from: &str, to: &str, body: &[u8]) -> Option<Vec<u8>> {
    let (nonce, sealed) = body.split_at_checked(12)?;
    let nonce: [u8; 12] = nonce.try_into().ok()?;
    Aes256Gcm::new(key.into())
        .decrypt(
            &Nonce::from(nonce),
            Payload {
                msg: sealed,
                aad: direction(from, to).as_bytes(),
            },
        )
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_two_read_a_message_and_only_one_way() {
        let (one, two, three) = (
            MeetingKeys::generate(),
            MeetingKeys::generate(),
            MeetingKeys::generate(),
        );
        assert_eq!(one.open.len(), 130);
        let key = one.shared(&two.open).unwrap();
        assert_eq!(*key, *two.shared(&one.open).unwrap());
        let sealed = seal(&key, "a", "b", b"hello");
        assert_eq!(open(&key, "a", "b", &sealed).unwrap(), b"hello");
        assert!(open(&key, "b", "a", &sealed).is_none());
        let other = three.shared(&one.open).unwrap();
        assert!(open(&other, "a", "b", &sealed).is_none());
        assert!(one.shared("04zz").is_none());
        assert!(open(&key, "a", "b", b"short").is_none());
    }
}
