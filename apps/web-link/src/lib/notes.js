// What is under the bell, kept until it is cleared or the account signs out. It names
// files and people and quotes messages, so it is encrypted with a key only this browser's
// place in the account gives. No DOM here.
import { CIPHER } from "./account.js";
import { getCrypto } from "./api.js";
import { toHex } from "./device.js";
import { hexToBytes } from "./sharely-link-core.js";

const at = (session) => `sharely-notes-${session.user}`;

/// Another key each time, as each time has another `id`.
async function keyOf(session, id) {
  const label = new TextEncoder().encode("sharely-notes");
  const from = new Uint8Array([...label, ...session.seed, ...id]);
  return new Uint8Array(await crypto.subtle.digest("SHA-256", from));
}

/// Counts saves, so that a slow one does not bring back what was cleared after it began.
let latest = 0;

export function forgetNotes(session) {
  latest += 1;
  try {
    localStorage.removeItem(at(session));
  } catch { /* Storage is blocked, so there are none. */ }
}

export async function saveNotes(session, notes) {
  if (notes.length === 0) {
    forgetNotes(session);
    return;
  }
  latest += 1;
  const mine = latest;
  const cipher = await getCrypto();
  const id = crypto.getRandomValues(new Uint8Array(16));
  const sealed = cipher.encrypt(CIPHER, await keyOf(session, id), id, 0, true, new TextEncoder().encode(JSON.stringify(notes)));
  if (typeof sealed === "number" || mine !== latest) return;
  try {
    localStorage.setItem(at(session), toHex(id) + toHex(sealed));
  } catch { /* Not kept. */ }
}

/// Those kept, newest first, or none if they cannot be read.
export async function loadNotes(session) {
  try {
    const stored = hexToBytes(localStorage.getItem(at(session)));
    const id = stored.slice(0, 16);
    const cipher = await getCrypto();
    const plain = cipher.decrypt(CIPHER, await keyOf(session, id), id, 0, true, stored.slice(16));
    return JSON.parse(new TextDecoder().decode(plain)).map((note, index) => ({ ...note, id: `kept-${index}`, at: new Date(note.at) }));
  } catch {
    return [];
  }
}
