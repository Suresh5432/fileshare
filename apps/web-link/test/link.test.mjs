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
import {
  accountDevices, approveJoin, callWasm, deviceIdentity, joinRequest, newAccount, newSeed, openShare, packChain,
  readJoinRequest, resealOp, revokeDevice, sealShare,
} from "../public/device.js";
import { billingReturn, limitsText, planText, usageRows } from "../public/plan.js";
import { contactDevices, readContactCode, withChain } from "../public/contacts.js";
import { drawQr } from "../public/qr.js";
import { openSink } from "../public/save.js";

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

test("share headers seal to recipient devices and open only for them", () => {
  const w = crypto.w;
  const put = (bytes) => {
    const ptr = w.alloc(bytes.length);
    new Uint8Array(w.memory.buffer, ptr, bytes.length).set(bytes);
    return [ptr, bytes.length];
  };
  const take = (len) => new Uint8Array(w.memory.buffer, w.output_ptr(), len).slice();
  const call = (fn, ...buffers) => {
    const kept = buffers.map((b) => (b instanceof Uint8Array ? put(b) : b));
    try {
      const result = fn(...kept.flat());
      return result < 0 ? result : take(result);
    } finally {
      for (const [ptr, len] of kept.filter((b) => Array.isArray(b))) w.dealloc(ptr, len);
    }
  };
  const seed = (fill) => Uint8Array.from({ length: 64 }, (_, i) => (i * 7 + fill) & 0xff);
  const senderSeed = seed(1), receiverSeed = seed(2), strangerSeed = seed(3);
  const senderKeys = call(w.device_public_keys, senderSeed);
  const receiverKeys = call(w.device_public_keys, receiverSeed);
  assert.equal(senderKeys.length, 64);

  const contentKey = Uint8Array.from({ length: 32 }, (_, i) => i + 1);
  const shareId = new Uint8Array(16).fill(4);
  const header = call(
    w.seal_header,
    senderSeed,
    shareId,
    new TextEncoder().encode("report.pdf"),
    1,
    1024,
    1,
    100,
    200,
    contentKey,
    receiverKeys,
  );
  assert.ok(header.length > 0, `seal failed with ${header}`);

  const open = (openedSeed) => call(
    w.open_header,
    header,
    openedSeed,
    senderKeys.subarray(0, 32),
    senderKeys.subarray(32),
  );
  assert.deepEqual(open(receiverSeed), contentKey);
  assert.equal(open(strangerSeed), ERR_AUTH);
  assert.equal(open(senderSeed), ERR_AUTH, "the sender is not a recipient");

  const fingerprint = call(w.fingerprint, senderKeys.subarray(0, 32), senderKeys.subarray(32));
  assert.match(new TextDecoder().decode(fingerprint), /^([0-9a-f]{4}-){4}[0-9a-f]{4}$/);
  assert.equal(call(w.open_header, header.subarray(0, 5), receiverSeed, senderKeys.subarray(0, 32), senderKeys.subarray(32)), -4);
});

test("mailbox shares open only for their recipients, sender and id", () => {
  const w = crypto.w;
  const device = () => {
    const seed = newSeed();
    const keys = callWasm(w, "device_public_keys", seed);
    return { seed, signing: keys.slice(0, 32), encryption: keys.slice(32) };
  };
  const [sender, receiver, stranger] = [device(), device(), device()];
  const id = new Uint8Array(16).fill(6);
  const key = Uint8Array.from({ length: 32 }, (_, i) => i);
  const header = sealShare(w, {
    seed: sender.seed, id, key, recipients: [receiver], name: "résumé.pdf", chunkSize: 1024, count: 3,
  });
  assert.deepEqual(openShare(w, header, id, receiver.seed, sender), { key, chunkSize: 1024, count: 3, name: "résumé.pdf" });
  assert.equal(openShare(w, header, id, stranger.seed, sender), null, "not a recipient");
  assert.equal(openShare(w, header, id, receiver.seed, stranger), null, "another sender");
  assert.equal(openShare(w, header, new Uint8Array(16), receiver.seed, sender), null, "another share");
  const changed = header.slice();
  changed[20] ^= 1;
  assert.equal(openShare(w, changed, id, receiver.seed, sender), null, "tampered");
});

test("join requests carry the device, and an unverifiable chain is refused", () => {
  const w = crypto.w;
  const seed = newSeed();
  const user = new Uint8Array(32).fill(1);
  assert.match(joinRequest(w, seed, "web", user), /^sharely-join:[\w-]+$/);
  assert.match(deviceIdentity(w, seed).id, /^[0-9a-f]{32}$/);
  assert.match(deviceIdentity(w, seed).fingerprint, /^([0-9a-f]{4}-){4}[0-9a-f]{4}$/);
  assert.deepEqual([...packChain(["ff00", "01"])], [2, 0, 0, 0, 255, 0, 1, 0, 0, 0, 1]);
  assert.equal(accountDevices(w, user, packChain([]), packChain(["ff00"])), null);
  assert.equal(accountDevices(w, user, packChain([]), packChain([])), null);
});

test("contacts are named by a device key or an account ID", () => {
  const w = crypto.w;
  const seed = newSeed();
  const keys = Buffer.from(callWasm(w, "device_public_keys", seed)).toString("hex");
  const code = readContactCode(w, ` ${keys.toUpperCase()}\n`);
  assert.deepEqual(code, { keys });
  const [device] = contactDevices(w, { name: "Ana", ...code });
  assert.equal(device.id, deviceIdentity(w, seed).id);
  assert.equal(Buffer.concat([device.signing, device.encryption]).toString("hex"), keys);

  // A file from that device opens with the contact's keys.
  const receiver = newSeed();
  const receiverKeys = Buffer.from(callWasm(w, "device_public_keys", receiver)).toString("hex");
  const id = new Uint8Array(16).fill(3);
  const recipients = contactDevices(w, { name: "me", keys: receiverKeys });
  const header = sealShare(w, { seed, id, key: new Uint8Array(32), recipients, name: "a.txt", chunkSize: 1, count: 1 });
  assert.equal(openShare(w, header, id, receiver, device).name, "a.txt");

  const user = "ab".repeat(32);
  assert.deepEqual(readContactCode(w, user), { user, chain: [] });
  for (const wrong of ["", "hello", "ab".repeat(16), `${user}0`, "zz".repeat(32)]) assert.equal(readContactCode(w, wrong), null);
  assert.equal(withChain(w, { name: "Ana", user, chain: [] }, ["ff00"]), null, "a chain that is not theirs");
});

test("a QR code is drawn with a light border, or hidden when the text does not fit", () => {
  const filled = [];
  const canvas = { getContext: () => ({ fillRect: (...area) => filled.push(area) }) };
  drawQr(crypto.w, canvas, "ab".repeat(32));
  assert.equal(canvas.hidden, false);
  assert.equal(canvas.width, canvas.height);
  assert.deepEqual(filled[0], [0, 0, canvas.width, canvas.width]);
  assert.deepEqual(filled[1], [16, 16, 4, 4], "the first dark module, past the border");
  drawQr(crypto.w, canvas, "a".repeat(4000));
  assert.equal(canvas.hidden, true);
});

test("a browser that cannot store the file says so", async (t) => {
  // As Firefox does when its temporary file cannot grow: the body fails, and the
  // stream is never read again.
  const { Response } = globalThis;
  t.after(() => { globalThis.Response = Response; });
  globalThis.Response = class {
    blob() { return Promise.reject(new DOMException("The operation was aborted.", "AbortError")); }
  };
  const sink = await openSink("a.bin", null, {});
  await assert.rejects(async () => {
    for (let index = 0; index < 3; index += 1) await sink.write(new Uint8Array(10));
  }, (error) => error instanceof LinkError && /enough free space/.test(error.message));
  await sink.abort();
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

// A small browser-like DOM fixture exercises the actual page initializer and its UI.
const { DownloadInterruptedError, initLinkPage } = await import("../public/link.js");
class Element {
  constructor() {
    this.textContent = "";
    this.hidden = false;
    this.disabled = false;
    this.style = {};
    this.classes = new Set();
    this.listeners = {};
    this.classList = {
      add: (value) => this.classes.add(value),
      remove: (value) => this.classes.delete(value),
      contains: (value) => this.classes.has(value),
    };
  }
  addEventListener(name, callback) { this.listeners[name] = callback; }
}
function browserFixture() {
  const elements = new Map(["state-icon", "name", "meta", "download", "progress", "bar", "status", "note"]
    .map((id) => [id, new Element()]));
  const card = new Element();
  return {
    doc: { title: "", getElementById: (id) => elements.get(id), querySelector: () => card },
    elements,
    card,
  };
}
const fakeCore = {
  LinkError,
  parseLink(path, hash) {
    if (!hash) throw new LinkError("This link is missing its key.");
    return { linkId: "a".repeat(32), name: "report.pdf" };
  },
  formatBytes: () => "12 bytes",
  loadCrypto: async () => ({}),
  async decryptLink({ fetchChunk }) {
    try {
      await fetchChunk(0);
    } catch (error) {
      throw error instanceof LinkError ? error : new LinkError("The download was interrupted. Try again.");
    }
  },
};

test("expired or removed links show unavailable UI and hide download guidance", async () => {
  const { doc, elements, card } = browserFixture();
  await initLinkPage({ doc, core: fakeCore, loc: { pathname: "/l/id", hash: "#key" },
    fetcher: async () => ({ ok: false }) });
  assert.equal(elements.get("name").textContent, "Link unavailable");
  assert.equal(elements.get("download").hidden, true);
  assert.equal(elements.get("note").hidden, true);
  assert.match(elements.get("status").textContent, /expired/);
  assert.equal(elements.get("state-icon").textContent, "!");
  assert.equal(card.classList.contains("is-error"), true);
});

test("malformed links show the error UI", async () => {
  const { doc, elements, card } = browserFixture();
  await initLinkPage({ doc, core: fakeCore, loc: { pathname: "/l/id", hash: "" }, fetcher: async () => assert.fail("no fetch expected") });
  assert.equal(elements.get("meta").textContent, "");
  assert.match(elements.get("status").textContent, /missing its key/);
  assert.equal(elements.get("status").classList.contains("error"), true);
  assert.equal(card.classList.contains("is-error"), true);
});

test("interrupted download uses a typed error and shows a retryable error state", async () => {
  assert.equal(new DownloadInterruptedError() instanceof Error, true);
  assert.equal(new DownloadInterruptedError().name, "DownloadInterruptedError");
  const { doc, elements, card } = browserFixture();
  await initLinkPage({ doc, core: fakeCore, loc: { pathname: "/l/id", hash: "#key" },
    fetcher: async (path) => {
      if (path.includes("chunks")) return { ok: false };
      if (path.endsWith(".wasm")) return { arrayBuffer: async () => new ArrayBuffer(0) };
      return { ok: true, json: async () => ({ size_bytes: 12, expires_at: "2030-01-01", chunk_count: 1 }) };
    },
  });
  await elements.get("download").listeners.click();
  assert.match(elements.get("status").textContent, /interrupted/);
  assert.equal(elements.get("download").disabled, false);
  assert.equal(card.classList.contains("is-error"), true);
});

test("a browser starts an account, and adds and removes devices", () => {
  const [web, phone] = [newSeed(), newSeed()];
  const { user, entry } = newAccount(crypto.w, web, "Web");
  const account = hexToBytes(user);
  const request = joinRequest(crypto.w, phone, "Phone é", account);
  const identity = deviceIdentity(crypto.w, phone);
  assert.deepEqual(readJoinRequest(crypto.w, request), { user, name: "Phone é", ...identity });
  assert.equal(readJoinRequest(crypto.w, "sharely-join:nonsense"), null);

  const chain = [entry];
  chain.push(approveJoin(crypto.w, web, packChain(chain), request));
  const names = () => accountDevices(crypto.w, account, packChain([]), packChain(chain)).map(({ name }) => name).sort();
  assert.deepEqual(names(), ["Phone é", "Web"]);
  assert.equal(approveJoin(crypto.w, web, packChain(chain), request), null, "already in the account");
  assert.equal(revokeDevice(crypto.w, web, packChain(chain), hexToBytes(deviceIdentity(crypto.w, web).id)), null, "itself");
  chain.push(revokeDevice(crypto.w, web, packChain(chain), hexToBytes(identity.id)));
  assert.deepEqual(names(), ["Web"]);

  const devices = accountDevices(crypto.w, account, packChain([]), packChain(chain));
  assert.equal(resealOp(crypto.w, {
    seed: web, doc: new Uint8Array(16), item: new Uint8Array(40), senders: devices, recipients: devices,
  }), null, "not a document change");
});
test("the plan section words the server's figures", () => {
  const usage = {
    mailbox_used_bytes: 1_500_000_000, mailbox_quota_bytes: 5_000_000_000, mailbox_share_bytes: 2_000_000_000,
    share_expiry_days: 7, active_share_links: 2, active_share_links_limit: 3, link_share_bytes: 2_000_000_000,
    kept_files_used_bytes: 0, kept_files_quota_bytes: 1_000_000_000,
  };
  assert.deepEqual(usageRows(usage).map(({ text }) => text),
    ["1.5 GB of 5.0 GB", "0 bytes of 1.0 GB", "2 of 3"]);
  const links = usageRows({ ...usage, active_share_links_limit: null })[2];
  assert.deepEqual([links.text, links.limit], ["2, no limit", null]);
  assert.match(limitsText(usage), /2\.0 GB per file .* 7 days/);

  assert.equal(planText({ plan_id: "free", valid_until_unix: null }), "Free plan");
  assert.equal(planText({ plan_id: "paid", valid_until_unix: null }), "Paid plan");
  assert.match(planText({ plan_id: "paid", valid_until_unix: 1_900_000_000 }), /^Paid plan, paid up to .*2030/);

  assert.equal(billingReturn("?billing=done"), "done");
  assert.equal(billingReturn("?billing=cancelled"), "cancelled");
  assert.equal(billingReturn("?billing=%3Cb%3E"), null);
  assert.equal(billingReturn(""), null);
});

test("the web account words a file's badge and the time left", async () => {
  const { badge, timeLeft } = await import("../public/shell.js");
  assert.equal(badge("holiday.jpeg"), "JPEG");
  assert.equal(badge("clip", "video/mp4"), "VID");
  assert.equal(badge("README"), "FILE");
  assert.equal(timeLeft(0.2), "1 s left");
  assert.equal(timeLeft(90), "2 min left");
  assert.equal(timeLeft(Infinity), "");
});
