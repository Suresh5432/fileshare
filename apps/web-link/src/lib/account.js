// What the web account does, without the page: signing in, the inbox, contacts, devices,
// links and the plan. A `session` is `{ token, user, device, seed, devices, contacts }`;
// the functions keep its `devices` and `contacts` up to date. `say` tells the user how a
// longer job goes, and `transfers` shows a file on its way.
import { api, getCrypto } from "./api.js";
import { contactDevices, readContactCode, withChain } from "./contacts.js";
import {
  accountDevices, approveJoin, callWasm, deviceIdentity, joinRequest, newAccount, newSeed, openShare, packChain,
  readJoinRequest, resealOp, revokeDevice, sealShare, toHex,
} from "./device.js";
import {
  forgetSeed, loadAccount, loadContacts, loadSeed, saveAccount, saveContacts, saveSeed,
} from "./keys.js";
import { openSink } from "./save.js";
import { hexToBytes, sanitizeName } from "./sharely-link-core.js";

const CHUNK_SIZE = 1024 * 1024;
/// Bytes the cipher adds to each chunk; the server counts ciphertext.
const TAG_BYTES = 16;
const CIPHER = 1;

const toBase64Url = (bytes) =>
  btoa(String.fromCharCode(...bytes)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");

// --- Joining and signing in -------------------------------------------------------

/// What this browser has stored: nothing (`null`), a device in an account, or one
/// waiting for approval, with the request to show for it.
export async function storedDevice() {
  const seed = await loadSeed();
  if (!seed) return null;
  const account = await loadAccount();
  if (!account || account.chain.length > 0) return { waiting: null };
  const { w: wasm } = await getCrypto();
  return {
    waiting: {
      request: joinRequest(wasm, seed, account.name, hexToBytes(account.user)),
      fingerprint: deviceIdentity(wasm, seed).fingerprint,
    },
  };
}

function deviceName(typed) {
  const name = typed.trim();
  if (!name) throw new Error("Give this browser a name.");
  return name;
}

/// Start an account with this browser as its first device. Returns its seed.
export async function createAccount(typedName) {
  const name = deviceName(typedName);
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
  return seed;
}

/// Make this browser a device that waits to be let into an account.
export async function askToJoin(typedUser, typedName) {
  const user = typedUser.trim().toLowerCase();
  if (!/^[0-9a-f]{64}$/.test(user)) throw new Error("An account ID is 64 hex characters.");
  const name = deviceName(typedName);
  const { w: wasm } = await getCrypto();
  const seed = newSeed();
  await saveSeed(seed);
  await saveAccount({ device: deviceIdentity(wasm, seed).id, user, name, chain: [] });
}

/// The seed of a device that was waiting, once the account lists it.
export async function finishJoining() {
  const [seed, account] = await Promise.all([loadSeed(), loadAccount()]);
  if (!(await refreshDevices(account.user, account.device))) {
    throw new Error("Not approved yet. Approve the request on your other device, then try again.");
  }
  return seed;
}

/// The seed to sign in with: the one typed, else the stored one.
export async function chooseSeed(typedSeed) {
  const typed = typedSeed.trim().toLowerCase();
  if (typed && !/^[0-9a-f]{128}$/.test(typed)) throw new Error("A device seed is 128 hex characters.");
  const seed = typed ? hexToBytes(typed) : await loadSeed();
  if (!seed) throw new Error("Enter a device seed.");
  return { seed, typed: Boolean(typed) };
}

export async function authenticate(seed) {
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

/// What tells contacts apart, whatever their names.
export const contactKey = ({ user, keys }) => user ?? keys;

/// The account's other devices, from the chain verified at sign-in.
export const others = (session) => session.devices.filter(({ id }) => id !== session.device);

/// Verify and keep a new contact.
export async function addContact(session, typedName, code) {
  const { w: wasm } = await getCrypto();
  const name = typedName.trim();
  if (!name) throw new Error("Give the contact a name.");
  const read = readContactCode(wasm, code);
  if (!read) throw new Error("That is not an account ID or a device key.");
  let contact = { name, ...read };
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
  return name;
}

export async function removeContact(session, contact) {
  const contacts = await loadContacts(session.user);
  await saveContacts(session.user, contacts.filter((one) => contactKey(one) !== contactKey(contact)));
}

/// Mark a contact as a favourite, or no longer.
export function favourContact(session, contact, favourite) {
  session.contacts = session.contacts.map((one) => (
    contactKey(one) === contactKey(contact) ? { ...one, favourite } : one));
  return saveContacts(session.user, session.contacts);
}

/// Keep the contacts in the order they were moved to.
export function orderContacts(session, contacts) {
  session.contacts = contacts;
  return saveContacts(session.user, contacts);
}

// --- The inbox --------------------------------------------------------------------

/// Refresh the session's devices and contacts, and return the files waiting, each with
/// its `sender`: `null` when it is not a contact, as then nothing tells who sent it.
export async function loadInbox(session) {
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
  return inbox.map((share, index) => ({ ...share, sender: from[index] }));
}

/// Fetch, verify, decrypt and save a file. Returns its name, and whether it is known to
/// be on disk; `null` when the user gave up on it.
export async function receive(share, session, { say, transfers }) {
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
  const transfer = transfers.start({ name, size: share.size_bytes, count: opened.count, direction: "received" });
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
    // The server deletes its copy once every recipient has the file, so only a file
    // known to be saved is reported right away.
    if (onDisk) await finishShare(share, session);
    return { name, onDisk };
  } catch (error) {
    if (!saved) transfer.end(error);
    await sink?.abort?.();
    if (error?.name === "AbortError") return null;
    throw error;
  }
}

/// Tell the server that this device has the file.
export const finishShare = (share, session) =>
  api(`/v1/mailbox/shares/${share.share_id}/downloaded`, { method: "POST", token: session.token });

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
  await loadInbox(session);
  return { before, after: session.devices };
}

/// Encrypt the account's stored notes and folders again for the devices it has now,
/// so a new device can read what was written before it joined, and what a removed
/// device wrote stays readable. Returns how many documents had changes this browser
/// could not read; those keep their old copies.
async function resendDocuments(session, { before, after }, say) {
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

/// After the chain changed: re-send documents, and return how it went, in words. The
/// change itself stands even if this part fails.
export async function finishDeviceChange(session, change, done, say) {
  let incomplete;
  try {
    incomplete = await resendDocuments(session, change, say);
  } catch {
    incomplete = 1;
  }
  return incomplete === 0 ? done
    : `${done} Some notes could not be sent from here: open Notes in Sharely on another device to send them.`;
}

export async function removeDevice(session, id) {
  const { w: wasm } = await getCrypto();
  return extendChain(session, "That device is no longer in the account.",
    (chain) => revokeDevice(wasm, session.seed, chain, hexToBytes(id)));
}

/// Read a join request, as `{ text, name, fingerprint }`. The text is kept as checked:
/// editing the box afterwards does not change what is approved.
export async function readRequest(session, typed) {
  const { w: wasm } = await getCrypto();
  const text = typed.trim();
  const asked = readJoinRequest(wasm, text);
  if (!asked) throw new Error("That is not a join request.");
  if (asked.user !== session.user) throw new Error("That request is for another account.");
  return { text, name: asked.name, fingerprint: asked.fingerprint };
}

export async function approveRequest(session, { text }) {
  const { w: wasm } = await getCrypto();
  return extendChain(session, "That device cannot be added: it is, or was, already in the account.",
    (chain) => approveJoin(wasm, session.seed, chain, text));
}

// --- Sending ----------------------------------------------------------------------

/// The chosen file and how it is cut into chunks. `size` is its ciphertext size.
function chosenFile(file) {
  if (!file) throw new Error("Choose a file first.");
  const count = Math.ceil(file.size / CHUNK_SIZE);
  if (count === 0) throw new Error("Empty files cannot be shared.");
  return { file, count, size: file.size + count * TAG_BYTES };
}

/// Encrypt and upload every chunk under `path`, then complete it. On failure the
/// upload is deleted: unfinished, it would count against the plan until it expires.
async function uploadChunks({ file, count }, { path, id, key, token }, { say, transfers }) {
  const cipher = await getCrypto();
  const transfer = transfers.start({ name: file.name, size: file.size, count, direction: "sent" });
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

export const listLinks = (token) => api("/v1/links", { token });
export const revokeLink = (token, id) => api(`/v1/links/${id}`, { method: "DELETE", token });

/// Upload a file behind a new link, and return the link, key included. It lasts `days`,
/// or until its first download when `once`.
export async function createLink(token, file, { days, once }, show) {
  const chosen = chosenFile(file);
  const link = await api("/v1/links", {
    method: "POST",
    token,
    json: {
      size_bytes: chosen.size, chunk_size: CHUNK_SIZE, chunk_count: chosen.count, cipher: CIPHER,
      expires_days: days, ...(once && { max_downloads: 1 }),
    },
  });
  const key = crypto.getRandomValues(new Uint8Array(32));
  await uploadChunks(chosen, { path: `/v1/links/${link.link_id}`, id: hexToBytes(link.link_id), key, token }, show);
  const name = toBase64Url(new TextEncoder().encode(chosen.file.name));
  return `${location.origin}/l/${link.link_id}#k=${toBase64Url(key)}&n=${name}`;
}

/// Send a file to the contact with the key `to`, or to the account's other devices when
/// it is empty. Returns who got it, in words.
export async function send(session, file, to, show) {
  const chosen = chosenFile(file);
  const { w: wasm } = await getCrypto();
  // A device removed since sign-in must not receive the file.
  await loadInbox(session);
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
  await uploadChunks(chosen, { path, id, key, token: session.token }, show);
  return receivers;
}

// --- The plan ---------------------------------------------------------------------
// Paying and managing a subscription happen on the payment provider's own pages,
// which the page only opens. They send the user back here with `?billing=`.

export async function loadPlan(token) {
  const [entitlement, options, usage] = await Promise.all([
    api("/billing/entitlement", { token }),
    api("/billing/purchase-options", { token }),
    api("/v1/usage", { token }),
  ]);
  return { entitlement, usage, sold: Boolean(options.stripe) };
}

/// The provider's payment page, or `null` if the account already has a subscription.
export async function checkoutPage(token) {
  try {
    return (await api("/billing/checkout-session", { method: "POST", token })).url;
  } catch (error) {
    if (error.status === 409) return null;
    throw error;
  }
}

export async function billingPage(token) {
  try {
    return (await api("/billing/portal-session", { method: "POST", token })).url;
  } catch (error) {
    if (error.status !== 404) throw error;
    throw new Error("This plan was not bought by card. Manage it in the app store you bought it from.");
  }
}
