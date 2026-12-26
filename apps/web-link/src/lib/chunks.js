// Encrypting and moving the chunks of a file, several at a time. No DOM here, so Node
// tests use it too.

/// Cipher ids of `crates/crypto`: ChaCha20-Poly1305 runs in the page's WebAssembly, and
/// holds the page up meanwhile. The browser does AES-256-GCM itself, on other threads.
export const CHACHA = 1;
export const AES = 2;

/// The nonce and associated data every chunk is bound to (ADR 0001).
function bound(id, index, isLast) {
  const iv = new Uint8Array(12);
  new DataView(iv.buffer).setUint32(8, index);
  const additionalData = new Uint8Array(23);
  additionalData.set(id);
  const view = new DataView(additionalData.buffer);
  view.setUint32(16, index);
  view.setUint8(20, isLast ? 1 : 0);
  view.setUint16(21, AES);
  return { name: "AES-GCM", iv, additionalData };
}

/// The chunks of one file: `seal` and `open` resolve to bytes, or to a negative number
/// (`ERR_AUTH` and the like) as `wasm`, a `ChunkCipher`, returns it.
export async function chunkCipher(wasm, cipher, key, id) {
  if (cipher !== AES) {
    return {
      seal: async (index, isLast, plain) => wasm.encrypt(cipher, key, id, index, isLast, plain),
      open: async (index, isLast, sealed) => wasm.decrypt(cipher, key, id, index, isLast, sealed),
    };
  }
  const aes = await crypto.subtle.importKey("raw", key, "AES-GCM", false, ["encrypt", "decrypt"]);
  return {
    seal: async (index, isLast, plain) => new Uint8Array(await crypto.subtle.encrypt(bound(id, index, isLast), aes, plain)),
    // It fails for one reason only: the chunk is not genuine.
    open: (index, isLast, sealed) => crypto.subtle.decrypt(bound(id, index, isLast), aes, sealed).then((plain) => new Uint8Array(plain), () => -3),
  };
}

/// Do `work(index)` for `count` chunks, up to `width` at once, and hand the results to
/// `use(result, index)` in order. With `first`, the first is done before others begin.
/// `wait` may watch over a promise while it is waited for.
export async function inOrder(count, { width, first = false, wait = (promise) => promise }, work, use) {
  const under = [];
  let next = 0;
  for (let index = 0; index < count; index += 1) {
    const end = Math.min(count, index + (first && index === 0 ? 1 : width));
    for (; next < end; next += 1) {
      const result = work(next);
      // Its failure is heard when its turn comes, unless another one came before.
      result.catch(() => {});
      under.push(result);
    }
    await use(await wait(under.shift()), index);
  }
}
