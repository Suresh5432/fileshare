// What the web dashboard does as a device of an account, on top of the WebAssembly
// exports: joining, checking the account's devices, and sealing and opening mailbox
// shares. No DOM here, so Node tests use the same code the page does.

const KEY_BYTES = 32;
const text = (bytes) => new TextDecoder().decode(bytes);
const utf8 = (string) => new TextEncoder().encode(string);

export const toHex = (bytes) => [...bytes].map((b) => b.toString(16).padStart(2, "0")).join("");

/// Call an export with byte arrays copied in and numbers as they are. Returns its
/// output, or null on error.
export function callWasm(wasm, name, ...inputs) {
  const buffers = [];
  const args = inputs.flatMap((input) => {
    if (typeof input === "number") return [input];
    const ptr = wasm.alloc(input.length);
    new Uint8Array(wasm.memory.buffer, ptr, input.length).set(input);
    buffers.push([ptr, input.length]);
    return [ptr, input.length];
  });
  try {
    if (wasm[name](...args) < 0) return null;
    return new Uint8Array(wasm.memory.buffer, wasm.output_ptr(), wasm.output_len()).slice();
  } finally {
    for (const [ptr, len] of buffers) wasm.dealloc(ptr, len);
  }
}

/// A new device's seed: its signing and encryption secrets, 32 random bytes each.
export const newSeed = () => crypto.getRandomValues(new Uint8Array(64));

/// A seed's device id, and the fingerprint the apps show for it.
export function deviceIdentity(wasm, seed) {
  const keys = callWasm(wasm, "device_public_keys", seed);
  return {
    id: toHex(callWasm(wasm, "device_id", seed)),
    fingerprint: text(callWasm(wasm, "fingerprint", keys.subarray(0, KEY_BYTES), keys.subarray(KEY_BYTES))),
  };
}

export const joinRequest = (wasm, seed, name, user) =>
  text(callWasm(wasm, "join_request", seed, utf8(name), user));

const unixNow = () => Math.floor(Date.now() / 1000);
const publicKeys = (devices) =>
  Uint8Array.from(devices.flatMap(({ signing, encryption }) => [...signing, ...encryption]));

/// A new account with this device in it: its id, and its first chain entry in hex.
export function newAccount(wasm, seed, name) {
  const bytes = callWasm(wasm, "create_account", seed, utf8(name), unixNow());
  return { user: toHex(bytes.subarray(0, 32)), entry: toHex(bytes.subarray(32)) };
}

/// The device a join request is for, or null if the text is not a join request.
export function readJoinRequest(wasm, request) {
  const bytes = callWasm(wasm, "read_join_request", utf8(request));
  return bytes && {
    user: toHex(bytes.subarray(0, 32)),
    id: toHex(bytes.subarray(32, 48)),
    fingerprint: text(bytes.subarray(48, 72)),
    name: text(bytes.subarray(72)),
  };
}

/// The hex chain entry that adds the requesting device to `chain` (from
/// `packChain`), or null if it may not be added.
export function approveJoin(wasm, seed, chain, request) {
  const entry = callWasm(wasm, "approve_join", seed, chain, utf8(request), unixNow());
  return entry && toHex(entry);
}

/// The hex chain entry that removes device `id` (16 bytes), or null if it may not be.
export function revokeDevice(wasm, seed, chain, id) {
  const entry = callWasm(wasm, "revoke_device", seed, chain, id, unixNow());
  return entry && toHex(entry);
}

/// A stored change of document `doc`, sent by one of `senders`, encrypted again for
/// `recipients`. Null if it is not genuine or this device cannot read it.
export const resealOp = (wasm, { seed, doc, item, senders, recipients }) =>
  callWasm(wasm, "reseal_op", seed, doc, item, publicKeys(senders), publicKeys(recipients),
    crypto.getRandomValues(new Uint8Array(32)), crypto.getRandomValues(new Uint8Array(16)), unixNow());

/// The server's hex chain entries as the WebAssembly module reads them: each after
/// its length, a little-endian u32.
export function packChain(entries) {
  const packed = new Uint8Array(entries.reduce((total, entry) => total + 4 + entry.length / 2, 0));
  const view = new DataView(packed.buffer);
  let at = 0;
  for (const entry of entries) {
    const bytes = Uint8Array.from(entry.match(/../g) ?? [], (pair) => parseInt(pair, 16));
    view.setUint32(at, bytes.length, true);
    packed.set(bytes, at + 4);
    at += 4 + bytes.length;
  }
  return packed;
}

/// The active devices of account `user`, or null if `chain` is not genuine for it or
/// does not extend `cached` (both from `packChain`).
export function accountDevices(wasm, user, cached, chain) {
  const bytes = callWasm(wasm, "account_devices", user, cached, chain);
  if (!bytes) return null;
  const view = new DataView(bytes.buffer);
  const devices = [];
  let at = 0;
  const next = (length) => bytes.slice(at, (at += length));
  while (at < bytes.length) {
    const id = toHex(next(16));
    const signing = next(KEY_BYTES);
    const encryption = next(KEY_BYTES);
    const length = view.getUint32(at, true);
    at += 4;
    devices.push({ id, signing, encryption, name: text(next(length)) });
  }
  return devices;
}

/// A signed header addressed to `recipients` (from `accountDevices`), with the file
/// name sealed inside, or null on error.
export function sealShare(wasm, { seed, id, key, recipients, name, chunkSize, count }) {
  const manifest = callWasm(wasm, "seal_manifest", key, id, utf8(name));
  if (!manifest) return null;
  return callWasm(wasm, "seal_header", seed, id, manifest, 1, chunkSize, count, unixNow(), 0, key, publicKeys(recipients));
}

/// The content key, layout and file name in a header from `sender`, or null if it is
/// not genuine, not for this device, or not a file this page can decrypt.
export function openShare(wasm, header, id, seed, sender) {
  const bytes = callWasm(wasm, "open_share", header, id, seed, sender.signing, sender.encryption);
  if (!bytes) return null;
  const view = new DataView(bytes.buffer);
  return {
    key: bytes.slice(0, KEY_BYTES),
    chunkSize: view.getUint32(KEY_BYTES, true),
    count: view.getUint32(KEY_BYTES + 4, true),
    name: text(bytes.subarray(KEY_BYTES + 8)),
  };
}
