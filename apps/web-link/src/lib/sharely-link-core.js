// Link parsing and chunk decryption for the share-link page. No DOM here, so Node
// tests use the same code the page does.
import { chunkCipher, inOrder } from "./chunks.js";

export const ERR_ARGUMENT = -1;
export const ERR_CIPHER = -2;
export const ERR_AUTH = -3;

export class LinkError extends Error {}

function fromBase64Url(text) {
  const base64 = text.replace(/-/g, "+").replace(/_/g, "/");
  const padded = base64 + "=".repeat((4 - (base64.length % 4)) % 4);
  const binary = atob(padded);
  return Uint8Array.from(binary, (char) => char.charCodeAt(0));
}

export function hexToBytes(hex) {
  if (!/^([0-9a-f]{2})*$/.test(hex)) throw new LinkError("invalid hex");
  return Uint8Array.from(hex.match(/../g) ?? [], (pair) => parseInt(pair, 16));
}

/// `/l/<32 hex>` and `#k=<base64url 32 bytes>&n=<base64url UTF-8 name>`.
/// The link in what someone pasted or scanned, with whatever is around it. It has to be
/// one of `origin`'s, where this page can fetch the file.
export function linkIn(text, origin) {
  const [found] = /https?:\/\/[^\s<>"']+/i.exec(text) ?? [];
  if (!found) throw new LinkError("Paste the whole link. It starts with http.");
  const url = new URL(found);
  if (!/^\/l\/[0-9a-f]{32}\/?$/.test(url.pathname)) throw new LinkError("This is not a link to a shared file.");
  if (url.origin !== origin) throw new LinkError(`This link belongs to ${url.host}. Open it in a new tab instead.`);
  return parseLink(url.pathname, url.hash);
}

export function parseLink(pathname, hash) {
  const match = /^\/l\/([0-9a-f]{32})\/?$/.exec(pathname);
  if (!match) throw new LinkError("This is not a share link.");
  const params = new URLSearchParams(hash.replace(/^#/, ""));
  const keyText = params.get("k");
  if (!keyText) throw new LinkError("The link is missing its key. Copy the whole link, including everything after #.");
  let key;
  try {
    key = fromBase64Url(keyText);
  } catch {
    throw new LinkError("The link's key is damaged.");
  }
  if (key.length !== 32) throw new LinkError("The link's key is damaged.");
  let name = "shared-file";
  const nameText = params.get("n");
  if (nameText) {
    try {
      name = new TextDecoder("utf-8", { fatal: true }).decode(fromBase64Url(nameText));
    } catch {
      name = "shared-file";
    }
  }
  return { linkId: match[1], key, name: sanitizeName(name) };
}

/// A file name safe to offer for download: no path parts or control characters.
export function sanitizeName(name) {
  const cleaned = name
    .replace(/[\u0000-\u001f\u007f]/g, "")
    .replace(/[\\/]/g, "_")
    .replace(/^\.+/, "")
    .trim()
    .slice(0, 200);
  return cleaned || "shared-file";
}

export function formatBytes(bytes) {
  const units = ["bytes", "KB", "MB", "GB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  return unit === 0 ? `${value} bytes` : `${value.toFixed(value < 10 ? 1 : 0)} ${units[unit]}`;
}

/// Instantiate the module. Its imports are wasm-bindgen hooks: the one for
/// `crypto.getRandomValues`, which HPKE key wrapping needs, is provided; any
/// other is stubbed to throw if it is ever called.
export async function loadCrypto(source) {
  const module = source instanceof WebAssembly.Module ? source : await WebAssembly.compile(source);
  const state = {};
  const imports = {};
  for (const { module: from, name } of WebAssembly.Module.imports(module)) {
    imports[from] ??= {};
    imports[from][name] = name.startsWith("__wbg_getRandomValues")
      ? (ptr, len) => crypto.getRandomValues(new Uint8Array(state.instance.exports.memory.buffer, ptr, len))
      : () => {
          throw new Error(`unexpected WebAssembly import ${from}.${name}`);
        };
  }
  state.instance = await WebAssembly.instantiate(module, imports);
  return new ChunkCipher(state.instance.exports);
}

export class ChunkCipher {
  constructor(exports) {
    this.w = exports;
  }

  #put(bytes) {
    const ptr = this.w.alloc(bytes.length);
    new Uint8Array(this.w.memory.buffer, ptr, bytes.length).set(bytes);
    return [ptr, bytes.length];
  }

  #run(fn, cipher, key, shareId, index, isLast, input) {
    const buffers = [this.#put(key), this.#put(shareId), this.#put(input)];
    try {
      const result = fn(cipher, ...buffers[0], ...buffers[1], index, isLast ? 1 : 0, ...buffers[2]);
      if (result < 0) return result;
      return new Uint8Array(this.w.memory.buffer, this.w.output_ptr(), this.w.output_len()).slice();
    } finally {
      for (const [ptr, len] of buffers) this.w.dealloc(ptr, len);
    }
  }

  decrypt(cipher, key, shareId, index, isLast, ciphertext) {
    return this.#run(this.w.decrypt_chunk, cipher, key, shareId, index, isLast, ciphertext);
  }

  encrypt(cipher, key, shareId, index, isLast, plaintext) {
    return this.#run(this.w.encrypt_chunk, cipher, key, shareId, index, isLast, plaintext);
  }
}

/// Chunks fetched at the same time.
const WIDTH = 4;

/// Download and decrypt every chunk, handing plaintext to `write` in order.
/// `fetchChunk(index)` returns the ciphertext bytes. The first is fetched on its own: it
/// is what starts a download for the server, which refuses the others before that.
export async function decryptLink({ crypto, link, meta, fetchChunk, write, onProgress }) {
  const count = meta.chunk_count;
  const cipher = await chunkCipher(crypto, meta.cipher, link.key, hexToBytes(link.linkId));
  await inOrder(count, { width: WIDTH, first: true },
    async (index) => cipher.open(index, index + 1 === count, await fetchChunk(index)),
    async (plaintext, index) => {
      if (plaintext === ERR_AUTH) {
        throw new LinkError("The file could not be decrypted. The link may be incomplete, or the file was altered.");
      }
      if (typeof plaintext === "number") throw new LinkError("This file uses a format this page does not support.");
      await write(plaintext);
      onProgress?.(index + 1, count);
    });
}
