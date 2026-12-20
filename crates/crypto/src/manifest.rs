//! Sealing a share's manifest (its file name and type) to the share's recipients.
//!
//! The manifest is encrypted with ChaCha20-Poly1305 under a key derived from the
//! share's content key, so only devices the content key is wrapped to can read it;
//! a server that stores or relays the header sees ciphertext. The derived key is
//! used for nothing else and once per share, so the nonce is fixed. The share id is
//! the associated data, so a manifest cannot be moved to another share. The sealed
//! form starts with a version byte.

use chacha20poly1305::{
    ChaCha20Poly1305, Key, Nonce,
    aead::{Aead, KeyInit, Payload},
};
use zeroize::Zeroizing;

use crate::KeyBytes;

/// The first byte of a sealed manifest.
pub const MANIFEST_VERSION: u8 = 1;
/// Plaintext manifests longer than this are refused.
pub const MAX_MANIFEST_BYTES: usize = 4096;

const CONTEXT: &str = "Sharely 2026-12 share manifest v1";

fn manifest_cipher(content_key: &KeyBytes) -> ChaCha20Poly1305 {
    let key = Zeroizing::new(blake3::derive_key(CONTEXT, content_key));
    ChaCha20Poly1305::new(&Key::from(*key))
}

/// Encrypt `plaintext` for whoever holds `content_key`.
pub fn seal_manifest(
    content_key: &KeyBytes,
    share_id: &[u8; 16],
    plaintext: &[u8],
) -> Result<Vec<u8>, String> {
    if plaintext.len() > MAX_MANIFEST_BYTES {
        return Err("manifest is too long".into());
    }
    let ciphertext = manifest_cipher(content_key)
        .encrypt(
            &Nonce::default(),
            Payload {
                msg: plaintext,
                aad: share_id,
            },
        )
        .map_err(|error| error.to_string())?;
    let mut sealed = Vec::with_capacity(1 + ciphertext.len());
    sealed.push(MANIFEST_VERSION);
    sealed.extend_from_slice(&ciphertext);
    Ok(sealed)
}

/// Decrypt a manifest sealed by `seal_manifest` for the same share.
pub fn open_manifest(
    content_key: &KeyBytes,
    share_id: &[u8; 16],
    sealed: &[u8],
) -> Result<Zeroizing<Vec<u8>>, String> {
    let Some((&MANIFEST_VERSION, ciphertext)) = sealed.split_first() else {
        return Err("unknown manifest version".into());
    };
    if ciphertext.len() > MAX_MANIFEST_BYTES + 16 {
        return Err("manifest is too long".into());
    }
    manifest_cipher(content_key)
        .decrypt(
            &Nonce::default(),
            Payload {
                msg: ciphertext,
                aad: share_id,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| "manifest does not open with this share's key".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random_key;

    #[test]
    fn a_manifest_opens_only_with_its_key_and_share() {
        let key = random_key();
        let id = [7u8; 16];
        let sealed = seal_manifest(&key, &id, b"holiday.jpg").unwrap();
        assert_eq!(sealed[0], MANIFEST_VERSION);
        assert!(
            !sealed.windows(7).any(|window| window == b"holiday"),
            "the name is not readable in the sealed form"
        );
        assert_eq!(
            open_manifest(&key, &id, &sealed).unwrap().as_slice(),
            b"holiday.jpg"
        );

        assert!(
            open_manifest(&random_key(), &id, &sealed).is_err(),
            "other key"
        );
        assert!(
            open_manifest(&key, &[8u8; 16], &sealed).is_err(),
            "other share"
        );
        let mut tampered = sealed.clone();
        *tampered.last_mut().unwrap() ^= 1;
        assert!(open_manifest(&key, &id, &tampered).is_err(), "tampered");
        let mut versioned = sealed;
        versioned[0] = 2;
        assert!(
            open_manifest(&key, &id, &versioned).is_err(),
            "unknown version"
        );
        assert!(open_manifest(&key, &id, &[]).is_err(), "empty");
    }

    #[test]
    fn the_manifest_key_is_not_the_content_key() {
        // A manifest sealed directly under the content key must not open: the
        // derived key keeps the manifest and chunk ciphertexts apart.
        let key = random_key();
        let id = [1u8; 16];
        let direct = ChaCha20Poly1305::new(&Key::from(key))
            .encrypt(
                &Nonce::default(),
                Payload {
                    msg: b"x",
                    aad: &id,
                },
            )
            .unwrap();
        let mut sealed = vec![MANIFEST_VERSION];
        sealed.extend_from_slice(&direct);
        assert!(open_manifest(&key, &id, &sealed).is_err());
    }

    #[test]
    fn oversized_manifests_are_refused() {
        let key = random_key();
        assert!(seal_manifest(&key, &[0; 16], &vec![b'a'; MAX_MANIFEST_BYTES + 1]).is_err());
        assert!(seal_manifest(&key, &[0; 16], &vec![b'a'; MAX_MANIFEST_BYTES]).is_ok());
    }
}
