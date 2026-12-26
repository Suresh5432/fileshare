// The people this browser exchanges files with, following the apps' rules
// (`crates/core/src/contacts.rs`). A contact is an account, `{ name, user, chain }`,
// whose devices come from its verified chain, or a single device, `{ name, keys }`.
// Both are kept in hex. No DOM here, so Node tests use the same code the page does.
import { accountDevices, callWasm, packChain, toHex } from "./device.js";
import { hexToBytes } from "./sharely-link-core.js";

/// What a contact code names: an account ID or a device's public key, as the apps show
/// and scan them. Null for anything else.
export function readContactCode(wasm, code) {
  const hex = code.trim().toLowerCase();
  if (/^[0-9a-f]{64}$/.test(hex)) return { user: hex, chain: [] };
  if (/^[0-9a-f]{128}$/.test(hex) && callWasm(wasm, "public_device_id", hexToBytes(hex))) return { keys: hex };
  return null;
}

/// A contact's active devices, as `accountDevices` returns them.
export function contactDevices(wasm, { name, user, chain, keys }) {
  if (user) return accountDevices(wasm, hexToBytes(user), packChain([]), packChain(chain)) ?? [];
  const bytes = hexToBytes(keys);
  const id = toHex(callWasm(wasm, "public_device_id", bytes));
  return [{ id, signing: bytes.slice(0, 32), encryption: bytes.slice(32), name }];
}

/// The contact with a newer chain, or null unless that chain is genuine and extends the
/// one it has: a server cannot add a device to someone's account or bring one back.
export function withChain(wasm, contact, chain) {
  const devices = accountDevices(wasm, hexToBytes(contact.user), packChain(contact.chain), packChain(chain));
  return devices && { ...contact, chain };
}
