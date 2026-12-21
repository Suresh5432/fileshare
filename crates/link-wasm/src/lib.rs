//! The share-link page's cryptography, exported as plain WebAssembly functions so
//! the page can load it with `WebAssembly.instantiate` and no generated glue.
//!
//! Memory protocol: the page calls `alloc` for each input, copies bytes in, calls
//! `decrypt_chunk` / `encrypt_chunk`, then reads `output_len()` bytes at
//! `output_ptr()`. Inputs are freed with `dealloc`. The output buffer is reused by
//! the next call and wiped when replaced.
//!
//! Envelope exports build, seal and open share headers: `seal_header` wraps a
//! content key to recipient devices and signs the header, `open_header` checks the
//! sender's signature and recovers the key wrapped to this device. Both exchange
//! the header as its `proto` encoding.
//!
//! Everything here is the same code the apps use (`crates/crypto`,
//! `crates/envelope`); only the calling convention is new.

use crypto::keys::{DeviceKeys, DevicePublicKeys, SignContext, auth_message};
use proto::{CipherId, ShareHeader, ShareKind};
use std::cell::RefCell;

thread_local! {
    static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Errors returned as negative codes.
pub const ERR_ARGUMENT: i32 = -1;
pub const ERR_CIPHER: i32 = -2;
pub const ERR_AUTH: i32 = -3;
pub const ERR_ENCODING: i32 = -4;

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

/// The 64-byte public identity for a seed: signing key, then encryption key.
/// Recipients of a sealed header are named by these.
///
/// # Safety
/// Every pointer argument must be valid for reads of the length passed with it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn device_public_keys(seed_ptr: *const u8, seed_len: usize) -> i32 {
    let seed = unsafe { take(seed_ptr, seed_len) };
    let Ok(keys) = DeviceKeys::from_seed(seed) else {
        return ERR_ARGUMENT;
    };
    let public = keys.public();
    let mut bytes = public.signing.to_vec();
    bytes.extend_from_slice(&public.encryption);
    set_output(bytes);
    64
}

/// The short fingerprint of a device's public keys (signing, then encryption),
/// as the apps show it for comparing out of band. Returns its length.
///
/// # Safety
/// Every pointer argument must be valid for reads of the length passed with it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fingerprint(
    signing_ptr: *const u8,
    signing_len: usize,
    encryption_ptr: *const u8,
    encryption_len: usize,
) -> i32 {
    let (signing, encryption) = unsafe {
        (
            take(signing_ptr, signing_len),
            take(encryption_ptr, encryption_len),
        )
    };
    let (Ok(signing), Ok(encryption)) = (
        <[u8; 32]>::try_from(signing),
        <[u8; 32]>::try_from(encryption),
    ) else {
        return ERR_ARGUMENT;
    };
    let text = envelope::fingerprint(&DevicePublicKeys {
        signing,
        encryption,
    });
    let len = text.len();
    set_output(text.into_bytes());
    i32::try_from(len).unwrap_or(ERR_ARGUMENT)
}

/// Build and seal a file-share header, returning its encoding: the content key is
/// wrapped to each recipient device and the header is signed by the sender.
/// `recipients` is concatenated 64-byte `signing || encryption` public keys and
/// `manifest` is the header's manifest bytes.
/// Times are Unix seconds. Returns the encoded length or a negative error code.
///
/// # Safety
/// Every pointer argument must be valid for reads of the length passed with it.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn seal_header(
    seed_ptr: *const u8,
    seed_len: usize,
    share_ptr: *const u8,
    share_len: usize,
    manifest_ptr: *const u8,
    manifest_len: usize,
    cipher: u32,
    chunk_size: u32,
    chunk_count: u32,
    created_at: u32,
    expires_at: u32,
    key_ptr: *const u8,
    key_len: usize,
    recipients_ptr: *const u8,
    recipients_len: usize,
) -> i32 {
    let (seed, share, manifest, key, recipients) = unsafe {
        (
            take(seed_ptr, seed_len),
            take(share_ptr, share_len),
            take(manifest_ptr, manifest_len),
            take(key_ptr, key_len),
            take(recipients_ptr, recipients_len),
        )
    };
    let Ok(keys) = DeviceKeys::from_seed(seed) else {
        return ERR_ARGUMENT;
    };
    let (Ok(share_id), Ok(key)) = (<[u8; 16]>::try_from(share), crypto::KeyBytes::try_from(key))
    else {
        return ERR_ARGUMENT;
    };
    if cipher != 1 {
        return ERR_CIPHER;
    }
    if recipients.is_empty() || recipients.len() % 64 != 0 {
        return ERR_ARGUMENT;
    }
    let recipients: Vec<DevicePublicKeys> = recipients
        .as_chunks::<64>()
        .0
        .iter()
        .map(|record| DevicePublicKeys {
            signing: record[..32].try_into().expect("32 of 64 bytes"),
            encryption: record[32..].try_into().expect("32 of 64 bytes"),
        })
        .collect();
    let mut header = ShareHeader {
        id: share_id,
        kind: ShareKind::File,
        manifest: manifest.to_vec(),
        cipher: CipherId::ChaCha20Poly1305,
        chunk_size,
        chunk_count,
        sender: [0; 16],
        recipients: Vec::new(),
        created_at: created_at.into(),
        expires_at: expires_at.into(),
        signature: Vec::new(),
    };
    if envelope::seal_header(&mut header, &keys, &recipients, &key).is_err() {
        return ERR_ARGUMENT;
    }
    match proto::encode(&header) {
        Ok(bytes) => {
            let len = bytes.len();
            set_output(bytes);
            i32::try_from(len).unwrap_or(ERR_ARGUMENT)
        }
        Err(_) => ERR_ENCODING,
    }
}

/// Check a header's sender signature and unwrap its content key for this device.
/// Returns the 32-byte key, or a negative error code; `ERR_AUTH` means the header
/// is not genuine or not addressed to this device.
///
/// # Safety
/// Every pointer argument must be valid for reads of the length passed with it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn open_header(
    header_ptr: *const u8,
    header_len: usize,
    seed_ptr: *const u8,
    seed_len: usize,
    signing_ptr: *const u8,
    signing_len: usize,
    encryption_ptr: *const u8,
    encryption_len: usize,
) -> i32 {
    let (header, seed, signing, encryption) = unsafe {
        (
            take(header_ptr, header_len),
            take(seed_ptr, seed_len),
            take(signing_ptr, signing_len),
            take(encryption_ptr, encryption_len),
        )
    };
    let Ok(header) = proto::decode::<ShareHeader>(header) else {
        return ERR_ENCODING;
    };
    let Ok(keys) = DeviceKeys::from_seed(seed) else {
        return ERR_ARGUMENT;
    };
    let (Ok(signing), Ok(encryption)) = (
        <[u8; 32]>::try_from(signing),
        <[u8; 32]>::try_from(encryption),
    ) else {
        return ERR_ARGUMENT;
    };
    let sender = DevicePublicKeys {
        signing,
        encryption,
    };
    match envelope::open_header(&header, &keys, &sender) {
        Ok(key) => {
            set_output(key.to_vec());
            32
        }
        Err(_) => {
            set_output(Vec::new());
            ERR_AUTH
        }
    }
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

    #[test]
    fn headers_seal_and_open_through_the_exports() {
        let sender = DeviceKeys::generate();
        let receiver = DeviceKeys::generate();
        let stranger = DeviceKeys::generate();
        let key = crypto::random_key();
        let seed = sender.to_seed();
        let public = receiver.public();
        let recipients: Vec<u8> = public
            .signing
            .iter()
            .chain(public.encryption.iter())
            .copied()
            .collect();
        let manifest = b"sandbox/report.pdf";
        let share = [5u8; 16];
        // SAFETY: every buffer below is a live slice for the call's duration.
        let len = unsafe {
            seal_header(
                seed.as_ptr(),
                64,
                share.as_ptr(),
                16,
                manifest.as_ptr(),
                manifest.len(),
                1,
                1024,
                1,
                100,
                200,
                key.as_ptr(),
                32,
                recipients.as_ptr(),
                recipients.len(),
            )
        };
        assert!(len > 0, "seal failed with {len}");
        let header = output();

        let sender_public = sender.public();
        let receiver_seed = receiver.to_seed();
        let open = |seed: &[u8]| unsafe {
            open_header(
                header.as_ptr(),
                header.len(),
                seed.as_ptr(),
                64,
                sender_public.signing.as_ptr(),
                32,
                sender_public.encryption.as_ptr(),
                32,
            )
        };
        assert_eq!(open(&receiver_seed[..]), 32);
        assert_eq!(output(), key.to_vec());
        // A device the header is not addressed to cannot open it.
        let stranger_seed = stranger.to_seed();
        assert_eq!(open(&stranger_seed[..]), ERR_AUTH);

        let signing = sender_public.signing;
        let encryption = sender_public.encryption;
        // SAFETY: both buffers are live arrays.
        let text_len = unsafe { fingerprint(signing.as_ptr(), 32, encryption.as_ptr(), 32) };
        assert_eq!(text_len, 24);
        assert_eq!(
            String::from_utf8(output()).unwrap(),
            envelope::fingerprint(&sender_public)
        );
    }
}
