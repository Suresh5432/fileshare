//! The share-link page's cryptography, exported as plain WebAssembly functions so
//! the page can load it with `WebAssembly.instantiate` and no generated glue.
//!
//! Memory protocol: the page calls `alloc` for each input, copies bytes in, calls
//! `decrypt_chunk` / `encrypt_chunk`, then reads `output_len()` bytes at
//! `output_ptr()`. Inputs are freed with `dealloc`. The output buffer is reused by
//! the next call and wiped when replaced.
//!
//! Everything here is the same code the apps use (`crates/crypto`); only the
//! calling convention is new.

use crypto::keys::{DeviceKeys, SignContext, auth_message};
use std::cell::RefCell;

thread_local! {
    static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Errors returned as negative codes.
pub const ERR_ARGUMENT: i32 = -1;
pub const ERR_CIPHER: i32 = -2;
pub const ERR_AUTH: i32 = -3;

/// Generate a browser device seed. Caller must protect it at rest.
#[unsafe(no_mangle)]
pub extern "C" fn generate_seed() -> i32 {
    let keys = DeviceKeys::generate();
    set_output(keys.to_seed().to_vec());
    64
}

/// Return the 16-byte device id for a 64-byte seed.
///
/// # Safety
/// Every pointer argument must be valid for reads of the length passed with it
/// for the duration of the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn device_id(seed_ptr: *const u8, seed_len: usize) -> i32 {
    let seed = unsafe { take(seed_ptr, seed_len) };
    let Ok(keys) = DeviceKeys::from_seed(seed) else {
        return ERR_ARGUMENT;
    };
    set_output(keys.public().device_id().to_vec());
    16
}

/// Sign the server auth challenge (nonce and device id are hex decoded by JS).
///
/// # Safety
/// Every pointer argument must be valid for reads of the length passed with it
/// for the duration of the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sign_auth(
    seed_ptr: *const u8,
    seed_len: usize,
    nonce_ptr: *const u8,
    nonce_len: usize,
    device_ptr: *const u8,
    device_len: usize,
) -> i32 {
    let (seed, nonce, device) = unsafe {
        (
            take(seed_ptr, seed_len),
            take(nonce_ptr, nonce_len),
            take(device_ptr, device_len),
        )
    };
    let (Ok(keys), Ok(nonce), Ok(device)) = (
        DeviceKeys::from_seed(seed),
        <[u8; 32]>::try_from(nonce),
        <[u8; 16]>::try_from(device),
    ) else {
        return ERR_ARGUMENT;
    };
    set_output(
        keys.sign(SignContext::AuthChallenge, &auth_message(&nonce, &device))
            .to_vec(),
    );
    64
}

fn set_output(bytes: Vec<u8>) {
    OUTPUT.with(|output| {
        let mut output = output.borrow_mut();
        output.iter_mut().for_each(|byte| *byte = 0);
        *output = bytes;
    });
}

/// # Safety
/// `ptr` must come from `alloc(len)` and not be used again.
unsafe fn take(ptr: *const u8, len: usize) -> &'static [u8] {
    if len == 0 {
        return &[];
    }
    // SAFETY: the caller passes a buffer from `alloc` of at least `len` bytes.
    unsafe { std::slice::from_raw_parts(ptr, len) }
}

#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    let mut buffer = vec![0u8; len.max(1)];
    let ptr = buffer.as_mut_ptr();
    std::mem::forget(buffer);
    ptr
}

/// # Safety
/// `ptr` and `len` must be exactly what `alloc` returned and was given.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dealloc(ptr: *mut u8, len: usize) {
    // SAFETY: reconstructs the Vec that `alloc` leaked, with the same capacity.
    let mut buffer = unsafe { Vec::from_raw_parts(ptr, len.max(1), len.max(1)) };
    buffer.iter_mut().for_each(|byte| *byte = 0);
}

#[unsafe(no_mangle)]
pub extern "C" fn output_ptr() -> *const u8 {
    OUTPUT.with(|output| output.borrow().as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn output_len() -> usize {
    OUTPUT.with(|output| output.borrow().len())
}

fn run(
    encrypt: bool,
    cipher: u32,
    key: &[u8],
    share_id: &[u8],
    index: u32,
    is_last: bool,
    input: &[u8],
) -> i32 {
    let Some(cipher) = u16::try_from(cipher).ok().and_then(crypto::Cipher::from_id) else {
        return ERR_CIPHER;
    };
    let (Ok(key), Ok(share_id)) = (
        <crypto::KeyBytes>::try_from(key),
        <[u8; 16]>::try_from(share_id),
    ) else {
        return ERR_ARGUMENT;
    };
    let result = if encrypt {
        crypto::encrypt_chunk_with(cipher, &key, &share_id, index, is_last, input)
            .map(|(ciphertext, _)| ciphertext)
    } else {
        crypto::decrypt_chunk_with(cipher, &key, &share_id, index, is_last, input)
            .map(|plaintext| plaintext.to_vec())
    };
    match result {
        Ok(bytes) => {
            let len = bytes.len();
            set_output(bytes);
            i32::try_from(len).unwrap_or(ERR_ARGUMENT)
        }
        Err(_) => {
            set_output(Vec::new());
            ERR_AUTH
        }
    }
}

/// Decrypt one chunk. Returns the plaintext length, or a negative error code;
/// `ERR_AUTH` means the chunk is not genuine for this key, share, index and
/// position (wrong key, tampered, reordered or truncated).
///
/// # Safety
/// Each pointer/length pair must describe a live buffer from `alloc`.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn decrypt_chunk(
    cipher: u32,
    key_ptr: *const u8,
    key_len: usize,
    share_ptr: *const u8,
    share_len: usize,
    index: u32,
    is_last: u32,
    input_ptr: *const u8,
    input_len: usize,
) -> i32 {
    // SAFETY: forwarded from the caller's contract.
    let (key, share, input) = unsafe {
        (
            take(key_ptr, key_len),
            take(share_ptr, share_len),
            take(input_ptr, input_len),
        )
    };
    run(false, cipher, key, share, index, is_last != 0, input)
}

/// Encrypt one chunk; used by the page's self-test and by test vectors.
///
/// # Safety
/// Each pointer/length pair must describe a live buffer from `alloc`.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn encrypt_chunk(
    cipher: u32,
    key_ptr: *const u8,
    key_len: usize,
    share_ptr: *const u8,
    share_len: usize,
    index: u32,
    is_last: u32,
    input_ptr: *const u8,
    input_len: usize,
) -> i32 {
    // SAFETY: forwarded from the caller's contract.
    let (key, share, input) = unsafe {
        (
            take(key_ptr, key_len),
            take(share_ptr, share_len),
            take(input_ptr, input_len),
        )
    };
    run(true, cipher, key, share, index, is_last != 0, input)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output() -> Vec<u8> {
        OUTPUT.with(|output| output.borrow().clone())
    }

    #[test]
    fn round_trip_matches_the_native_crypto() {
        let key = [7u8; 32];
        let share = [9u8; 16];
        let plain = b"link page".to_vec();
        for cipher in [1u32, 2] {
            let len = run(true, cipher, &key, &share, 3, true, &plain);
            assert!(len > 0);
            let ciphertext = output();
            let native = crypto::encrypt_chunk_with(
                crypto::Cipher::from_id(cipher as u16).unwrap(),
                &key,
                &share,
                3,
                true,
                &plain,
            )
            .unwrap()
            .0;
            assert_eq!(ciphertext, native);
            assert_eq!(
                run(false, cipher, &key, &share, 3, true, &ciphertext),
                plain.len() as i32
            );
            assert_eq!(output(), plain);
            // Wrong position, index or key fails authentication.
            assert_eq!(
                run(false, cipher, &key, &share, 3, false, &ciphertext),
                ERR_AUTH
            );
            assert_eq!(
                run(false, cipher, &key, &share, 4, true, &ciphertext),
                ERR_AUTH
            );
            assert_eq!(
                run(false, cipher, &[8; 32], &share, 3, true, &ciphertext),
                ERR_AUTH
            );
        }
        assert_eq!(run(false, 9, &key, &share, 0, true, &[]), ERR_CIPHER);
        assert_eq!(
            run(false, 1, &key[..31], &share, 0, true, &[]),
            ERR_ARGUMENT
        );
    }
}
