use chacha20poly1305::{
    ChaCha20Poly1305, Key, Nonce,
    aead::{Aead, KeyInit, Payload},
};
use rand::{TryRng, rngs::SysRng};
use zeroize::Zeroizing;

pub mod chain;
pub mod keys;
pub mod login;
pub mod manifest;
pub mod meeting;
pub mod pairing;

pub const KEY_LEN: usize = 32;
pub const HASH_LEN: usize = 32;

pub type KeyBytes = [u8; KEY_LEN];

pub fn random_key() -> KeyBytes {
    let mut key = [0u8; KEY_LEN];
    SysRng
        .try_fill_bytes(&mut key)
        .expect("operating system RNG failed");
    key
}

pub fn nonce(chunk_index: u32) -> [u8; 12] {
    let mut nonce = [0u8; 12];
    nonce[8..].copy_from_slice(&chunk_index.to_be_bytes());
    nonce
}

pub fn aad(share_id: &[u8; 16], chunk_index: u32, is_last: bool, cipher_id: u16) -> Vec<u8> {
    let mut aad = Vec::with_capacity(16 + 4 + 1 + 2);
    aad.extend_from_slice(share_id);
    aad.extend_from_slice(&chunk_index.to_be_bytes());
    aad.push(u8::from(is_last));
    aad.extend_from_slice(&cipher_id.to_be_bytes());
    aad
}

/// Chunk AEAD. The id is bound into every chunk's associated data and recorded in
/// the share header, so a receiver always decrypts with the cipher the sender used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cipher {
    ChaCha20Poly1305,
    Aes256Gcm,
}

impl Cipher {
    pub const fn id(self) -> u16 {
        match self {
            Self::ChaCha20Poly1305 => 1,
            Self::Aes256Gcm => 2,
        }
    }

    pub fn from_id(id: u16) -> Option<Self> {
        match id {
            1 => Some(Self::ChaCha20Poly1305),
            2 => Some(Self::Aes256Gcm),
            _ => None,
        }
    }

    /// AES-256-GCM where the CPU has AES instructions, ChaCha20-Poly1305 otherwise.
    pub fn preferred() -> Self {
        if has_aes_hardware() {
            Self::Aes256Gcm
        } else {
            Self::ChaCha20Poly1305
        }
    }

    fn seal(
        self,
        key: &KeyBytes,
        nonce: &[u8; 12],
        payload: Payload<'_, '_>,
    ) -> Result<Vec<u8>, String> {
        match self {
            Self::ChaCha20Poly1305 => {
                let key = Key::try_from(key.as_slice()).expect("key has a fixed length");
                let nonce = Nonce::try_from(nonce.as_slice()).expect("nonce has a fixed length");
                ChaCha20Poly1305::new(&key).encrypt(&nonce, payload)
            }
            Self::Aes256Gcm => {
                let key = aes_gcm::Key::<aes_gcm::Aes256Gcm>::try_from(key.as_slice())
                    .expect("key has a fixed length");
                let nonce =
                    aes_gcm::Nonce::try_from(nonce.as_slice()).expect("nonce has a fixed length");
                aes_gcm::Aes256Gcm::new(&key).encrypt(&nonce, payload)
            }
        }
        .map_err(|error| error.to_string())
    }

    fn open(
        self,
        key: &KeyBytes,
        nonce: &[u8; 12],
        payload: Payload<'_, '_>,
    ) -> Result<Vec<u8>, String> {
        match self {
            Self::ChaCha20Poly1305 => {
                let key = Key::try_from(key.as_slice()).expect("key has a fixed length");
                let nonce = Nonce::try_from(nonce.as_slice()).expect("nonce has a fixed length");
                ChaCha20Poly1305::new(&key).decrypt(&nonce, payload)
            }
            Self::Aes256Gcm => {
                let key = aes_gcm::Key::<aes_gcm::Aes256Gcm>::try_from(key.as_slice())
                    .expect("key has a fixed length");
                let nonce =
                    aes_gcm::Nonce::try_from(nonce.as_slice()).expect("nonce has a fixed length");
                aes_gcm::Aes256Gcm::new(&key).decrypt(&nonce, payload)
            }
        }
        .map_err(|error| error.to_string())
    }
}

#[allow(unreachable_code)]
fn has_aes_hardware() -> bool {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        return std::arch::is_x86_feature_detected!("aes")
            && std::arch::is_x86_feature_detected!("pclmulqdq");
    }
    #[cfg(target_arch = "aarch64")]
    {
        return std::arch::is_aarch64_feature_detected!("aes");
    }
    false
}

/// Encrypt one chunk with ChaCha20-Poly1305 (cipher id 1).
pub fn encrypt_chunk(
    key: &KeyBytes,
    share_id: &[u8; 16],
    chunk_index: u32,
    is_last: bool,
    plaintext: &[u8],
) -> Result<(Vec<u8>, [u8; HASH_LEN]), String> {
    encrypt_chunk_with(
        Cipher::ChaCha20Poly1305,
        key,
        share_id,
        chunk_index,
        is_last,
        plaintext,
    )
}

pub fn encrypt_chunk_with(
    cipher: Cipher,
    key: &KeyBytes,
    share_id: &[u8; 16],
    chunk_index: u32,
    is_last: bool,
    plaintext: &[u8],
) -> Result<(Vec<u8>, [u8; HASH_LEN]), String> {
    let aad = aad(share_id, chunk_index, is_last, cipher.id());
    let ciphertext = cipher.seal(
        key,
        &nonce(chunk_index),
        Payload {
            msg: plaintext,
            aad: &aad,
        },
    )?;
    let hash = blake3::hash(&ciphertext).into();
    Ok((ciphertext, hash))
}

/// Decrypt one chunk sealed with ChaCha20-Poly1305 (cipher id 1).
pub fn decrypt_chunk(
    key: &KeyBytes,
    share_id: &[u8; 16],
    chunk_index: u32,
    is_last: bool,
    ciphertext: &[u8],
) -> Result<Zeroizing<Vec<u8>>, String> {
    decrypt_chunk_with(
        Cipher::ChaCha20Poly1305,
        key,
        share_id,
        chunk_index,
        is_last,
        ciphertext,
    )
}

pub fn decrypt_chunk_with(
    cipher: Cipher,
    key: &KeyBytes,
    share_id: &[u8; 16],
    chunk_index: u32,
    is_last: bool,
    ciphertext: &[u8],
) -> Result<Zeroizing<Vec<u8>>, String> {
    let aad = aad(share_id, chunk_index, is_last, cipher.id());
    cipher
        .open(
            key,
            &nonce(chunk_index),
            Payload {
                msg: ciphertext,
                aad: &aad,
            },
        )
        .map(Zeroizing::new)
}

pub fn chunk_hash(ciphertext: &[u8]) -> [u8; 32] {
    blake3::hash(ciphertext).into()
}

pub fn merkle_root(hashes: &[[u8; 32]]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    for hash in hashes {
        hasher.update(hash);
    }
    hasher.finalize().into()
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn wasm_merkle_root(hashes: &[u8]) -> Result<Vec<u8>, wasm_bindgen::JsValue> {
    anyhow_chunk_hashes(hashes)
        .map(|hashes| merkle_root(&hashes).to_vec())
        .map_err(|error| wasm_bindgen::JsValue::from_str(&error))
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn wasm_decrypt_chunk(
    key: &[u8],
    share_id: &[u8],
    chunk_index: u32,
    is_last: bool,
    ciphertext: &[u8],
) -> Result<Vec<u8>, wasm_bindgen::JsValue> {
    let key: KeyBytes = key
        .try_into()
        .map_err(|_| wasm_bindgen::JsValue::from_str("invalid content key length"))?;
    let share_id: [u8; 16] = share_id
        .try_into()
        .map_err(|_| wasm_bindgen::JsValue::from_str("invalid share id length"))?;
    decrypt_chunk(&key, &share_id, chunk_index, is_last, ciphertext)
        .map(|plaintext| plaintext.to_vec())
        .map_err(|error| wasm_bindgen::JsValue::from_str(&error))
}

#[cfg(target_arch = "wasm32")]
fn anyhow_chunk_hashes(hashes: &[u8]) -> Result<Vec<[u8; HASH_LEN]>, String> {
    if hashes.len() % HASH_LEN != 0 {
        return Err("chunk hash list length is invalid".into());
    }
    hashes
        .chunks_exact(HASH_LEN)
        .map(|chunk| {
            chunk
                .try_into()
                .map_err(|_| "invalid chunk hash".to_string())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_round_trip() {
        let key = random_key();
        let share_id = [4u8; 16];
        let (ciphertext, hash) = encrypt_chunk(&key, &share_id, 3, false, b"hello").unwrap();
        let plaintext = decrypt_chunk(&key, &share_id, 3, false, &ciphertext).unwrap();

        assert_eq!(&plaintext[..], b"hello");
        assert_eq!(hash, chunk_hash(&ciphertext));
    }

    #[test]
    fn aes_gcm_round_trip_and_cipher_binding() {
        let key = random_key();
        let share_id = [9u8; 16];
        let (ciphertext, _) =
            encrypt_chunk_with(Cipher::Aes256Gcm, &key, &share_id, 0, true, b"aes").unwrap();
        let plaintext =
            decrypt_chunk_with(Cipher::Aes256Gcm, &key, &share_id, 0, true, &ciphertext).unwrap();
        assert_eq!(&plaintext[..], b"aes");
        // The cipher id is in the AAD, so the wrong cipher or a flipped is_last fails.
        assert!(
            decrypt_chunk_with(
                Cipher::ChaCha20Poly1305,
                &key,
                &share_id,
                0,
                true,
                &ciphertext
            )
            .is_err()
        );
        assert!(
            decrypt_chunk_with(Cipher::Aes256Gcm, &key, &share_id, 0, false, &ciphertext).is_err()
        );
    }

    #[test]
    fn cipher_ids_round_trip() {
        for cipher in [Cipher::ChaCha20Poly1305, Cipher::Aes256Gcm] {
            assert_eq!(Cipher::from_id(cipher.id()), Some(cipher));
        }
        assert_eq!(Cipher::from_id(0), None);
    }

    #[test]
    fn nonce_is_chunk_index() {
        assert_eq!(nonce(1)[8..], [0, 0, 0, 1]);
    }
}
