// Small things this browser keeps for an account until it signs out. They can be personal,
// so they are encrypted with a key only this browser's place in the account gives. No DOM
// here.
import { CIPHER } from "./account.js";
import { getCrypto } from "./api.js";
import { toHex } from "./device.js";
import { hexToBytes } from "./sharely-link-core.js";

const at = (session, name) => `sharely-${name}-${session.user}`;

/// Another key each time, as each time has another `id`.
async function keyOf(session, name, id) {
  const label = new TextEncoder().encode(`sharely-${name}`);
  const from = new Uint8Array([...label, ...session.seed, ...id]);
  return new Uint8Array(await crypto.subtle.digest("SHA-256", from));
}

/// Counts saves, so that a slow one does not bring back what was cleared after it began.
const latest = new Map();
const begin = (name) => {
  latest.set(name, (latest.get(name) ?? 0) + 1);
  return latest.get(name);
};

export function forget(session, name) {
  begin(name);
  try {
    localStorage.removeItem(at(session, name));
  } catch { /* Storage is blocked, so there is nothing. */ }
}

/// Returns whether it is kept: storage can be blocked or full.
export async function keep(session, name, list) {
  if (list.length === 0) {
    forget(session, name);
    return true;
  }
  const mine = begin(name);
  const cipher = await getCrypto();
  const id = crypto.getRandomValues(new Uint8Array(16));
  const sealed = cipher.encrypt(CIPHER, await keyOf(session, name, id), id, 0, true, new TextEncoder().encode(JSON.stringify(list)));
  if (typeof sealed === "number") return false;
  if (mine !== latest.get(name)) return true;
  try {
    localStorage.setItem(at(session, name), toHex(id) + toHex(sealed));
    return true;
  } catch {
    return false;
  }
}

/// The list that was kept, empty if there is none that can be read.
export async function load(session, name) {
  try {
    const stored = hexToBytes(localStorage.getItem(at(session, name)));
    const id = stored.slice(0, 16);
    const cipher = await getCrypto();
    const plain = cipher.decrypt(CIPHER, await keyOf(session, name, id), id, 0, true, stored.slice(16));
    return JSON.parse(new TextDecoder().decode(plain));
  } catch {
    return [];
  }
}
