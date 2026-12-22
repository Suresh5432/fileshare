// The web account dashboard at /l/dashboard. It signs in as a device that is
// already in the account, lists what waits for it, and manages share links.
import { hexToBytes, loadCrypto } from "./sharely-link-core.js";

const CHUNK_SIZE = 1024 * 1024;
/// Bytes the cipher adds to each chunk; the server counts ciphertext.
const TAG_BYTES = 16;
const CIPHER = 1;

const $ = (id) => document.getElementById(id);
const toHex = (bytes) => [...bytes].map((b) => b.toString(16).padStart(2, "0")).join("");
const toBase64Url = (bytes) =>
  btoa(String.fromCharCode(...bytes)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");

let cryptoModule;
async function getCrypto() {
  cryptoModule ??= loadCrypto(await (await fetch("/l/assets/sharely_link.wasm")).arrayBuffer());
  return cryptoModule;
}

/// Call an export with byte arrays copied in. Returns its output, or null on error.
function callWasm(wasm, name, ...inputs) {
  const buffers = inputs.map((bytes) => {
    const ptr = wasm.alloc(bytes.length);
    new Uint8Array(wasm.memory.buffer, ptr, bytes.length).set(bytes);
    return [ptr, bytes.length];
  });
  try {
    if (wasm[name](...buffers.flat()) < 0) return null;
    return new Uint8Array(wasm.memory.buffer, wasm.output_ptr(), wasm.output_len()).slice();
  } finally {
    for (const [ptr, len] of buffers) wasm.dealloc(ptr, len);
  }
}

// --- The device key ---------------------------------------------------------------
// The seed is stored encrypted under an AES key the browser will not export, so
// reading the database alone does not reveal it. Script on this page still can
// use it: the page's Content-Security-Policy is what keeps other script out.

const request = (operation) =>
  new Promise((resolve, reject) => {
    operation.onsuccess = () => resolve(operation.result);
    operation.onerror = () => reject(operation.error);
  });

async function withKeys(mode, action) {
  const opening = indexedDB.open("sharely-web", 1);
  opening.onupgradeneeded = () => opening.result.createObjectStore("keys");
  const db = await request(opening);
  try {
    const transaction = db.transaction("keys", mode);
    const done = new Promise((resolve, reject) => {
      transaction.oncomplete = resolve;
      transaction.onerror = transaction.onabort = () => reject(transaction.error);
    });
    const result = await action(transaction.objectStore("keys"));
    await done;
    return result;
  } finally {
    db.close();
  }
}

async function saveSeed(seed) {
  const wrapping = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const sealed = new Uint8Array(await crypto.subtle.encrypt({ name: "AES-GCM", iv }, wrapping, seed));
  await withKeys("readwrite", async (keys) => {
    keys.put(wrapping, "wrapping");
    keys.put({ iv, sealed }, "device");
  });
}

async function loadSeed() {
  const [wrapping, device] = await withKeys("readonly", (keys) =>
    Promise.all([request(keys.get("wrapping")), request(keys.get("device"))]));
  if (!wrapping || !device) return null;
  try {
    const iv = Uint8Array.from(device.iv);
    const sealed = Uint8Array.from(device.sealed);
    return new Uint8Array(await crypto.subtle.decrypt({ name: "AES-GCM", iv }, wrapping, sealed));
  } catch {
    return null;
  }
}

const forgetSeed = () => withKeys("readwrite", async (keys) => { keys.clear(); });

// --- The server -------------------------------------------------------------------
// Always this page's own server: the Content-Security-Policy allows no other.

async function api(path, { method = "GET", json, bytes, token } = {}) {
  const headers = {};
  if (token) headers.authorization = `Bearer ${token}`;
  if (json) headers["content-type"] = "application/json";
  if (bytes) headers["content-type"] = "application/octet-stream";
  const response = await fetch(path, {
    method,
    headers,
    body: json ? JSON.stringify(json) : bytes,
    cache: "no-store",
  });
  if (!response.ok) {
    const problem = await response.json().catch(() => null);
    throw new Error(problem?.error ?? `The server answered ${response.status}.`);
  }
  return response.status === 204 ? null : response.json();
}

async function authenticate(seed) {
  const { w: wasm } = await getCrypto();
  const id = callWasm(wasm, "device_id", seed);
  if (!id) throw new Error("That is not a device seed.");
  const device = toHex(id);
  const { nonce } = await api("/v1/auth/challenge", { method: "POST", json: { device_id: device } });
  const signature = callWasm(wasm, "sign_auth", seed, hexToBytes(nonce), id);
  if (!signature) throw new Error("The sign-in challenge could not be signed.");
  const session = await api("/v1/auth/token", {
    method: "POST",
    json: { device_id: device, nonce, signature: toHex(signature) },
  });
  return { token: session.token, user: session.user_id, device };
}

// --- The page ---------------------------------------------------------------------

function say(message, isError = false) {
  $("status").textContent = message;
  $("status").classList.toggle("error", isError);
}

/// Run a button's work, keeping the button off meanwhile.
function onClick(button, action) {
  button.onclick = async () => {
    button.disabled = true;
    try {
      await action();
    } catch (error) {
      say(error?.message || "Something went wrong. Try again.", true);
    } finally {
      button.disabled = false;
    }
  };
}

function item(text) {
  const li = document.createElement("li");
  li.textContent = text;
  return li;
}

function linkItem(link, token) {
  const li = item(`${link.link_id} · ${link.size_bytes} bytes · ${link.completed ? "ready" : "pending"} `);
  const revoke = document.createElement("button");
  revoke.type = "button";
  revoke.textContent = "Revoke";
  onClick(revoke, async () => {
    await api(`/v1/links/${link.link_id}`, { method: "DELETE", token });
    li.remove();
  });
  li.append(revoke);
  return li;
}

async function showLinks(token) {
  const links = await api("/v1/links", { token });
  $("links").replaceChildren(...links.map((link) => linkItem(link, token)));
}

async function showDashboard({ token, user, device }) {
  const [usage, inbox] = await Promise.all([
    api("/v1/usage", { token }),
    api("/v1/mailbox/inbox", { token }),
    showLinks(token),
  ]);
  $("account").textContent = `User ${user} · device ${device}`;
  $("usage").textContent = JSON.stringify(usage, null, 2);
  $("inbox").replaceChildren(
    ...inbox.map((share) => item(`${share.share_id} · ${share.size_bytes} bytes · ${share.chunk_count} chunks`)),
  );
  onClick($("upload"), () => upload(token));
  $("dashboard").hidden = false;
}

async function upload(token) {
  const file = $("file").files[0];
  if (!file) throw new Error("Choose a file first.");
  const count = Math.ceil(file.size / CHUNK_SIZE);
  if (count === 0) throw new Error("Empty files cannot be shared.");
  const cipher = await getCrypto();
  const link = await api("/v1/links", {
    method: "POST",
    token,
    json: { size_bytes: file.size + count * TAG_BYTES, chunk_size: CHUNK_SIZE, chunk_count: count, cipher: CIPHER },
  });
  const path = `/v1/links/${link.link_id}`;
  const key = crypto.getRandomValues(new Uint8Array(32));
  try {
    const id = hexToBytes(link.link_id);
    for (let index = 0; index < count; index += 1) {
      say(`Encrypting and uploading… ${index + 1} of ${count}`);
      const part = file.slice(index * CHUNK_SIZE, (index + 1) * CHUNK_SIZE);
      const plain = new Uint8Array(await part.arrayBuffer());
      const sealed = cipher.encrypt(CIPHER, key, id, index, index + 1 === count, plain);
      if (typeof sealed === "number") throw new Error("The file could not be encrypted.");
      await api(`${path}/chunks/${index}`, { method: "PUT", token, bytes: sealed });
    }
    await api(`${path}/complete`, { method: "POST", token, json: {} });
  } catch (error) {
    // An unfinished link would count against the plan until it expires.
    await api(path, { method: "DELETE", token }).catch(() => {});
    throw error;
  }
  const name = toBase64Url(new TextEncoder().encode(file.name));
  $("created").textContent = `${location.origin}/l/${link.link_id}#k=${toBase64Url(key)}&n=${name}`;
  $("created").hidden = false;
  say("Link ready. Copy it now: it cannot be shown again.");
  await showLinks(token);
}

function showStored(stored) {
  $("forget").hidden = !stored;
  $("intro").textContent = stored
    ? "This browser remembers its device. Sign in, or enter another device's seed."
    : "Sign in with the seed of a device that is in your account.";
}

onClick($("signin"), async () => {
  const typed = $("seed").value.trim().toLowerCase();
  if (typed && !/^[0-9a-f]{128}$/.test(typed)) throw new Error("A device seed is 128 hex characters.");
  const seed = typed ? hexToBytes(typed) : await loadSeed();
  if (!seed) throw new Error("Enter a device seed.");
  say("Signing in…");
  const session = await authenticate(seed);
  if (typed) await saveSeed(seed);
  $("seed").value = "";
  showStored(true);
  await showDashboard(session);
  say("Signed in.");
});

onClick($("forget"), async () => {
  await forgetSeed();
  $("dashboard").hidden = true;
  showStored(false);
  say("This browser no longer has the device's key.");
});

loadSeed().then((seed) => showStored(seed !== null)).catch(() => showStored(false));
