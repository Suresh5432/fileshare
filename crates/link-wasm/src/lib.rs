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
//! Account exports let a browser join an account and trust its devices:
//! `join_request` makes the request another device approves, and `account_devices`
//! verifies the account's device chain. `create_account`, `approve_join` and
//! `revoke_device` sign new chain entries, and `reseal_op` encrypts a stored document
//! change again for the devices the account has now. `seal_manifest` and `open_share` are the
//! mailbox's file names and headers. `login_keys`, `login_seal` and `login_open` are what
//! signing in with a password needs (ADR 0013).
//!
//! Everything here is the same code the apps use (`crates/crypto`,
//! `crates/envelope`); only the calling convention is new.

use crypto::chain::{entry_hash, genesis, verify_extension};
use crypto::keys::{DeviceKeys, DevicePublicKeys, SignContext, auth_message};
use crypto::login;
use proto::{ChainEntry, CipherId, ShareHeader, ShareKind, SyncOpItem};
use std::cell::RefCell;

thread_local! {
    static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Errors returned as negative codes.
pub const ERR_ARGUMENT: i32 = -1;
pub const ERR_CIPHER: i32 = -2;
pub const ERR_AUTH: i32 = -3;
pub const ERR_ENCODING: i32 = -4;

/// The largest chunk a mailbox share may use, as in `sharely-core`.
const MAX_CHUNK_SIZE: u32 = 16 * 1024 * 1024;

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
    let Some(recipients) = unpack_keys(recipients) else {
        return ERR_ARGUMENT;
    };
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

/// This device's request to join the 32-byte account `user`, as the text a device
/// already in the account approves. `name` is the UTF-8 device name.
///
/// # Safety
/// Every pointer argument must be valid for reads of the length passed with it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn join_request(
    seed_ptr: *const u8,
    seed_len: usize,
    name_ptr: *const u8,
    name_len: usize,
    user_ptr: *const u8,
    user_len: usize,
) -> i32 {
    let (seed, name, user) = unsafe {
        (
            take(seed_ptr, seed_len),
            take(name_ptr, name_len),
            take(user_ptr, user_len),
        )
    };
    let (Ok(keys), Ok(name), Ok(user)) = (
        DeviceKeys::from_seed(seed),
        std::str::from_utf8(name),
        <[u8; 32]>::try_from(user),
    ) else {
        return ERR_ARGUMENT;
    };
    match envelope::join::join_request(&keys, name, &user) {
        Ok(text) => put_output(text.into_bytes()),
        Err(_) => ERR_ENCODING,
    }
}

/// Chain entries packed as a little-endian `u32` length before each encoding.
fn unpack_chain(mut bytes: &[u8]) -> Option<Vec<ChainEntry>> {
    let mut chain = Vec::new();
    while !bytes.is_empty() {
        let (len, rest) = bytes.split_first_chunk::<4>()?;
        let len = usize::try_from(u32::from_le_bytes(*len)).ok()?;
        if len > rest.len() {
            return None;
        }
        let (entry, rest) = rest.split_at(len);
        chain.push(proto::decode(entry).ok()?);
        bytes = rest;
    }
    Some(chain)
}

/// Verify account `user`'s device chain as the server sent it, and return its
/// active devices. `cached` is the chain verified last time, or empty: the new one
/// must extend it, so a server cannot bring back a revoked device. Both are packed
/// (`unpack_chain`). Each device is returned as its 16-byte id, 32-byte signing key,
/// 32-byte encryption key, little-endian `u32` name length and UTF-8 name.
/// `ERR_AUTH` means the chain is not genuine for this account.
///
/// # Safety
/// Every pointer argument must be valid for reads of the length passed with it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn account_devices(
    user_ptr: *const u8,
    user_len: usize,
    cached_ptr: *const u8,
    cached_len: usize,
    chain_ptr: *const u8,
    chain_len: usize,
) -> i32 {
    let (user, cached, chain) = unsafe {
        (
            take(user_ptr, user_len),
            take(cached_ptr, cached_len),
            take(chain_ptr, chain_len),
        )
    };
    let (Some(cached), Some(chain)) = (unpack_chain(cached), unpack_chain(chain)) else {
        return ERR_ENCODING;
    };
    let set = match verify_extension(&cached, &chain) {
        Ok(set) if set.user_id.as_slice() == user => set,
        _ => return ERR_AUTH,
    };
    let mut bytes = Vec::new();
    for device in set.active.values() {
        bytes.extend_from_slice(&device.device_id);
        bytes.extend_from_slice(&device.signing_public);
        bytes.extend_from_slice(&device.encryption_public);
        bytes.extend_from_slice(&(device.name.len() as u32).to_le_bytes());
        bytes.extend_from_slice(device.name.as_bytes());
    }
    put_output(bytes)
}

/// Concatenated 64-byte `signing || encryption` public keys, at least one.
fn unpack_keys(bytes: &[u8]) -> Option<Vec<DevicePublicKeys>> {
    let (records, rest) = bytes.as_chunks::<64>();
    (!records.is_empty() && rest.is_empty()).then(|| {
        records
            .iter()
            .map(|record| DevicePublicKeys {
                signing: record[..32].try_into().expect("32 of 64 bytes"),
                encryption: record[32..].try_into().expect("32 of 64 bytes"),
            })
            .collect()
    })
}

/// Start an account whose first device is this one, called `name`. Returns the
/// account's 32-byte id, then the encoding of its first chain entry.
///
/// # Safety
/// Every pointer argument must be valid for reads of the length passed with it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn create_account(
    seed_ptr: *const u8,
    seed_len: usize,
    name_ptr: *const u8,
    name_len: usize,
    now: u32,
) -> i32 {
    let (seed, name) = unsafe { (take(seed_ptr, seed_len), take(name_ptr, name_len)) };
    let (Ok(keys), Ok(name)) = (DeviceKeys::from_seed(seed), std::str::from_utf8(name)) else {
        return ERR_ARGUMENT;
    };
    let Ok(entry) = genesis(&keys, name, now.into()) else {
        return ERR_ENCODING;
    };
    let (Ok(user), Ok(entry)) = (entry_hash(&entry), proto::encode(&entry)) else {
        return ERR_ENCODING;
    };
    let mut bytes = user.to_vec();
    bytes.extend_from_slice(&entry);
    put_output(bytes)
}

/// The device a join request's UTF-8 text is for, to show before approving it.
/// Returns the 32-byte account id it asks to join, the 16-byte device id, the
/// 24-byte fingerprint, then the UTF-8 name.
///
/// # Safety
/// Every pointer argument must be valid for reads of the length passed with it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn read_join_request(request_ptr: *const u8, request_len: usize) -> i32 {
    let Ok(request) = std::str::from_utf8(unsafe { take(request_ptr, request_len) }) else {
        return ERR_ARGUMENT;
    };
    let Ok((user, device, _)) = envelope::join::read_join_request(request) else {
        return ERR_ENCODING;
    };
    let mut bytes = user.to_vec();
    bytes.extend_from_slice(&device.device_id);
    bytes.extend_from_slice(envelope::join::device_fingerprint(&device).as_bytes());
    bytes.extend_from_slice(device.name.as_bytes());
    put_output(bytes)
}

/// The encoded entry that adds the device in a join request to `chain` (packed, see
/// `unpack_chain`), signed by this device. `ERR_AUTH` means it may not be added:
/// the request is for another account or not genuine, the device was in the account
/// before, or this device is no longer in it.
///
/// # Safety
/// Every pointer argument must be valid for reads of the length passed with it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn approve_join(
    seed_ptr: *const u8,
    seed_len: usize,
    chain_ptr: *const u8,
    chain_len: usize,
    request_ptr: *const u8,
    request_len: usize,
    now: u32,
) -> i32 {
    let (seed, chain, request) = unsafe {
        (
            take(seed_ptr, seed_len),
            take(chain_ptr, chain_len),
            take(request_ptr, request_len),
        )
    };
    let (Ok(keys), Ok(request)) = (DeviceKeys::from_seed(seed), std::str::from_utf8(request))
    else {
        return ERR_ARGUMENT;
    };
    let Some(chain) = unpack_chain(chain) else {
        return ERR_ENCODING;
    };
    put_entry(envelope::join::approve(&chain, &keys, request, now.into()).map(|(entry, _)| entry))
}

/// The encoded entry that removes the 16-byte device id from `chain`, signed by
/// this device. `ERR_AUTH` means it may not be removed: it is this device, or not in
/// the account.
///
/// # Safety
/// Every pointer argument must be valid for reads of the length passed with it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn revoke_device(
    seed_ptr: *const u8,
    seed_len: usize,
    chain_ptr: *const u8,
    chain_len: usize,
    device_ptr: *const u8,
    device_len: usize,
    now: u32,
) -> i32 {
    let (seed, chain, device) = unsafe {
        (
            take(seed_ptr, seed_len),
            take(chain_ptr, chain_len),
            take(device_ptr, device_len),
        )
    };
    let (Ok(keys), Ok(device)) = (DeviceKeys::from_seed(seed), <[u8; 16]>::try_from(device)) else {
        return ERR_ARGUMENT;
    };
    let Some(chain) = unpack_chain(chain) else {
        return ERR_ENCODING;
    };
    put_entry(envelope::join::revoke(&chain, &keys, &device, now.into()))
}

fn put_entry<E>(entry: Result<ChainEntry, E>) -> i32 {
    match entry.map(|entry| proto::encode(&entry)) {
        Ok(Ok(bytes)) => put_output(bytes),
        Ok(Err(_)) => ERR_ENCODING,
        Err(_) => ERR_AUTH,
    }
}

/// Encrypt a stored change of document `doc` again, for the devices the account has
/// now: `item` is a `SyncOpItem` from one of `senders`, and the result holds the same
/// change from this device to `recipients`. Both lists are concatenated 64-byte
/// public keys. `key` and `id` are fresh random bytes. `ERR_AUTH` means the change is
/// not genuine, or this device cannot read it.
///
/// # Safety
/// Every pointer argument must be valid for reads of the length passed with it.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn reseal_op(
    seed_ptr: *const u8,
    seed_len: usize,
    doc_ptr: *const u8,
    doc_len: usize,
    item_ptr: *const u8,
    item_len: usize,
    senders_ptr: *const u8,
    senders_len: usize,
    recipients_ptr: *const u8,
    recipients_len: usize,
    key_ptr: *const u8,
    key_len: usize,
    id_ptr: *const u8,
    id_len: usize,
    now: u32,
) -> i32 {
    let (seed, doc, item, senders, recipients, key, id) = unsafe {
        (
            take(seed_ptr, seed_len),
            take(doc_ptr, doc_len),
            take(item_ptr, item_len),
            take(senders_ptr, senders_len),
            take(recipients_ptr, recipients_len),
            take(key_ptr, key_len),
            take(id_ptr, id_len),
        )
    };
    let (Ok(keys), Ok(doc), Ok(key), Ok(id)) = (
        DeviceKeys::from_seed(seed),
        <[u8; 16]>::try_from(doc),
        crypto::KeyBytes::try_from(key),
        <[u8; 16]>::try_from(id),
    ) else {
        return ERR_ARGUMENT;
    };
    let (Some(senders), Some(recipients)) = (unpack_keys(senders), unpack_keys(recipients)) else {
        return ERR_ARGUMENT;
    };
    let Ok(SyncOpItem { header, ciphertext }) = proto::decode::<SyncOpItem>(item) else {
        return ERR_ENCODING;
    };
    let sender = senders
        .iter()
        .find(|sender| sender.device_id() == header.sender);
    let (Some(sender), true) = (
        sender,
        header.kind == ShareKind::SyncOp { doc }
            && header.chunk_count == 1
            && header.cipher == CipherId::ChaCha20Poly1305,
    ) else {
        return ERR_AUTH;
    };
    let Ok(old_key) = envelope::open_header(&header, &keys, sender) else {
        return ERR_AUTH;
    };
    let Ok(changes) = crypto::decrypt_chunk(&old_key, &header.id, 0, true, &ciphertext) else {
        return ERR_AUTH;
    };
    let Ok((ciphertext, _)) = crypto::encrypt_chunk(&key, &id, 0, true, &changes) else {
        return ERR_ENCODING;
    };
    let mut header = ShareHeader {
        id,
        kind: ShareKind::SyncOp { doc },
        manifest: Vec::new(),
        cipher: CipherId::ChaCha20Poly1305,
        chunk_size: header.chunk_size,
        chunk_count: 1,
        sender: [0; 16],
        recipients: Vec::new(),
        created_at: now.into(),
        expires_at: now.into(),
        signature: Vec::new(),
    };
    if envelope::seal_header(&mut header, &keys, &recipients, &key).is_err() {
        return ERR_ARGUMENT;
    }
    match proto::encode(&SyncOpItem { header, ciphertext }) {
        Ok(bytes) => put_output(bytes),
        Err(_) => ERR_ENCODING,
    }
}

/// Seal a file's UTF-8 `name`, and a type guessed from it, for `seal_header`.
///
/// # Safety
/// Every pointer argument must be valid for reads of the length passed with it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn seal_manifest(
    key_ptr: *const u8,
    key_len: usize,
    share_ptr: *const u8,
    share_len: usize,
    name_ptr: *const u8,
    name_len: usize,
) -> i32 {
    let (key, share, name) = unsafe {
        (
            take(key_ptr, key_len),
            take(share_ptr, share_len),
            take(name_ptr, name_len),
        )
    };
    let (Ok(key), Ok(share), Ok(name)) = (
        crypto::KeyBytes::try_from(key),
        <[u8; 16]>::try_from(share),
        std::str::from_utf8(name),
    ) else {
        return ERR_ARGUMENT;
    };
    match envelope::manifest::seal_file_manifest(&key, &share, name) {
        Ok(sealed) => put_output(sealed),
        Err(_) => ERR_ENCODING,
    }
}

/// Open the header of file share `share`, sent by the device with these public
/// keys. Returns the 32-byte content key, little-endian `u32` chunk size and chunk
/// count, then the UTF-8 file name (empty if the header has none). `ERR_AUTH`
/// means it is not genuine or not for this device; `ERR_CIPHER` that it is not a
/// file this page can decrypt.
///
/// # Safety
/// Every pointer argument must be valid for reads of the length passed with it.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn open_share(
    header_ptr: *const u8,
    header_len: usize,
    share_ptr: *const u8,
    share_len: usize,
    seed_ptr: *const u8,
    seed_len: usize,
    signing_ptr: *const u8,
    signing_len: usize,
    encryption_ptr: *const u8,
    encryption_len: usize,
) -> i32 {
    let (header, share, seed, signing, encryption) = unsafe {
        (
            take(header_ptr, header_len),
            take(share_ptr, share_len),
            take(seed_ptr, seed_len),
            take(signing_ptr, signing_len),
            take(encryption_ptr, encryption_len),
        )
    };
    let Ok(header) = proto::decode::<ShareHeader>(header) else {
        return ERR_ENCODING;
    };
    let (Ok(keys), Ok(signing), Ok(encryption)) = (
        DeviceKeys::from_seed(seed),
        <[u8; 32]>::try_from(signing),
        <[u8; 32]>::try_from(encryption),
    ) else {
        return ERR_ARGUMENT;
    };
    let sender = DevicePublicKeys {
        signing,
        encryption,
    };
    let key = match envelope::open_header(&header, &keys, &sender) {
        Ok(key) if header.id == share => key,
        _ => return ERR_AUTH,
    };
    if header.kind != ShareKind::File
        || header.cipher != CipherId::ChaCha20Poly1305
        || !(1..=MAX_CHUNK_SIZE).contains(&header.chunk_size)
    {
        return ERR_CIPHER;
    }
    let name = envelope::manifest::open_file_manifest(&header, &key)
        .map(|manifest| manifest.name)
        .unwrap_or_default();
    let mut bytes = key.to_vec();
    bytes.extend_from_slice(&header.chunk_size.to_le_bytes());
    bytes.extend_from_slice(&header.chunk_count.to_le_bytes());
    bytes.extend_from_slice(name.as_bytes());
    put_output(bytes)
}

/// Set the output and return its length, as the exports do.
/// The 16-byte device id for a device's 64-byte public keys, signing then encryption.
///
/// # Safety
/// Every pointer argument must be valid for reads of the length passed with it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn public_device_id(keys_ptr: *const u8, keys_len: usize) -> i32 {
    match unpack_keys(unsafe { take(keys_ptr, keys_len) }).as_deref() {
        Some([keys]) => put_output(keys.device_id().to_vec()),
        _ => ERR_ARGUMENT,
    }
}

/// `text` as a QR code, as the apps draw it: one byte for each module, row by row, 1
/// where dark. The code is square, without its quiet zone. `ERR_ENCODING` means the
/// text is too long.
///
/// # Safety
/// Every pointer argument must be valid for reads of the length passed with it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qr_code(text_ptr: *const u8, text_len: usize) -> i32 {
    let text = unsafe { take(text_ptr, text_len) };
    match qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::M) {
        Ok(code) => put_output(
            code.to_colors()
                .into_iter()
                .map(|color| u8::from(color == qrcode::Color::Dark))
                .collect(),
        ),
        Err(_) => ERR_ENCODING,
    }
}

/// The text of a QR code in a picture, a camera's for example: `width` pixels a row, one
/// byte of brightness each. `ERR_ENCODING` when there is none that can be read.
///
/// # Safety
/// Every pointer argument must be valid for reads of the length passed with it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn read_qr_code(
    pixels_ptr: *const u8,
    pixels_len: usize,
    width: usize,
) -> i32 {
    let pixels = unsafe { take(pixels_ptr, pixels_len) };
    if width == 0 || pixels.is_empty() || !pixels.len().is_multiple_of(width) {
        return ERR_ARGUMENT;
    }
    let mut picture =
        rqrr::PreparedImage::prepare_from_greyscale(width, pixels.len() / width, |x, y| {
            pixels[y * width + x]
        });
    let read = picture
        .detect_grids()
        .iter()
        .find_map(|grid| grid.decode().ok());
    match read {
        Some((_, text)) => put_output(text.into_bytes()),
        None => ERR_ENCODING,
    }
}

/// The keys of a password, UTF-8 and already normalized, for an account's 16-byte salt:
/// the 32-byte proof for the server, then the 32-byte lock, which stays here. Takes about
/// a second.
///
/// # Safety
/// Every pointer argument must be valid for reads of the length passed with it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn login_keys(
    salt_ptr: *const u8,
    salt_len: usize,
    password_ptr: *const u8,
    password_len: usize,
) -> i32 {
    let (salt, password) = unsafe { (take(salt_ptr, salt_len), take(password_ptr, password_len)) };
    let Ok(salt) = salt.try_into() else {
        return ERR_ARGUMENT;
    };
    match login::login_keys(salt, password) {
        Some(keys) => put_output([*keys.proof, *keys.lock].concat()),
        None => ERR_ARGUMENT,
    }
}

/// Seal `plain` under a 32-byte key for a purpose, with a random 24-byte nonce.
///
/// # Safety
/// Every pointer argument must be valid for reads of the length passed with it.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn login_seal(
    key_ptr: *const u8,
    key_len: usize,
    purpose_ptr: *const u8,
    purpose_len: usize,
    nonce_ptr: *const u8,
    nonce_len: usize,
    plain_ptr: *const u8,
    plain_len: usize,
) -> i32 {
    let (key, purpose, nonce, plain) = unsafe {
        (
            take(key_ptr, key_len),
            take(purpose_ptr, purpose_len),
            take(nonce_ptr, nonce_len),
            take(plain_ptr, plain_len),
        )
    };
    let (Ok(key), Ok(nonce)) = (key.try_into(), nonce.try_into()) else {
        return ERR_ARGUMENT;
    };
    put_output(login::seal(key, purpose, nonce, plain))
}

/// Open what `login_seal` made. `ERR_AUTH` means another key or purpose, or damage.
///
/// # Safety
/// Every pointer argument must be valid for reads of the length passed with it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn login_open(
    key_ptr: *const u8,
    key_len: usize,
    purpose_ptr: *const u8,
    purpose_len: usize,
    sealed_ptr: *const u8,
    sealed_len: usize,
) -> i32 {
    let (key, purpose, sealed) = unsafe {
        (
            take(key_ptr, key_len),
            take(purpose_ptr, purpose_len),
            take(sealed_ptr, sealed_len),
        )
    };
    let Ok(key) = key.try_into() else {
        return ERR_ARGUMENT;
    };
    match login::open(key, purpose, sealed) {
        Some(plain) => put_output(plain.to_vec()),
        None => ERR_AUTH,
    }
}

fn put_output(bytes: Vec<u8>) -> i32 {
    let len = bytes.len();
    set_output(bytes);
    i32::try_from(len).unwrap_or(ERR_ARGUMENT)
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
    use crypto::chain::{append, entry_hash, genesis};
    use proto::ChainOp;

    fn output() -> Vec<u8> {
        OUTPUT.with(|output| output.borrow().clone())
    }

    #[test]
    fn a_chain_is_trusted_only_for_its_account_and_never_rolled_back() {
        let phone = DeviceKeys::generate();
        let browser = DeviceKeys::generate();
        let first = genesis(&phone, "phone", 1).unwrap();
        let user = entry_hash(&first).unwrap();

        let seed = browser.to_seed();
        // SAFETY: every buffer below is a live slice for the call's duration.
        let len = unsafe { join_request(seed.as_ptr(), 64, b"web".as_ptr(), 3, user.as_ptr(), 32) };
        assert!(len > 0);
        let request = String::from_utf8(output()).unwrap();
        let (_, device, possession) = envelope::join::read_join_request(&request).unwrap();
        let mut chain = vec![first];
        let old = pack(&chain);
        let add = ChainOp::Add { device, possession };
        chain.push(append(&chain, &phone, add, 2).unwrap());
        let joined = pack(&chain);

        let verify = |user: &[u8], cached: &[u8], chain: &[u8]| unsafe {
            account_devices(
                user.as_ptr(),
                user.len(),
                cached.as_ptr(),
                cached.len(),
                chain.as_ptr(),
                chain.len(),
            )
        };
        assert!(verify(&user, &[], &joined) > 0);
        assert_eq!(output().len(), 2 * 84 + "phone".len() + "web".len());
        assert!(
            output()
                .windows(16)
                .any(|id| id == browser.public().device_id())
        );
        assert!(verify(&user, &old, &joined) > 0, "an extension");
        assert_eq!(verify(&user, &joined, &old), ERR_AUTH, "a rollback");
        assert_eq!(verify(&[1; 32], &[], &joined), ERR_AUTH, "another account");
        assert_eq!(verify(&user, &[], &[]), ERR_AUTH, "nothing");
        assert_eq!(verify(&user, &[], &joined[..9]), ERR_ENCODING, "cut short");
    }

    #[test]
    fn a_device_is_named_by_its_public_keys() {
        let public = DeviceKeys::generate().public();
        let keys = [public.signing, public.encryption].concat();
        assert_eq!(unsafe { public_device_id(keys.as_ptr(), 64) }, 16);
        assert_eq!(output(), public.device_id());
        assert_eq!(unsafe { public_device_id(keys.as_ptr(), 63) }, ERR_ARGUMENT);
    }

    #[test]
    fn a_qr_code_is_square_and_refuses_what_does_not_fit() {
        let text = "ab".repeat(32);
        let len = unsafe { qr_code(text.as_ptr(), text.len()) };
        let size = len.isqrt() as usize;
        assert_eq!(size * size, len as usize);
        // The top row of a finder pattern, then its light border.
        assert_eq!(output()[..8], [1, 1, 1, 1, 1, 1, 1, 0]);
        let long = "a".repeat(4000);
        assert_eq!(unsafe { qr_code(long.as_ptr(), long.len()) }, ERR_ENCODING);
    }

    #[test]
    fn a_qr_code_is_read_from_a_picture() {
        let text = format!(
            "https://example.com/l/{}#k={}",
            "ab".repeat(16),
            "K".repeat(43)
        );
        let len = unsafe { qr_code(text.as_ptr(), text.len()) };
        let modules = output();
        let size = len.isqrt() as usize;
        // Four pixels a module, a light margin, and light that falls off to one side.
        let width = (size + 8) * 4;
        let picture: Vec<u8> = (0..width * width)
            .map(|at| {
                let (x, y) = (at % width / 4, at / width / 4);
                let inside = (4..size + 4).contains(&x) && (4..size + 4).contains(&y);
                let dark = inside && modules[(y - 4) * size + x - 4] == 1;
                let light = 230 - (at % width * 60 / width) as u8;
                if dark { light / 4 } else { light }
            })
            .collect();
        assert!(unsafe { read_qr_code(picture.as_ptr(), picture.len(), width) } > 0);
        assert_eq!(output(), text.as_bytes());

        let empty = vec![200; width * width];
        let read = |width| unsafe { read_qr_code(empty.as_ptr(), empty.len(), width) };
        assert_eq!(read(width), ERR_ENCODING);
        assert_eq!(read(0), ERR_ARGUMENT);
        assert_eq!(read(width + 1), ERR_ARGUMENT);
    }

    #[test]
    fn a_browser_starts_an_account_and_adds_and_removes_a_device() {
        let browser = DeviceKeys::generate();
        let phone = DeviceKeys::generate();
        let seed = browser.to_seed();
        // SAFETY: every buffer below is a live slice for the call's duration.
        assert!(unsafe { create_account(seed.as_ptr(), 64, b"web".as_ptr(), 3, 1) } > 0);
        let made = output();
        let user: [u8; 32] = made[..32].try_into().unwrap();
        let mut chain = vec![proto::decode::<ChainEntry>(&made[32..]).unwrap()];

        let approve = |seed: &[u8], chain: &[ChainEntry], request: &str| {
            let chain = pack(chain);
            unsafe {
                approve_join(
                    seed.as_ptr(),
                    64,
                    chain.as_ptr(),
                    chain.len(),
                    request.as_ptr(),
                    request.len(),
                    2,
                )
            }
        };
        let request = envelope::join::join_request(&phone, "phone", &user).unwrap();
        assert!(unsafe { read_join_request(request.as_ptr(), request.len()) } > 0);
        let shown = output();
        assert_eq!(shown[..32], user);
        assert_eq!(shown[32..48], phone.public().device_id());
        assert_eq!(
            shown[48..72],
            *envelope::fingerprint(&phone.public()).as_bytes()
        );
        assert_eq!(&shown[72..], b"phone");

        let elsewhere = envelope::join::join_request(&phone, "phone", &[1; 32]).unwrap();
        assert_eq!(approve(&seed[..], &chain, &elsewhere), ERR_AUTH);
        let phone_seed = phone.to_seed();
        let outsider = approve(&phone_seed[..], &chain, &request);
        assert_eq!(outsider, ERR_AUTH, "not in the account");
        assert!(approve(&seed[..], &chain, &request) > 0);
        chain.push(proto::decode(&output()).unwrap());
        assert_eq!(verify_extension(&[], &chain).unwrap().active.len(), 2);

        let revoke = |chain: &[ChainEntry], device: [u8; 16]| {
            let chain = pack(chain);
            unsafe {
                revoke_device(
                    seed.as_ptr(),
                    64,
                    chain.as_ptr(),
                    chain.len(),
                    device.as_ptr(),
                    16,
                    3,
                )
            }
        };
        assert_eq!(
            revoke(&chain, browser.public().device_id()),
            ERR_AUTH,
            "itself"
        );
        assert!(revoke(&chain, phone.public().device_id()) > 0);
        chain.push(proto::decode(&output()).unwrap());
        assert_eq!(verify_extension(&[], &chain).unwrap().active.len(), 1);
        assert_eq!(
            approve(&seed[..], &chain, &request),
            ERR_AUTH,
            "never returns"
        );
    }

    #[test]
    fn a_document_change_is_resealed_unchanged_for_a_new_device() {
        let (phone, browser, tablet) = (
            DeviceKeys::generate(),
            DeviceKeys::generate(),
            DeviceKeys::generate(),
        );
        let doc = [4; 16];
        let changes = b"automerge changes";
        let old_key = crypto::random_key();
        let mut header = ShareHeader {
            id: [5; 16],
            kind: ShareKind::SyncOp { doc },
            manifest: Vec::new(),
            cipher: CipherId::ChaCha20Poly1305,
            chunk_size: changes.len() as u32,
            chunk_count: 1,
            sender: [0; 16],
            recipients: Vec::new(),
            created_at: 1,
            expires_at: 1,
            signature: Vec::new(),
        };
        envelope::seal_header(&mut header, &phone, &[browser.public()], &old_key).unwrap();
        let ciphertext = crypto::encrypt_chunk(&old_key, &header.id, 0, true, changes)
            .unwrap()
            .0;
        let item = proto::encode(&SyncOpItem { header, ciphertext }).unwrap();

        let keys = |devices: &[&DeviceKeys]| -> Vec<u8> {
            devices
                .iter()
                .flat_map(|device| {
                    let public = device.public();
                    [public.signing, public.encryption].concat()
                })
                .collect()
        };
        let senders = keys(&[&phone, &browser]);
        let recipients = keys(&[&browser, &tablet]);
        let (new_key, new_id) = (crypto::random_key(), [6u8; 16]);
        let reseal = |me: &DeviceKeys, doc: [u8; 16], senders: &[u8]| {
            let seed = me.to_seed();
            // SAFETY: every buffer is a live slice for the call's duration.
            unsafe {
                reseal_op(
                    seed.as_ptr(),
                    64,
                    doc.as_ptr(),
                    16,
                    item.as_ptr(),
                    item.len(),
                    senders.as_ptr(),
                    senders.len(),
                    recipients.as_ptr(),
                    recipients.len(),
                    new_key.as_ptr(),
                    32,
                    new_id.as_ptr(),
                    16,
                    2,
                )
            }
        };
        assert_eq!(reseal(&tablet, doc, &senders), ERR_AUTH, "not addressed");
        assert_eq!(
            reseal(&browser, [9; 16], &senders),
            ERR_AUTH,
            "another document"
        );
        assert_eq!(
            reseal(&browser, doc, &keys(&[&browser])),
            ERR_AUTH,
            "from a device not in the account"
        );
        assert!(reseal(&browser, doc, &senders) > 0);
        let SyncOpItem { header, ciphertext } = proto::decode(&output()).unwrap();
        assert_eq!(header.kind, ShareKind::SyncOp { doc });
        let key = envelope::open_header(&header, &tablet, &browser.public()).unwrap();
        let opened = crypto::decrypt_chunk(&key, &header.id, 0, true, &ciphertext).unwrap();
        assert_eq!(&opened[..], changes);
    }

    fn pack(chain: &[ChainEntry]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for entry in chain {
            let entry = proto::encode(entry).unwrap();
            bytes.extend_from_slice(&(entry.len() as u32).to_le_bytes());
            bytes.extend_from_slice(&entry);
        }
        bytes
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
