// Runs the page's own module against the WebAssembly build and the native test
// vectors. Build first: scripts/build-web-link.sh, then
//   node --test apps/web-link/test/
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFile } from "node:fs/promises";
import test from "node:test";
import {
  ERR_AUTH,
  LinkError,
  decryptLink,
  hexToBytes,
  linkIn,
  loadCrypto,
  parseLink,
  sanitizeName,
} from "../src/lib/sharely-link-core.js";
import { AES, CHACHA, chunkCipher, inOrder } from "../src/lib/chunks.js";
import { validFor } from "../src/lib/format.js";
import {
  accountDevices, approveJoin, callWasm, deviceIdentity, joinRequest, newAccount, newSeed, openShare, packChain,
  readJoinRequest, resealOp, revokeDevice, sealShare,
} from "../src/lib/device.js";
import { billingReturn, limitsText, planText, usageRows } from "../src/lib/plan.js";
import { contactDevices, readContactCode, withChain } from "../src/lib/contacts.js";
import { askGoogle, readAnswer } from "../src/lib/google.js";
import { codeIn, newPair, newRoom, readFile as readOffer, readRoom, seal, sharedKey, spaced, toldOf, unseal } from "../src/lib/nearby.js";
import { AVATARS } from "../src/lib/avatars.js";
import { duration, speed } from "../src/lib/profile.js";
import { isInChat, isTrusted, listed, mergePeople } from "../src/lib/people.js";
import { drawQr } from "../src/lib/qr.js";
import { openSink } from "../src/lib/save.js";
import { REACTIONS, readContent, readReaction } from "../src/lib/chat.js";
import { inviteLink, lookupsOf, phoneOf, readAddressBook, sortOut } from "../src/lib/address-book.js";
import { USUAL, readPrefs } from "../src/lib/chat-prefs.js";
import { EMOJI, onlyEmoji } from "../src/lib/emoji.js";
import { STICKERS, isSticker, stickerText } from "../src/lib/stickers.js";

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

test("the browser's own cipher makes and opens the same chunks as the native code", async () => {
  const key = new Uint8Array(32).fill(9);
  const share = new Uint8Array(16).fill(1);
  const plain = new Uint8Array(70_000).map((_, index) => index * 7);
  for (const cipher of [CHACHA, AES]) {
    const chunks = await chunkCipher(crypto, cipher, key, share);
    const native = crypto.encrypt(cipher, key, share, 258, true, plain);
    assert.deepEqual(await chunks.seal(258, true, plain), native);
    assert.deepEqual(await chunks.open(258, true, native), plain);
    assert.equal(await chunks.open(258, false, native), ERR_AUTH);
    assert.equal(await chunks.open(257, true, native), ERR_AUTH);
  }
});

test("chunks are worked on together and used in order", async () => {
  const run = async (options, fail) => {
    const used = [];
    let now = 0;
    let most = 0;
    let early = false;
    await inOrder(9, options, async (index) => {
      if (index > 0 && used.length === 0) early = true;
      now += 1;
      most = Math.max(most, now);
      await new Promise((resolve) => setTimeout(resolve, (index * 5) % 7));
      now -= 1;
      if (index === fail) throw new Error("no");
      return index;
    }, async (result, index) => { assert.equal(result, index); used.push(index); });
    return { used, most, early };
  };
  const { used, most, early } = await run({ width: 4, first: true });
  assert.deepEqual(used, [0, 1, 2, 3, 4, 5, 6, 7, 8]);
  assert.ok(most > 1 && most <= 4);
  assert.equal(early, false, "the first is done before others begin");
  await assert.rejects(run({ width: 4 }, 5), /no/);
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

const { DownloadInterruptedError, describeLink, downloadLink, failureText } = await import("../src/lib/download.js");

/// The public API of the vectors' link; `chunk(index)` answers for one chunk.
const linkServer = (chunk) => async (path) => {
  if (path.endsWith(".wasm")) return new Response(await readFile(new URL("dist/sharely_link.wasm", root)));
  const wanted = /\/chunks\/(\d+)$/.exec(path);
  if (wanted) return chunk(Number(wanted[1]));
  return Response.json({ cipher: vectors.cipher, chunk_count: vectors.chunks_hex.length, size_bytes: 12, expires_at: "2030-01-01" });
};
const genuine = (index) => new Response(hexToBytes(vectors.chunks_hex[index]));
const recorder = () => {
  const calls = { written: [], finished: false, aborted: false };
  const open = async (name) => ({
    write: async (bytes) => calls.written.push(...bytes),
    finish: async () => { calls.finished = name; },
    abort: async () => { calls.aborted = true; },
  });
  return { calls, open };
};

test("expired or removed links have nothing to download", async () => {
  const link = parseLink(...split(vectors.url));
  assert.equal(await describeLink(link, async () => new Response(null, { status: 404 })), null);
  assert.equal((await describeLink(link, linkServer(genuine))).size_bytes, 12);
});

test("the download page saves a link's file and reports its progress", async () => {
  const link = parseLink(...split(vectors.url));
  const { calls, open } = recorder();
  const fetcher = linkServer(genuine);
  const progress = [];
  await downloadLink({ link, meta: await describeLink(link, fetcher), fetcher, open, onProgress: (...at) => progress.push(at) });
  assert.equal(Buffer.from(calls.written).toString("hex"), vectors.plaintext_hex);
  assert.equal(calls.finished, "fox & dog.txt");
  const count = vectors.chunks_hex.length;
  assert.deepEqual(progress.at(-1), [count, count]);
});

test("an interrupted download gives up the unfinished file and can be tried again", async () => {
  const link = parseLink(...split(vectors.url));
  const { calls, open } = recorder();
  const fetcher = linkServer((index) => (index === 0 ? genuine(0) : new Response(null, { status: 503 })));
  await assert.rejects(downloadLink({ link, meta: await describeLink(link, fetcher), fetcher, open }), (error) => {
    assert.match(failureText(error), /interrupted/);
    return true;
  });
  assert.equal(calls.finished, false);
  assert.equal(calls.aborted, true);
  assert.equal(new DownloadInterruptedError().name, "DownloadInterruptedError");
  // Only messages meant for the user are shown.
  assert.equal(failureText(new Error("internal detail")), "The download failed. Try again.");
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
  const { badge, day, timeLeft } = await import("../src/lib/format.js");
  assert.equal(badge("holiday.jpeg"), "JPEG");
  assert.equal(badge("clip", "video/mp4"), "VID");
  assert.equal(badge("README"), "FILE");
  assert.equal(day("2030-01-02 12:00:00.123456+00"), new Date(Date.UTC(2030, 0, 2, 12)).toLocaleDateString());
  assert.equal(day("later"), "later");
  assert.equal(timeLeft(0.2), "1 s left");
  assert.equal(timeLeft(90), "2 min left");
  assert.equal(timeLeft(Infinity), "");
});

const { createTransfers } = await import("../src/lib/transfers.js");
/// Whether a promise is still waiting.
const waits = async (promise) => (await Promise.race([promise.then(() => "done"), new Promise((resolve) => { setTimeout(resolve, 20, "waits"); })])) === "waits";

test("a transfer shows its progress, pauses, and can be cancelled", async () => {
  let clock = 0;
  const done = [];
  const transfers = createTransfers({ now: () => clock, onDone: (one) => done.push(one) });
  const transfer = transfers.start({ name: "a.bin", size: 4000, count: 4, direction: "sent" });
  assert.equal(transfers.getState().card.percent, 0);
  clock = 1000;
  await transfer.step(1);
  assert.equal(transfers.getState().card.percent, 25);
  assert.match(transfers.getState().card.detail, /^1\.0 kB of 4\.0 kB · 1\.0 kB\/s · 3 s left$/i);

  transfers.togglePause();
  assert.equal(transfers.getState().card.paused, true);
  const step = transfer.step(2);
  assert.equal(await waits(step), true);
  // Time spent paused does not count towards the speed.
  clock = 60_000;
  transfers.togglePause();
  await step;
  clock = 61_000;
  await transfer.step(3);
  assert.match(transfers.getState().card.detail, /1\.5 kB\/s/i);

  transfers.togglePause();
  const last = transfer.step(3);
  transfers.cancel();
  const error = await last.then(() => null, (reason) => reason);
  assert.equal(error.name, "AbortError");
  transfer.end(error);
  assert.equal(transfers.getState().card.result, "cancelled");
  assert.deepEqual(transfers.getState().history.map(({ name, result }) => [name, result]), [["a.bin", "cancelled"]]);
  transfers.clear();
  assert.deepEqual(transfers.getState(), { card: null, history: [] });
});

test("a transfer that takes over the card lets a paused one carry on", async () => {
  const transfers = createTransfers();
  const first = transfers.start({ name: "a.txt", size: 2, count: 2, direction: "sent" });
  transfers.togglePause();
  const waiting = first.step(1);
  const second = transfers.start({ name: "b.txt", size: 2, count: 2, direction: "received" });
  assert.equal(await waits(waiting), false);
  first.end();
  assert.deepEqual([transfers.getState().card.name, transfers.getState().card.result], ["b.txt", null]);
  second.end();
  assert.equal(transfers.getState().card.result, "done");
  assert.deepEqual(transfers.getState().history.map(({ name }) => name), ["b.txt", "a.txt"]);
});

test("a password opens the vault, and nothing else does", async () => {
  const login = await import("../src/lib/login.js");
  const { w } = crypto;
  const user = "ab".repeat(32);
  const seed = newSeed();
  const vault = login.newVault();
  const salt = login.newSalt();
  const keys = login.passwordKeys(w, salt, "correct horse");
  const byPassword = login.lockVault(w, vault, keys);
  const sealed = login.sealKey(w, vault, seed, user);

  assert.deepEqual(login.unlockVault(w, vault.id, byPassword.sealed, keys), vault);
  assert.equal(byPassword.proof, login.passwordKeys(w, salt, "correct horse").proof);
  assert.notEqual(Buffer.from(keys.lock).toString("hex"), keys.proof, "the server is not given the lock");
  assert.throws(() => login.unlockVault(w, vault.id, byPassword.sealed, login.passwordKeys(w, login.newSalt(), "correct horse")), /damaged/);
  assert.deepEqual(login.openKey(w, vault, sealed), { seed, user });
  assert.throws(() => login.openKey(w, login.newVault(), sealed), /damaged/);
  assert.throws(() => login.openKey(w, vault, byPassword.sealed), /damaged/, "a box for another purpose");
});

test("names, passwords and emailed codes are checked before use", async () => {
  const { likelyContact, readCode, readContact, readName, readNewPassword, readUsername } = await import("../src/lib/login.js");
  assert.equal(readUsername(" Ann.Lee-2 "), "ann.lee-2");
  for (const bad of ["", "ab", "-ann", "ann@example.com", "12345", "a".repeat(31)]) assert.throws(() => readUsername(bad), /3 to 30/);
  assert.equal(readContact(" Ann@Example.com "), "ann@example.com");
  for (const bad of ["", "ann", "+91 98765 43210", "ann@example", "ann@@example.com", "ann@example..com"]) assert.throws(() => readContact(bad), /email address/);
  assert.deepEqual(["Ann", "ANN@example.com"].map(readName), ["ann", "ann@example.com"]);
  assert.equal(readNewPassword("correct horse", ["ann", "lee@example.com"]), "correct horse");
  assert.throws(() => readNewPassword("short", ["ann"]), /at least 10/);
  for (const weak of ["my-ANN-password", "aaaaaaaaaaaa", "the-lee-password"]) assert.throws(() => readNewPassword(weak, ["ann", "lee@example.com"]), /too easy/);
  for (const [typed, meant] of [["gmial.con", "gmail.com"], ["gmail.co", "gmail.com"], ["hotmial.com", "hotmail.com"], ["yaho.com", "yahoo.com"], ["outlok.com", "outlook.com"]]) {
    assert.equal(likelyContact(`ann@${typed}`), `ann@${meant}`);
  }
  for (const real of ["gmail.com", "mail.com", "yahoo.co.in", "ymail.com", "example.com", "fastmail.com", "proton.me", "live.com", "sharely.shop"]) {
    assert.equal(likelyContact(`ann@${real}`), null, real);
  }
  assert.equal(readCode(" 012 345 "), "012345");
  for (const bad of ["", "12345", "1234567", "12a456"]) assert.throws(() => readCode(bad), /6 digits/);
});

test("a browser names itself after the browser and the system", async () => {
  const { browserName } = await import("../src/lib/login.js");
  const chrome = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36";
  assert.equal(browserName(chrome), "Chrome on Linux");
  assert.equal(browserName(chrome, ["Chrome on Linux", "Chrome on Linux 2"]), "Chrome on Linux 3");
  assert.equal(browserName(`${chrome} Edg/140.0.0.0`.replace("X11; Linux x86_64", "Windows NT 10.0; Win64; x64")), "Edge on Windows");
  assert.equal(browserName("Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X) AppleWebKit/605.1.15 Version/19.0 Mobile/15E148 Safari/604.1"), "Safari on iPhone");
  assert.equal(browserName("Mozilla/5.0 (Android 16; Mobile; rv:140.0) Gecko/140.0 Firefox/140.0"), "Firefox on Android");
  assert.equal(browserName("something else"), "Browser");
});

test("nearby messages open only for the browser they are sealed to", async () => {
  const [a, b, c] = await Promise.all([newPair(), newPair(), newPair()]);
  const sealed = await seal(await sharedKey(a, b.open), "a", "b", { t: "offer", name: "répertoire.txt" });
  assert.ok(!sealed.includes(Buffer.from("offer").toString("hex")));
  const theirs = await sharedKey(b, a.open);
  assert.deepEqual(await unseal(theirs, "a", "b", sealed), { t: "offer", name: "répertoire.txt" });
  await assert.rejects(unseal(theirs, "b", "a", sealed), "sent back to where it came from");
  await assert.rejects(unseal(await sharedKey(c, a.open), "a", "b", sealed), "read by someone else");
});

test("nearby offers are checked before they are shown", async () => {
  const offer = { id: "ab".repeat(16), size: 1024 * 1024 + 1, key: "cd".repeat(32), name: "../../secret" };
  const file = await readOffer({}, offer);
  assert.equal(file.count, 2);
  assert.equal(file.name, sanitizeName("../../secret"));
  for (const bad of [{ size: 0 }, { size: 1.5 }, { size: "9" }, { id: "../x" }, { key: "cd" }]) {
    assert.equal(await readOffer({}, { ...offer, ...bad }), null, JSON.stringify(bad));
  }
  // A signed offer from someone who is not known proves nothing.
  assert.equal(await readOffer({ sender: null }, { ...offer, header: "00" }), null);
});

test("room codes are read as people type them", () => {
  assert.equal(readRoom(" abc-234 "), "ABC234");
  assert.equal(readRoom(spaced("ABC234")), "ABC234");
  assert.equal(codeIn("https://example.com/l/nearby#ABC234"), "ABC234");
  for (const other of ["ABC234", "https://example.com/#menu", ""]) assert.equal(codeIn(other), null, other);
  const contacts = [{ name: "typed in" }, ...["friend", "group", "public"].map((from) => ({ from }))];
  assert.equal(toldOf(contacts, "anyone").length, 4);
  assert.deepEqual(toldOf(contacts, "contacts"), contacts.slice(0, 2));
  assert.deepEqual(toldOf(contacts, "friends"), []);
  for (const bad of ["", "ABC23", "ABC2345", "ABCI23", "ABC120"]) assert.equal(readRoom(bad), null, bad);
  assert.equal(readRoom(newRoom()).length, 6);
});

test("contacts follow the server's people and groups, and those added by hand stay", () => {
  const person = (user_id, state) => ({ user_id, username: user_id, state });
  const member = (user_id, accepted = true) => ({ user_id, username: user_id, accepted });
  const mine = [{ name: "By hand", user: "h", chain: [] }, { name: "gone", user: "g", from: "friend" }, { name: "cat", user: "c", from: "friend" }];
  const people = [person("b", "friend"), person("x", "asked"), person("y", "asks")];
  const groups = [
    { accepted: true, members: [member("me"), member("b"), member("c"), member("late", false)] },
    { accepted: false, members: [member("z"), member("me", false)] },
  ];
  const { contacts, missing } = mergePeople(mine, { people, groups }, "me");
  // Known from the group alone now, so not listed.
  assert.deepEqual(contacts.map(({ user, from }) => [user, from]), [["h", undefined], ["c", "group"]]);
  assert.deepEqual(listed(contacts).map(({ user }) => user), ["h"]);
  assert.deepEqual(missing.map(({ user_id, from }) => [user_id, from]), [["b", "friend"]]);
  // Someone who is only in the same public group is not trusted to have files saved.
  const joined = (id, accepted = true) => ({ user_id: id, accepted });
  const mixed = [
    { accepted: true, public: false, members: [joined("d")] },
    { accepted: true, public: true, members: [joined("d"), joined("e"), joined("me")] },
  ];
  const known = mergePeople([], { people: [], groups: mixed }, "me").missing;
  assert.deepEqual(Object.fromEntries(known.map((one) => [one.user_id, one.from])), { d: "group", e: "public" });
  assert.deepEqual(["friend", "group", "public", undefined].map((from) => isTrusted({ contact: { from } })), [true, true, false, true]);
  // A friend who was added by hand first has no `from`.
  const friends = [{ user_id: "f", state: "friend" }, { user_id: "g", state: "asks" }];
  assert.deepEqual([["friend", "a"], ["group", "a"], ["public", "f"], [undefined, "f"], [undefined, "g"], [undefined, undefined]]
    .map(([from, user]) => isInChat({ contact: { from, user } }, friends)), [true, true, false, true, false, false]);
  assert.deepEqual([isInChat({ device: {} }, friends), isInChat(null, friends)], [false, false], "one's own devices have no chat");
  assert.deepEqual([isTrusted({ device: {} }), isTrusted(null)], [true, false]);
});

test("a profile's times and speeds read well, and its pictures are the server's", async () => {
  assert.deepEqual([0, 400, 1000, 59_400, 61_000, 3_660_000].map(duration),
    ["0 s", "under 1 s", "1 s", "59 s", "1 min 1 s", "1 h 1 min"]);
  assert.equal(speed(0, 0), "–");
  assert.match(speed(2_000_000, 1000), /^2\.0 MB\/s$/);
  const server = await readFile(new URL("../../../crates/server/src/profile.rs", import.meta.url), "utf8");
  assert.equal(Number(/AVATARS: i16 = (\d+)/.exec(server)[1]), AVATARS.length);
  assert.equal(new Set(AVATARS.map(({ label }) => label)).size, AVATARS.length);
});

test("a message says a text, a sticker or a file, for the chat it was written for", () => {
  const read = (content, key = "ann") => readContent(new TextEncoder().encode(JSON.stringify({ to: "me", ...content })), { key, me: "me", sender: "ann" });
  assert.deepEqual(read({ text: "hi" }), { text: "hi" });
  assert.deepEqual(read({ sticker: "haha" }), { sticker: "haha" });
  // One from a newer Sharely is kept, and said to be new.
  assert.deepEqual(read({ sticker: "from-2030" }), { sticker: "from-2030" });
  assert.equal(stickerText("from-2030"), "Sticker: a new one");
  assert.equal(stickerText("constructor"), "Sticker: a new one");
  assert.equal(read({ sticker: "<svg>" }), null);
  assert.equal(read({ sticker: "haha" }, "group:choir"), null);
  assert.ok(STICKERS.every(([id]) => isSticker(id)));
  // One that someone made has its picture with it: a small WebP or JPEG, nothing else.
  const webp = Buffer.from("RIFF0000WEBPVP8 ").toString("base64");
  assert.deepEqual(read({ sticker: { picture: webp, words: "x".repeat(40), more: 1 } }), { sticker: { picture: webp, words: "x".repeat(24) } });
  assert.equal(stickerText({ picture: webp, words: "Oh no" }), "Sticker: Oh no");
  assert.equal(stickerText({ picture: webp }), "Sticker");
  for (const picture of [Buffer.from("<svg onload=x>").toString("base64"), `UklG${"A".repeat(16000)}`, "UklG<b>", 5, undefined]) {
    assert.equal(read({ sticker: { picture } }), null);
  }
});

test("a few emoji alone are shown large", () => {
  for (const [, some] of EMOJI) {
    assert.equal(new Set(some).size, some.length);
    for (const one of some) assert.ok(onlyEmoji(one), one);
  }
  for (const text of ["🎉🎉🎉", "❤️ 🇮🇳", "👨‍👩‍👧 👍🏽"]) assert.ok(onlyEmoji(text), text);
  for (const text of ["🎉🎉🎉🎉", "Yes 🎉", "123", "#", ""]) assert.ok(!onlyEmoji(text), text);
});

test("an edit and a reaction only count for the message they name", () => {
  const seal = (content) => new TextEncoder().encode(JSON.stringify({ to: "me", ...content }));
  const where = { key: "ann", me: "me", sender: "ann" };
  assert.deepEqual(readContent(seal({ text: "hello", edits: "a1" }), { ...where, edits: "a1" }), { text: "hello" });
  for (const edits of ["b2", undefined]) assert.equal(readContent(seal({ text: "hello", edits: "a1" }), { ...where, edits }), null);
  assert.equal(readContent(seal({ text: "hello" }), { ...where, edits: "a1" }), null, "an original is no edit");
  for (const emoji of REACTIONS) assert.equal(readReaction(seal({ on: "a1", emoji }), { ...where, on: "a1" }), emoji);
  assert.equal(readReaction(seal({ on: "a1", emoji: "👍" }), { ...where, on: "b2" }), null);
  assert.equal(readReaction(seal({ on: "a1", emoji: "👍", to: "eve" }), { ...where, on: "a1" }), null);
  for (const emoji of ["<b>", "", 5, "👍".repeat(20)]) assert.equal(readReaction(seal({ on: "a1", emoji }), { ...where, on: "a1" }), null);
});

test("chat settings survive what was stored wrongly", () => {
  for (const stored of [null, "{", "5", '{"size":"huge","enter":"no","look":"toString","muted":"all"}']) assert.deepEqual(readPrefs(stored), USUAL);
  assert.deepEqual(readPrefs('{"size":"large","enter":false,"muted":["a",1]}'), { ...USUAL, size: "large", enter: false, muted: ["a"] });
});

test("contacts are read from the files phones and mail services save", () => {
  const cards = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Ann\\, B\r\nitem1.EMAIL;TYPE=INTERNET:Ann@Exam\r\n ple.com\r\nTEL;TYPE=CELL:+91 98765-43210\r\nEND:VCARD\r\n"
    + "BEGIN:VCARD\nVERSION:2.1\nN;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:M=C3=BCller;J=\n=C3=B6rg\nTEL;CELL:098765 43210\nEND:VCARD\nBEGIN:VCARD\nFN:Empty\nEND:VCARD\n";
  const read = readAddressBook(cards);
  assert.deepEqual(read, [
    { name: "Ann, B", emails: ["ann@example.com"], phones: ["+91 98765-43210"] },
    { name: "Jörg Müller", emails: [], phones: ["098765 43210"] },
  ]);
  const google = 'First Name,Last Name,E-mail 1 - Label,E-mail 1 - Value,Phone 1 - Label,Phone 1 - Value\r\n"Ben ""B""",Lee,Home,ben@example.com,Mobile,+49 151 12345678 ::: 030 123456\r\n,,,,,\r\n';
  assert.deepEqual(readAddressBook(google), [{ name: 'Ben "B" Lee', emails: ["ben@example.com"], phones: ["+49 151 12345678", "030 123456"] }]);
  assert.deepEqual(readAddressBook("nothing here"), []);
  // A number without its country code could be anyone's.
  assert.deepEqual(["+91 98765-43210", "0091 98765 43210", "098765 43210"].map(phoneOf), ["+919876543210", "+919876543210", null]);
  assert.deepEqual(lookupsOf(read), ["ann@example.com", "+919876543210"]);
  const { known, others } = sortOut(read, [{ contact: "ann@example.com", user_id: "a", username: "ann" }]);
  assert.deepEqual(known.map(({ name, username }) => [name, username]), [["Ann, B", "ann"]]);
  assert.deepEqual(others.map(({ name }) => name), ["Jörg Müller"]);
  assert.match(inviteLink(others[0], "https://x.example", "me"), /^sms:09876543210\?&body=Join%20me/);
});

test("Google is asked with a challenge, and only its answer to this tab counts", async () => {
  const site = "https://example.com";
  const { url, kept } = await askGoogle("the-id", site);
  const asked = new URL(url).searchParams;
  const { state, verifier } = JSON.parse(kept);
  assert.equal(new URL(url).origin, "https://accounts.google.com");
  assert.equal(asked.get("redirect_uri"), `${site}/l/dashboard`);
  assert.equal(asked.get("scope"), "https://www.googleapis.com/auth/contacts.readonly");
  assert.equal(asked.get("code_challenge"), createHash("sha256").update(verifier).digest("base64url"));
  assert.ok(!url.includes(verifier));
  assert.deepEqual(readAnswer(`?state=${state}&code=4%2Fabc`, kept, site), { code: "4/abc", verifier, redirect_uri: `${site}/l/dashboard` });
  assert.deepEqual(readAnswer(`?state=${state}&error=access_denied`, kept, site), { refused: true });
  assert.equal(readAnswer("?state=other&code=abc", kept, site), null);
  assert.equal(readAnswer(`?state=${state}&code=abc`, null, site), null);
});

test("a link is found in what was pasted, and only this site's is opened", () => {
  const site = "https://example.com";
  const link = `${site}/l/${"ab".repeat(16)}#k=${"A".repeat(43)}&n=${Buffer.from("a.txt").toString("base64url")}`;
  assert.equal(linkIn(`Look: ${link}\n thanks`, site).name, "a.txt");
  assert.throws(() => linkIn(link, "https://other.example"), /belongs to example\.com/);
  assert.throws(() => linkIn(`${site}/l/nearby#ABC234`, site), /not a link to a shared file/);
  assert.throws(() => linkIn("hello", site), /whole link/);
  const at = Date.parse("2030-01-01T00:00:00Z");
  assert.equal(validFor("2030-01-08 00:00:00+00", at + 60_000), "7 days left");
  assert.equal(validFor("2030-01-01 05:30:00+00", at), "5 hours left");
});
