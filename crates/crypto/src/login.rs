//! Signing in with a username and password (ADR 0013).
//!
//! The password never leaves the device. It is stretched into two unrelated keys: a
//! proof, which the server checks, and a lock, which seals what the account needs to
//! let a new device in. A recovery code gives a second pair. The server holds the
//! sealed form only, so it cannot use the account; guessing the password against a
//! stolen copy costs one Argon2id run per guess.

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305,
    aead::{Aead, Payload},
};
use zeroize::Zeroizing;

/// 64 MiB and three passes: well above the usual minimum for Argon2id, and about a
/// second in a phone's browser. Changing these changes every key.
const MEMORY_KIB: u32 = 64 * 1024;
const PASSES: u32 = 3;

pub const NONCE_LEN: usize = 24;
pub const SALT_LEN: usize = 16;

/// What a person proves who they are with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Secret {
    /// Chosen by the person, so stretched.
    Password,
    /// Random and at least 128 bits, so only hashed.
    RecoveryCode,
}

/// The two keys of a secret.
pub struct LoginKeys {
    /// Sent to the server, which keeps only its hash.
    pub proof: Zeroizing<[u8; 32]>,
    /// Never sent anywhere.
    pub lock: Zeroizing<[u8; 32]>,
}

/// The keys of `secret`, as the caller normalized it, for the account with this random
/// salt. `None` only if the secret is too long for Argon2 or memory runs out.
pub fn login_keys(salt: &[u8; SALT_LEN], kind: Secret, secret: &[u8]) -> Option<LoginKeys> {
    let mut master = Zeroizing::new([0u8; 32]);
    let (proof, lock) = match kind {
        Secret::Password => {
            let params = Params::new(MEMORY_KIB, PASSES, 1, Some(32)).ok()?;
            Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
                .hash_password_into(secret, salt, &mut *master)
                .ok()?;
            (
                "sharely 2026 login password proof v1",
                "sharely 2026 login password lock v1",
            )
        }
        Secret::RecoveryCode => {
            let key = blake3::derive_key("sharely 2026 login recovery salt v1", salt);
            *master = *blake3::keyed_hash(&key, secret).as_bytes();
            (
                "sharely 2026 login recovery proof v1",
                "sharely 2026 login recovery lock v1",
            )
        }
    };
    Some(LoginKeys {
        proof: Zeroizing::new(blake3::derive_key(proof, &*master)),
        lock: Zeroizing::new(blake3::derive_key(lock, &*master)),
    })
}

/// Seal `plain` under `key`, bound to `purpose`: the nonce, then the ciphertext. The
/// nonce must be random.
pub fn seal(key: &[u8; 32], purpose: &[u8], nonce: &[u8; NONCE_LEN], plain: &[u8]) -> Vec<u8> {
    let sealed = XChaCha20Poly1305::new(key.into())
        .encrypt(
            nonce.into(),
            Payload {
                msg: plain,
                aad: purpose,
            },
        )
        .expect("a login's few bytes always fit");
    [nonce.as_slice(), &sealed].concat()
}

/// Open what `seal` made, or `None` for another key or purpose, or a changed box.
pub fn open(key: &[u8; 32], purpose: &[u8], sealed: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let (nonce, sealed) = sealed.split_first_chunk::<NONCE_LEN>()?;
    XChaCha20Poly1305::new(key.into())
        .decrypt(
            nonce.into(),
            Payload {
                msg: sealed,
                aad: purpose,
            },
        )
        .ok()
        .map(Zeroizing::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_depend_on_the_salt_the_secret_and_its_kind() {
        let keys = |salt: u8, kind, secret: &[u8]| {
            let keys = login_keys(&[salt; SALT_LEN], kind, secret).unwrap();
            (*keys.proof, *keys.lock)
        };
        let ann = keys(1, Secret::Password, b"correct horse");
        assert_eq!(ann, keys(1, Secret::Password, b"correct horse"));
        let others = [
            keys(2, Secret::Password, b"correct horse"),
            keys(1, Secret::Password, b"correct horsf"),
            keys(1, Secret::RecoveryCode, b"correct horse"),
            keys(2, Secret::RecoveryCode, b"correct horse"),
        ];
        assert_ne!(ann.0, ann.1, "the server must not learn the lock");
        for other in others {
            assert!(![other.0, other.1].contains(&ann.0));
            assert!(![other.0, other.1].contains(&ann.1));
        }
    }

    /// Accounts depend on these never changing.
    #[test]
    fn the_password_proof_is_fixed() {
        let keys = login_keys(&[1; SALT_LEN], Secret::Password, b"correct horse").unwrap();
        let hex: String = keys.proof.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex,
            "56f3ace4322da7e84c25bf6d4a665313b00011e182dac58e93ac7d5d3e6ac497"
        );
    }

    #[test]
    fn a_box_opens_only_with_its_key_and_purpose_and_unchanged() {
        let sealed = seal(&[1; 32], b"vault", &[2; NONCE_LEN], b"seed");
        assert_eq!(
            open(&[1; 32], b"vault", &sealed).unwrap().as_slice(),
            b"seed"
        );
        assert!(open(&[3; 32], b"vault", &sealed).is_none());
        assert!(open(&[1; 32], b"key", &sealed).is_none());
        let mut changed = sealed.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(open(&[1; 32], b"vault", &changed).is_none());
        assert!(open(&[1; 32], b"vault", &sealed[..10]).is_none());
    }
}
