//! Sealing under a key the platform keeps, for key stores that hold a key rather
//! than encrypt by themselves.
//!
//! Sealed form: a version byte, a random 12-byte nonce, then the ciphertext and tag.

use anyhow::{Result, anyhow, ensure};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use rand::Rng;
use zeroize::Zeroizing;

pub type SealKey = Zeroizing<[u8; 32]>;

const VERSION: u8 = 1;
const NONCE_LEN: usize = 12;
/// Authenticated with the ciphertext, so other data under the key is not a seed.
const CONTEXT: &[u8] = b"sharely/v1/device-seed";

pub fn random_key() -> SealKey {
    let mut key = SealKey::default();
    rand::rng().fill_bytes(&mut key[..]);
    key
}

pub fn seal(key: &SealKey, plaintext: &[u8]) -> Result<Vec<u8>> {
    let mut nonce = [0; NONCE_LEN];
    rand::rng().fill_bytes(&mut nonce);
    let ciphertext = cipher(key)
        .encrypt(
            &Nonce::from(nonce),
            Payload {
                msg: plaintext,
                aad: CONTEXT,
            },
        )
        .map_err(|_| anyhow!("could not seal the device key"))?;
    Ok([&[VERSION], &nonce[..], &ciphertext].concat())
}

pub fn unseal(key: &SealKey, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let (nonce, ciphertext) = sealed
        .strip_prefix(&[VERSION])
        .and_then(|rest| rest.split_first_chunk::<NONCE_LEN>())
        .ok_or_else(|| anyhow!("this device's key is stored in an unknown form"))?;
    ensure!(!ciphertext.is_empty(), "this device's key is damaged");
    cipher(key)
        .decrypt(
            &Nonce::from(*nonce),
            Payload {
                msg: ciphertext,
                aad: CONTEXT,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| anyhow!("this device's key was sealed on another computer or is damaged"))
}

fn cipher(key: &SealKey) -> ChaCha20Poly1305 {
    ChaCha20Poly1305::new(&Key::from(**key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_only_what_was_sealed_with_the_same_key() {
        let (key, seed) = (random_key(), [7u8; 64]);
        let sealed = seal(&key, &seed).unwrap();
        assert!(!sealed.windows(16).any(|part| part == &seed[..16]));
        assert_ne!(sealed, seal(&key, &seed).unwrap(), "a fresh nonce");
        assert_eq!(unseal(&key, &sealed).unwrap()[..], seed);

        assert!(unseal(&random_key(), &sealed).is_err());
        for at in [0, 5, sealed.len() - 1] {
            let mut changed = sealed.clone();
            changed[at] ^= 1;
            assert!(unseal(&key, &changed).is_err(), "byte {at}");
        }
        for len in [0, 1, 13, 20] {
            assert!(unseal(&key, &sealed[..len]).is_err(), "{len} bytes");
        }
    }
}
