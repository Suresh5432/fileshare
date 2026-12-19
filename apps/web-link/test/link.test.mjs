// Runs the page's own module against the WebAssembly build and the native test
// vectors. Build first: scripts/build-web-link.sh, then
//   node --test apps/web-link/test/
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import {
  ERR_AUTH,
  LinkError,
  decryptLink,
  hexToBytes,
  loadCrypto,
  parseLink,
  sanitizeName,
} from "../public/sharely-link-core.js";

const root = new URL("../", import.meta.url);
const vectors = JSON.parse(await readFile(new URL("test/vectors.json", root), "utf8"));
const crypto = await loadCrypto(await readFile(new URL("dist/sharely_link.wasm", root)));

function split(url) {
  const parsed = new URL(url);
  return [parsed.pathname, parsed.hash];
}

test("the page decrypts chunks the native code produced", async () => {
  const link = parseLink(...split(vectors.url));
  assert.equal(link.name, "fox & dog.txt");
  const chunks = vectors.chunks_hex.map(hexToBytes);
  const out = [];
  let progress = 0;
  await decryptLink({
    crypto,
    link,
    meta: { cipher: vectors.cipher, chunk_count: chunks.length },
    fetchChunk: async (index) => chunks[index],
    write: (bytes) => out.push(...bytes),
    onProgress: (done) => {
      progress = done;
    },
  });
  assert.deepEqual(Uint8Array.from(out), hexToBytes(vectors.plaintext_hex));
  assert.equal(progress, chunks.length);
});

test("reordered, truncated, tampered or wrongly keyed downloads are refused", async () => {
  const link = parseLink(...split(vectors.url));
  const chunks = vectors.chunks_hex.map(hexToBytes);
  const attempt = (overrides) =>
    decryptLink({
      crypto,
      link: { ...link, ...overrides.link },
      meta: { cipher: vectors.cipher, chunk_count: overrides.count ?? chunks.length },
      fetchChunk: async (index) => (overrides.chunks ?? chunks)[index],
      write: () => {},
    });
  await assert.rejects(attempt({ chunks: [chunks[1], chunks[0], chunks[2]] }), LinkError);
  await assert.rejects(attempt({ count: 2 }), LinkError, "dropping the last chunk is detected");
  const flipped = chunks.map((c) => c.slice());
  flipped[1][3] ^= 1;
  await assert.rejects(attempt({ chunks: flipped }), LinkError);
  await assert.rejects(attempt({ link: { key: new Uint8Array(32) } }), LinkError);
  await assert.rejects(attempt({ link: { linkId: "00".repeat(16) } }), LinkError);
});

test("encrypt and decrypt agree for both ciphers", () => {
  const key = new Uint8Array(32).fill(9);
  const share = new Uint8Array(16).fill(1);
  const plain = new TextEncoder().encode("both ciphers");
  for (const cipher of [1, 2]) {
    const sealed = crypto.encrypt(cipher, key, share, 5, true, plain);
    assert.deepEqual(crypto.decrypt(cipher, key, share, 5, true, sealed), plain);
    assert.equal(crypto.decrypt(cipher, key, share, 5, false, sealed), ERR_AUTH);
  }
});

test("link parsing rejects broken links and cleans file names", () => {
  assert.throws(() => parseLink("/x/" + "a".repeat(32), "#k=AAAA"), LinkError);
  assert.throws(() => parseLink("/l/" + "a".repeat(32), ""), /missing its key/);
  assert.throws(() => parseLink("/l/" + "a".repeat(32), "#k=AAAA"), /damaged/);
  assert.equal(sanitizeName("../../etc/passwd"), "_.._etc_passwd");
  assert.equal(sanitizeName("a\u0000b\nc"), "abc");
  assert.equal(sanitizeName("..."), "shared-file");
  const noName = parseLink("/l/" + "a".repeat(32), "#k=" + "A".repeat(43));
  assert.equal(noName.name, "shared-file");
});
