use chacha20poly1305::{
    ChaCha20Poly1305, Key, Nonce,
    aead::{Aead, KeyInit, Payload},
};
use rand::{TryRng, rngs::SysRng};
use zeroize::Zeroizing;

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

pub fn encrypt_chunk(
    key: &KeyBytes,
    share_id: &[u8; 16],
    chunk_index: u32,
    is_last: bool,
    plaintext: &[u8],
) -> Result<(Vec<u8>, [u8; HASH_LEN]), String> {
    let cipher_key = Key::try_from(key.as_slice()).expect("key has a fixed length");
    let cipher = ChaCha20Poly1305::new(&cipher_key);
    let nonce_bytes = nonce(chunk_index);
    let nonce = Nonce::try_from(nonce_bytes.as_slice()).expect("nonce has a fixed length");
    let aad = aad(share_id, chunk_index, is_last, 1);
    let ciphertext = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: plaintext,
                aad: &aad,
            },
        )
        .map_err(|error| error.to_string())?;
    let hash = blake3::hash(&ciphertext).into();
    Ok((ciphertext, hash))
}

pub fn decrypt_chunk(
    key: &KeyBytes,
    share_id: &[u8; 16],
    chunk_index: u32,
    is_last: bool,
    ciphertext: &[u8],
) -> Result<Zeroizing<Vec<u8>>, String> {
    let cipher_key = Key::try_from(key.as_slice()).expect("key has a fixed length");
    let cipher = ChaCha20Poly1305::new(&cipher_key);
    let nonce_bytes = nonce(chunk_index);
    let nonce = Nonce::try_from(nonce_bytes.as_slice()).expect("nonce has a fixed length");
    let aad = aad(share_id, chunk_index, is_last, 1);
    let plaintext = cipher
        .decrypt(
            &nonce,
            Payload {
                msg: ciphertext,
                aad: &aad,
            },
        )
        .map_err(|error| error.to_string())?;
    Ok(Zeroizing::new(plaintext))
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
    fn nonce_is_chunk_index() {
        assert_eq!(nonce(1)[8..], [0, 0, 0, 1]);
    }
}
