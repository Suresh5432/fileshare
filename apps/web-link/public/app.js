// The web account dashboard at /l/dashboard. It joins an account as a new device,
// or signs in as one already in it, exchanges files with the account's other
// devices and with contacts through the mailbox, adds and removes devices, and
// manages share links.
import {
  accountDevices, approveJoin, callWasm, deviceIdentity, joinRequest, newAccount, newSeed, openShare, packChain,
  readJoinRequest, resealOp, revokeDevice, sealShare, toHex,
} from "./device.js";
import { billingReturn, isPaid, limitsText, planText, usageRows } from "./plan.js";
import { contactDevices, readContactCode, withChain } from "./contacts.js";
import { drawQr } from "./qr.js";
import { collapse } from "./motion.js";
import { showPeople, startTransfer } from "./shell.js";
import { openSink } from "./save.js";
import { formatBytes, hexToBytes, loadCrypto, sanitizeName } from "./sharely-link-core.js";

const CHUNK_SIZE = 1024 * 1024;
/// Bytes the cipher adds to each chunk; the server counts ciphertext.
const TAG_BYTES = 16;
const CIPHER = 1;

const $ = (id) => document.getElementById(id);
const toBase64Url = (bytes) =>
  btoa(String.fromCharCode(...bytes)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");

let cryptoModule;
async function getCrypto() {
  cryptoModule ??= loadCrypto(await (await fetch("/l/assets/sharely_link.wasm")).arrayBuffer());
  return cryptoModule;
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

// The account this device is in: `{ device, user, chain }`. `chain` holds the
// verified chain entries in hex, and is empty while the device waits for approval.
const loadAccount = async (device) => {
  const account = await withKeys("readonly", (keys) => request(keys.get("account")));
  return account && (!device || account.device === device) ? account : null;
};
const saveAccount = (account) => withKeys("readwrite", async (keys) => { keys.put(account, "account"); });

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
    const error = new Error(problem?.error ?? `The server answered ${response.status}.`);
    error.status = response.status;
    throw error;
  }
  if (response.status === 204) return null;
  const type = response.headers.get("content-type") ?? "";
  if (type.startsWith("application/octet-stream")) return new Uint8Array(await response.arrayBuffer());
  return type.startsWith("application/json") ? response.json() : null;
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
  return { token: session.token, user: session.user_id, device, seed };
}

/// Fetch the account's chain and return its active devices. The chain must be
/// genuine for the account and extend the one kept from last time.
async function refreshDevices(user, device) {
  const { w: wasm } = await getCrypto();
  const cached = (await loadAccount(device))?.chain ?? [];
  const { chain } = await api(`/v1/accounts/${user}/chain`);
  const devices = accountDevices(wasm, hexToBytes(user), packChain(cached), packChain(chain));
  if (!devices) throw new Error("The server's list of this account's devices could not be verified.");
  if (!devices.some(({ id }) => id === device)) return null;
  await saveAccount({ device, user, chain });
  return devices;
}

// --- Contacts ---------------------------------------------------------------------
// Kept in this browser only, for each account, and forgotten with its key.

const loadContacts = async (user) =>
  (await withKeys("readonly", (keys) => request(keys.get(`contacts-${user}`)))) ?? [];
const saveContacts = (user, contacts) =>
  withKeys("readwrite", async (keys) => { keys.put(contacts, `contacts-${user}`); });

/// Fetch the chains of the account contacts among `wanted` and keep the genuine ones.
/// A contact whose chain cannot be fetched or verified keeps the devices it had.
async function refreshContacts(session, wanted) {
  const { w: wasm } = await getCrypto();
  const fresh = await Promise.all(wanted.filter(({ user }) => user).map(async (contact) => {
    const answer = await api(`/v1/accounts/${contact.user}/chain`).catch(() => null);
    return answer && withChain(wasm, contact, answer.chain);
  }));
  const contacts = (await loadContacts(session.user))
    .map((contact) => fresh.find((one) => one && one.user === contact.user) ?? contact);
  await saveContacts(session.user, contacts);
  return contacts;
}

/// The own device or contact's device with this id, as `{ device, name, contact }`.
function findSender(wasm, session, id) {
  const own = session.devices.find((device) => device.id === id);
  if (own) return { device: own, name: own.name };
  for (const contact of session.contacts) {
    const device = contactDevices(wasm, contact).find((one) => one.id === id);
    if (device) return { device, name: contact.name, contact };
  }
  return null;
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
      if (error?.name === "AbortError") say("Cancelled.");
      else say(error?.message || "Something went wrong. Try again.", true);
    } finally {
      button.disabled = false;
    }
  };
}

function item(text) {
  const li = document.createElement("li");
  const words = document.createElement("span");
  words.className = "words";
  words.textContent = text;
  li.append(words);
  return li;
}

function linkItem(link, token) {
  const li = item(`${link.link_id} · ${formatBytes(link.size_bytes)} · ${link.completed ? "ready" : "pending"} `);
  const revoke = document.createElement("button");
  revoke.type = "button";
  revoke.textContent = "Revoke";
  onClick(revoke, async () => {
    await api(`/v1/links/${link.link_id}`, { method: "DELETE", token });
    await collapse(li);
  });
  li.append(revoke);
  return li;
}

async function showLinks(token) {
  const links = await api("/v1/links", { token });
  $("links").replaceChildren(...links.map((link) => linkItem(link, token)));
}

/// The account's other devices, from the chain verified at sign-in.
const others = (session) => session.devices.filter(({ id }) => id !== session.device);

async function receive(share, session, li) {
  const cipher = await getCrypto();
  let sender = findSender(cipher.w, session, share.sender_device);
  if (sender?.contact) {
    // The contact may have removed the device since the inbox was shown.
    session.contacts = await refreshContacts(session, [sender.contact]);
    sender = findSender(cipher.w, session, share.sender_device);
  }
  if (!sender) throw new Error("The device that sent this is no longer one of your contact's.");
  const { header } = await api(`/v1/mailbox/shares/${share.share_id}`, { token: session.token });
  const id = hexToBytes(share.share_id);
  const opened = openShare(cipher.w, hexToBytes(header), id, session.seed, sender.device);
  if (!opened) throw new Error("This file could not be verified, so it was not opened.");
  const name = sanitizeName(opened.name);
  // Asked for only once the first chunk is verified.
  let sink;
  let saved = false;
  const transfer = startTransfer({ name, size: share.size_bytes, count: opened.count, direction: "received" });
  try {
    for (let index = 0; index < opened.count; index += 1) {
      await transfer.step(index);
      say(`Downloading and decrypting… ${index + 1} of ${opened.count}`);
      const isLast = index + 1 === opened.count;
      const sealed = await api(`/v1/mailbox/shares/${share.share_id}/chunks/${index}`, { token: session.token });
      const plain = cipher.decrypt(CIPHER, opened.key, id, index, isLast, sealed);
      const whole = typeof plain !== "number" && plain.length > 0 && plain.length <= opened.chunkSize
        && (isLast || plain.length === opened.chunkSize);
      if (!whole) throw new Error("The file is damaged and was not saved.");
      sink ??= await openSink(name);
      await sink.write(plain);
    }
    sink ??= await openSink(name);
    const onDisk = await sink.finish();
    sink = null;
    transfer.end();
    saved = true;
    if (onDisk) {
      await finishShare(share, session, li);
      say(`Saved ${name}.`);
    } else {
      // The server deletes its copy once every recipient has the file, so wait
      // for the user to say the download arrived.
      li.querySelector(".done").hidden = false;
      say(`${name} is in your downloads. Remove it from the inbox once you have it.`);
    }
  } catch (error) {
    if (!saved) transfer.end(error);
    await sink?.abort?.();
    if (error?.name === "AbortError") say("");
    else throw error;
  }
}

async function finishShare(share, session, li) {
  await api(`/v1/mailbox/shares/${share.share_id}/downloaded`, { method: "POST", token: session.token });
  await collapse(li);
  $("inbox-empty").hidden = $("inbox").children.length > 0;
}

function inboxItem(share, session, sender) {
  const li = item(`From ${sender?.name || "someone who is not a contact"} · ${formatBytes(share.size_bytes)} `);
  li.dataset.share = share.share_id;
  if (!sender) {
    // Without the sender's keys there is no telling who sent it.
    li.append("Add the sender under Contacts to open it.");
    return li;
  }
  const save = document.createElement("button");
  save.type = "button";
  save.className = "save";
  save.textContent = "Save";
  onClick(save, () => receive(share, session, li));
  const done = document.createElement("button");
  done.type = "button";
  done.className = "done";
  done.textContent = "Remove from inbox";
  done.hidden = true;
  onClick(done, () => finishShare(share, session, li));
  li.append(save, done);
  return li;
}

async function showInbox(session) {
  const devices = await refreshDevices(session.user, session.device);
  if (!devices) throw new Error("This browser is no longer in the account.");
  session.devices = devices;
  const inbox = await api("/v1/mailbox/inbox", { token: session.token });
  const { w: wasm } = await getCrypto();
  session.contacts = await loadContacts(session.user);
  const senders = () => inbox.map((share) => findSender(wasm, session, share.sender_device));
  // A contact may have sent it from a device added since.
  if (senders().includes(null)) session.contacts = await refreshContacts(session, session.contacts);
  const from = senders();
  $("inbox").replaceChildren(...inbox.map((share, index) => inboxItem(share, session, from[index])));
  $("inbox-empty").hidden = inbox.length > 0;
  $("devices").replaceChildren(...session.devices.map((device) => deviceItem(device, session)));
  showContacts(session);
}

function showContacts(session) {
  $("contacts").replaceChildren(...session.contacts.map((contact) => contactItem(contact, session)));
  $("contacts-empty").hidden = session.contacts.length > 0;
  $("contacts").onorder = () => {
    const order = [...$("contacts").children].map((li) => li.dataset.contact);
    const place = (contact) => order.indexOf(contactKey(contact));
    session.contacts.sort((a, b) => place(a) - place(b));
    showRecipients(session);
    saveContacts(session.user, session.contacts).catch(() => say("The new order could not be saved.", true));
  };
  showRecipients(session);
}

/// The devices and contacts a file can be sent to.
function showRecipients(session) {
  const chosen = $("send-to").value;
  const option = (label, value) => new Option(label, value, false, value === chosen);
  $("send-to").replaceChildren(
    ...(others(session).length > 0 ? [option("My other devices", "")] : []),
    ...session.contacts.map((contact) => option(contact.name, contactKey(contact))),
  );
  const nobody = $("send-to").options.length === 0;
  $("send").hidden = nobody;
  $("send-to-row").hidden = nobody;
  $("send-to-nobody").hidden = !nobody;
  showPeople();
}

/// What tells contacts apart, whatever their names.
const contactKey = ({ user, keys }) => user ?? keys;

function contactItem(contact, session) {
  const li = item(`${contact.name} `);
  li.dataset.contact = contactKey(contact);
  const grip = document.createElement("span");
  grip.className = "grip";
  grip.tabIndex = 0;
  grip.setAttribute("role", "button");
  grip.setAttribute("aria-label", `Move ${contact.name}: drag, or press the up and down arrows`);
  li.prepend(grip);
  const remove = document.createElement("button");
  remove.type = "button";
  remove.textContent = "Remove";
  onClick(remove, async () => {
    const contacts = await loadContacts(session.user);
    await saveContacts(session.user, contacts.filter((one) => contactKey(one) !== contactKey(contact)));
    await collapse(li);
    await showInbox(session);
  });
  li.append(remove);
  return li;
}

async function addContact(session) {
  const { w: wasm } = await getCrypto();
  const name = $("contact-name").value.trim();
  if (!name) throw new Error("Give the contact a name.");
  const code = readContactCode(wasm, $("contact-code").value);
  if (!code) throw new Error("That is not an account ID or a device key.");
  let contact = { name, ...code };
  if (contact.user) {
    const { chain } = await api(`/v1/accounts/${contact.user}/chain`);
    contact = withChain(wasm, contact, chain);
    if (!contact) throw new Error("The server's list of that account's devices could not be verified.");
  }
  const contacts = await loadContacts(session.user);
  // Each device belongs to one contact, so a file has one sender.
  const known = new Set([...session.devices, ...contacts.flatMap((one) => contactDevices(wasm, one))].map(({ id }) => id));
  if (contacts.some((one) => contactKey(one) === contactKey(contact))
    || contactDevices(wasm, contact).some(({ id }) => known.has(id))) {
    throw new Error("That is already one of your devices or contacts.");
  }
  await saveContacts(session.user, [...contacts, contact]);
  $("contact-name").value = "";
  $("contact-code").value = "";
  await showInbox(session);
  say(`${name} was added.`);
}

// --- The account's devices --------------------------------------------------------

/// Sign a chain entry with `sign(packedChain)` on top of the server's newest chain,
/// and store it there. Returns the devices before and after.
async function extendChain(session, refusal, sign) {
  const before = await refreshDevices(session.user, session.device);
  if (!before) throw new Error("This browser is no longer in the account.");
  const { chain } = await loadAccount(session.device);
  const entry = sign(packChain(chain));
  if (!entry) throw new Error(refusal);
  await api(`/v1/accounts/${session.user}/chain`, { method: "PUT", json: { chain: [...chain, entry] } });
  await showInbox(session);
  return { before, after: session.devices };
}

/// Encrypt the account's stored notes and folders again for the devices it has now,
/// so a new device can read what was written before it joined, and what a removed
/// device wrote stays readable. Returns how many documents had changes this browser
/// could not read; those keep their old copies.
async function resendDocuments(session, { before, after }) {
  const { w: wasm } = await getCrypto();
  const { token, seed } = session;
  const { docs } = await api("/v1/sync/changes?after=0", { token });
  let incomplete = 0;
  for (const [index, { doc_id: id, latest_seq: latest }] of docs.entries()) {
    say(`Sending notes and folders to the account's devices… ${index + 1} of ${docs.length}`);
    const path = `/v1/sync/docs/${id}/ops`;
    let unread = false;
    let held = null;
    let seen = 0;
    // Only up to `latest`: past it are the copies this loop adds.
    for (let more = true; more && seen < latest;) {
      const page = await api(`${path}?after=${seen}`, { token });
      for (const { seq, op } of page.ops.filter(({ seq }) => seq <= latest)) {
        const item = resealOp(wasm, { seed, doc: hexToBytes(id), item: hexToBytes(op), senders: before, recipients: after });
        if (item) {
          if (held) await api(path, { method: "POST", token, bytes: held });
          held = item;
        } else {
          unread = true;
        }
        seen = seq;
      }
      more = page.more;
    }
    // The last copy replaces the originals, but only when every one was copied.
    if (held) await api(unread ? path : `${path}?snapshot_through=${seen}`, { method: "POST", token, bytes: held });
    if (unread) incomplete += 1;
  }
  return incomplete;
}

/// After the chain changed: re-send documents, and say how it went. The change
/// itself stands even if this part fails.
async function finishDeviceChange(session, devices, done) {
  let incomplete;
  try {
    incomplete = await resendDocuments(session, devices);
  } catch {
    incomplete = 1;
  }
  say(incomplete === 0 ? done
    : `${done} Some notes could not be sent from here: open Notes in Sharely on another device to send them.`);
}

function deviceItem({ id, name }, session) {
  if (id === session.device) return item(`${name} (this browser)`);
  const li = item(`${name} `);
  li.dataset.device = id;
  const remove = document.createElement("button");
  remove.type = "button";
  remove.textContent = "Remove";
  onClick(remove, async () => {
    if (!remove.dataset.sure) {
      remove.dataset.sure = "yes";
      remove.textContent = "Remove for good";
      say(`${name} will be signed out and cannot be added again with the same key. What it already received stays on it.`);
      return;
    }
    const { w: wasm } = await getCrypto();
    const devices = await extendChain(session, "That device is no longer in the account.",
      (chain) => revokeDevice(wasm, session.seed, chain, hexToBytes(id)));
    await collapse(li);
    await finishDeviceChange(session, devices, `${name} was removed.`);
  });
  li.append(remove);
  return li;
}

async function checkRequest(session) {
  $("approve-form").hidden = true;
  const { w: wasm } = await getCrypto();
  // Kept as checked: editing the box afterwards does not change what is approved.
  const text = $("approve-request").value.trim();
  const asked = readJoinRequest(wasm, text);
  if (!asked) throw new Error("That is not a join request.");
  if (asked.user !== session.user) throw new Error("That request is for another account.");
  $("approve-name").textContent = asked.name;
  $("approve-fingerprint").textContent = asked.fingerprint;
  onClick($("approve"), async () => {
    const devices = await extendChain(session, "That device cannot be added: it is, or was, already in the account.",
      (chain) => approveJoin(wasm, session.seed, chain, text));
    $("approve-form").hidden = true;
    $("approve-request").value = "";
    await finishDeviceChange(session, devices, `${asked.name} was added. Finish joining on that device.`);
  });
  $("approve-form").hidden = false;
  say("");
}

// --- The plan ---------------------------------------------------------------------
// Paying and managing a subscription happen on the payment provider's own pages,
// which this page only opens. They send the user back here with `?billing=`.

function usageItem({ label, used, limit, text }) {
  const li = item(`${label}: ${text}`);
  if (limit === null) return li;
  const bar = document.createElement("progress");
  bar.max = Math.max(limit, 1);
  bar.value = Math.min(used, bar.max);
  bar.setAttribute("aria-label", label);
  li.append(bar);
  return li;
}

/// Show the plan and usage, and return whether the plan is a paid one.
async function showPlan(token) {
  const [entitlement, options, usage] = await Promise.all([
    api("/billing/entitlement", { token }),
    api("/billing/purchase-options", { token }),
    api("/v1/usage", { token }),
  ]);
  const paid = isPaid(entitlement);
  $("plan").textContent = planText(entitlement);
  $("usage").replaceChildren(...usageRows(usage).map(usageItem));
  $("limits").textContent = limitsText(usage);
  // A server without a card provider sells nothing here.
  $("upgrade").hidden = paid || !options.stripe;
  $("manage").hidden = !paid || !options.stripe;
  return paid;
}

async function upgrade(token) {
  try {
    const { url } = await api("/billing/checkout-session", { method: "POST", token });
    location.assign(url);
  } catch (error) {
    if (error.status !== 409) throw error;
    // Bought on another device since this page loaded.
    await showPlan(token);
    say("This account already has a subscription.");
  }
}

async function manageBilling(token) {
  try {
    const { url } = await api("/billing/portal-session", { method: "POST", token });
    location.assign(url);
  } catch (error) {
    if (error.status !== 404) throw error;
    throw new Error("This plan was not bought by card. Manage it in the app store you bought it from.");
  }
}

/// After a payment the provider tells the server separately, usually within
/// seconds, so check for a while before asking the user to come back.
async function awaitPaidPlan(token) {
  for (let attempt = 0; attempt < 20; attempt += 1) {
    // The user may have forgotten the device meanwhile.
    if ($("dashboard").hidden) return;
    if (await showPlan(token)) {
      say("Thank you. Your paid plan is active.");
      return;
    }
    // Said once, so it does not cover what other buttons report.
    if (attempt === 0) say("Signed in. Waiting for the payment to be confirmed…");
    await new Promise((resolve) => setTimeout(resolve, 3000));
  }
  say("The payment is not confirmed yet. If you completed it, sign in again in a few minutes.");
}

async function showDashboard(session) {
  const { token, user, device } = session;
  await Promise.all([
    showPlan(token),
    showInbox(session),
    showLinks(token),
  ]);
  $("account").textContent = `User ${user} · device ${device}`;
  onClick($("refresh"), () => showInbox(session));
  onClick($("upload"), () => createLink(token));
  onClick($("send"), () => send(session));
  onClick($("add-contact"), () => addContact(session));
  drawQr((await getCrypto()).w, $("account-qr"), user);
  onClick($("check"), () => checkRequest(session));
  onClick($("upgrade"), () => upgrade(token));
  onClick($("manage"), () => manageBilling(token));
  $("dashboard").hidden = false;
}

/// The chosen file and how it is cut into chunks. `size` is its ciphertext size.
function chosenFile() {
  const file = $("file").files[0];
  if (!file) throw new Error("Choose a file first.");
  const count = Math.ceil(file.size / CHUNK_SIZE);
  if (count === 0) throw new Error("Empty files cannot be shared.");
  return { file, count, size: file.size + count * TAG_BYTES };
}

/// Encrypt and upload every chunk under `path`, then complete it. On failure the
/// upload is deleted: unfinished, it would count against the plan until it expires.
async function uploadChunks({ file, count }, { path, id, key, token }) {
  const cipher = await getCrypto();
  const transfer = startTransfer({ name: file.name, size: file.size, count, direction: "sent" });
  try {
    for (let index = 0; index < count; index += 1) {
      await transfer.step(index);
      say(`Encrypting and uploading… ${index + 1} of ${count}`);
      const part = file.slice(index * CHUNK_SIZE, (index + 1) * CHUNK_SIZE);
      const plain = new Uint8Array(await part.arrayBuffer());
      const sealed = cipher.encrypt(CIPHER, key, id, index, index + 1 === count, plain);
      if (typeof sealed === "number") throw new Error("The file could not be encrypted.");
      await api(`${path}/chunks/${index}`, { method: "PUT", token, bytes: sealed });
    }
    await transfer.step(count);
    await api(`${path}/complete`, { method: "POST", token, json: {} });
    transfer.end();
  } catch (error) {
    transfer.end(error);
    await api(path, { method: "DELETE", token }).catch(() => {});
    throw error;
  }
}

async function createLink(token) {
  const chosen = chosenFile();
  const link = await api("/v1/links", {
    method: "POST",
    token,
    json: { size_bytes: chosen.size, chunk_size: CHUNK_SIZE, chunk_count: chosen.count, cipher: CIPHER },
  });
  const key = crypto.getRandomValues(new Uint8Array(32));
  await uploadChunks(chosen, { path: `/v1/links/${link.link_id}`, id: hexToBytes(link.link_id), key, token });
  const name = toBase64Url(new TextEncoder().encode(chosen.file.name));
  const url = `${location.origin}/l/${link.link_id}#k=${toBase64Url(key)}&n=${name}`;
  $("created").textContent = url;
  $("created").hidden = false;
  await offerLink(url, chosen.file.name);
  say("Link ready. Copy it now: it cannot be shown again.");
  await showLinks(token);
}

/// Ways to get a new link onto another device: a QR code to scan, the clipboard,
/// and the system's share sheet where the browser has one.
async function offerLink(url, fileName) {
  drawQr((await getCrypto()).w, $("created-qr"), url);
  onClick($("copy-link"), async () => {
    await navigator.clipboard.writeText(url);
    say("Link copied.");
  });
  $("share-link").hidden = typeof navigator.share !== "function";
  onClick($("share-link"), async () => {
    try {
      await navigator.share({ title: fileName, url });
    } catch (error) {
      // Closing the share sheet is not a failure.
      if (error?.name !== "AbortError") throw error;
    }
  });
  $("created-tools").hidden = false;
}

async function send(session) {
  const chosen = chosenFile();
  const { w: wasm } = await getCrypto();
  const to = $("send-to").value;
  // A device removed since sign-in must not receive the file.
  await showInbox(session);
  let recipients = others(session);
  let receivers = recipients.map(({ name }) => name).join(", ");
  if (to) {
    const chosenContact = (contacts) => contacts.find((one) => contactKey(one) === to);
    session.contacts = await refreshContacts(session, [chosenContact(session.contacts)].filter(Boolean));
    const contact = chosenContact(session.contacts);
    if (!contact) throw new Error("That contact was removed.");
    recipients = contactDevices(wasm, contact);
    receivers = contact.name;
  }
  if (recipients.length === 0) throw new Error("There is no device to send to.");
  const id = crypto.getRandomValues(new Uint8Array(16));
  const key = crypto.getRandomValues(new Uint8Array(32));
  const header = sealShare(wasm, {
    seed: session.seed, id, key, recipients, name: chosen.file.name, chunkSize: CHUNK_SIZE, count: chosen.count,
  });
  if (!header) throw new Error("The file could not be encrypted.");
  const path = `/v1/mailbox/shares/${toHex(id)}`;
  await api(path, { method: "PUT", token: session.token, json: { header: toHex(header), size_bytes: chosen.size } });
  await uploadChunks(chosen, { path, id, key, token: session.token });
  say(`Sent ${chosen.file.name} to ${receivers}.`);
}

// --- Joining and signing in -------------------------------------------------------

const JOIN_INTRO = "Add this browser to your account, start a new one, or sign in with the seed of a device already in it.";

/// Show what the stored key allows: joining, waiting for approval, or signing in.
async function showStored() {
  const seed = await loadSeed();
  const account = seed && (await loadAccount());
  const waiting = Boolean(account && account.chain.length === 0);
  // Filled in before the form is shown, so it never appears empty.
  if (waiting) {
    const { w: wasm } = await getCrypto();
    $("request").value = joinRequest(wasm, seed, account.name, hexToBytes(account.user));
    $("fingerprint").textContent = deviceIdentity(wasm, seed).fingerprint;
    drawQr(wasm, $("request-qr"), $("request").value);
  }
  $("forget").hidden = !seed;
  $("join-form").hidden = Boolean(seed);
  $("request-form").hidden = !waiting;
  $("signin-form").hidden = waiting;
  $("intro").textContent = waiting
    ? "Approve this browser on a device already in the account."
    : seed
      ? "This browser remembers its device. Sign in, or enter another device's seed."
      : JOIN_INTRO;
}

async function signIn(seed) {
  say("Signing in…");
  const session = await authenticate(seed);
  await showDashboard(session);
  say("Signed in.");
  if (returned === "done") {
    returned = null;
    // Not awaited: the rest of the page is usable meanwhile.
    awaitPaidPlan(session.token).catch((error) => say(error.message, true));
  }
}

function deviceName() {
  const name = $("device-name").value.trim();
  if (!name) throw new Error("Give this browser a name.");
  return name;
}

onClick($("create"), async () => {
  const name = deviceName();
  const { w: wasm } = await getCrypto();
  const seed = newSeed();
  const { user, entry } = newAccount(wasm, seed, name);
  // Stored first: an account whose only key was lost could never be used.
  await saveSeed(seed);
  await saveAccount({ device: deviceIdentity(wasm, seed).id, user, name, chain: [entry] });
  try {
    await api("/v1/accounts", { method: "POST", json: { chain: [entry] } });
  } catch (error) {
    await forgetSeed();
    throw error;
  }
  await showStored();
  await signIn(seed);
  say("Account created. Add a second device soon: if this browser's data is cleared, nothing else can open the account.");
});

onClick($("join"), async () => {
  const user = $("user").value.trim().toLowerCase();
  if (!/^[0-9a-f]{64}$/.test(user)) throw new Error("An account ID is 64 hex characters.");
  const name = deviceName();
  const { w: wasm } = await getCrypto();
  const seed = newSeed();
  await saveSeed(seed);
  await saveAccount({ device: deviceIdentity(wasm, seed).id, user, name, chain: [] });
  await showStored();
  say("");
});

onClick($("finish"), async () => {
  const [seed, account] = await Promise.all([loadSeed(), loadAccount()]);
  if (!(await refreshDevices(account.user, account.device))) {
    throw new Error("Not approved yet. Approve the request on your other device, then try again.");
  }
  await showStored();
  await signIn(seed);
});

onClick($("signin"), async () => {
  const typed = $("seed").value.trim().toLowerCase();
  if (typed && !/^[0-9a-f]{128}$/.test(typed)) throw new Error("A device seed is 128 hex characters.");
  const seed = typed ? hexToBytes(typed) : await loadSeed();
  if (!seed) throw new Error("Enter a device seed.");
  await signIn(seed);
  if (typed) await saveSeed(seed);
  $("seed").value = "";
  await showStored();
});

onClick($("forget"), async () => {
  await forgetSeed();
  $("dashboard").hidden = true;
  await showStored();
  say("This browser no longer has the device's key.");
});

let returned = billingReturn(location.search);
if (returned) {
  // Drop the parameter, so a reload or a bookmark does not repeat the message.
  history.replaceState(null, "", location.pathname);
  say(returned === "done"
    ? "Payment finished. Sign in to see your plan here; the apps show it too."
    : "The payment was cancelled. Your plan has not changed.");
}

showStored().catch(() => say("This browser does not allow storage, so it cannot keep a device key.", true));
