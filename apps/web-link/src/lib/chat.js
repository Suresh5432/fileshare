// Messages between friends and in groups (ADR 0017). Each is sealed like a file for a
// mailbox, to the devices of everyone in the chat, and signed by the one that wrote it.
// A file goes through the mailbox; its message names it. No DOM here.
//
// A chat's key is a friend's user id, or `group:` and the group's id, as in "Send to".
import { CIPHER, findSender, refreshContacts, refreshDevices } from "./account.js";
import { api, getCrypto } from "./api.js";
import { contactDevices, withChain } from "./contacts.js";
import { openShare, sealShare, toHex } from "./device.js";
import { loadPeople, personName } from "./people.js";
import { hexToBytes, sanitizeName } from "./sharely-link-core.js";
import { isSticker, stickerText } from "./stickers.js";

export const MOST_LETTERS = 4000;
/// What the header calls every message, so that none passes for a file, or a file for one.
const NAME = "sharely-chat";
/// And what sets up a direct connection (`chat-direct.js`).
export const SIGNAL = "sharely-chat-signal";
const MOST_BYTES = 16 * 1024;

const place = (key) => (key.startsWith("group:") ? { group: key.slice("group:".length) } : { friend: key });
export const keyOf = ({ friend, group }) => friend ?? `group:${group}`;

/// Whether this account can write there: to friends, and in groups it joined.
export const hasChat = ({ people, groups }, key) =>
  people.some((one) => one.state === "friend" && one.user_id === key)
  || groups.some((one) => one.accepted && `group:${one.group_id}` === key);

export async function loadChats(session) {
  const { chats, stun_urls: stun, shows_seen: seen, shows_online: online } = await api("/v1/chat", { token: session.token });
  session.stun = stun;
  const listed = {};
  for (const one of chats) {
    const key = keyOf(one);
    // What was said last, for the list.
    listed[key] = { newest: one.newest, unread: one.unread, seen: one.seen, online: one.online, lastOnline: one.last_online, last: one.last && await openMessage(session, key, one.last).catch(() => null) };
  }
  return { chats: listed, shown: { seen, online } };
}

/// The device that wrote a message, if it belongs to who the server says wrote it.
async function writer(wasm, session, { sender, sender_device: id }) {
  if (sender === session.user) return session.devices.find((device) => device.id === id) ?? null;
  const known = findSender(wasm, session, id);
  if (known?.contact?.user === sender) return known.device;
  // A new device of theirs, or someone who left the group: their verified chain tells.
  session.writers ??= new Map();
  if (!session.writers.has(id)) {
    const { chain } = await api(`/v1/accounts/${sender}/chain`);
    const contact = session.contacts.find(({ user }) => user === sender) ?? { name: "", user: sender, chain: [] };
    const checked = withChain(wasm, contact, chain);
    session.writers.set(id, (checked && contactDevices(wasm, checked).find((one) => one.id === id)) ?? null);
  }
  return session.writers.get(id);
}

/// What a decrypted message says, or null. It names the chat it was written for, so the
/// server cannot show it in another.
export function readContent(plain, { key, me, sender }) {
  let content;
  try {
    content = JSON.parse(new TextDecoder().decode(plain));
  } catch {
    return null;
  }
  // When it was written; the server only knows when it got there.
  const at = Number.isSafeInteger(content?.at) && content.at > 0 ? { at: content.at } : {};
  const expected = key.startsWith("group:") || sender === me ? key : me;
  if (content?.to !== expected) return null;
  const { text, sticker, file } = content;
  if (typeof text === "string" && text) return { ...at, text: text.slice(0, MOST_LETTERS) };
  if (isSticker(sticker)) return { ...at, sticker };
  if (typeof file?.name === "string" && Number.isSafeInteger(file.size) && file.size > 0 && Array.isArray(file.shares)) {
    return { ...at, file: { name: sanitizeName(file.name), size: file.size, shares: file.shares.filter((id) => typeof id === "string") } };
  }
  return null;
}

/// Open what `sealFor` made under this name: `{ plain, device }`, or null unless it is
/// genuine and from who the server says.
async function unlock(cipher, session, name, sealed) {
  const device = await writer(cipher.w, session, sealed).catch(() => null);
  const share = hexToBytes(sealed.message_id);
  const opened = device && openShare(cipher.w, hexToBytes(sealed.header), share, session.seed, device);
  if (opened?.name !== name || opened.count !== 1) return null;
  const plain = cipher.decrypt(CIPHER, opened.key, share, 0, true, hexToBytes(sealed.body));
  return typeof plain === "number" ? null : { plain, device };
}

/// The same, with what it holds as `content`.
export async function openSealed(session, name, sealed) {
  const opened = await unlock(await getCrypto(), session, name, sealed);
  try {
    return opened && { device: opened.device, content: JSON.parse(new TextDecoder().decode(opened.plain)) };
  } catch {
    return null;
  }
}

export async function openMessage(session, key, message) {
  session.read ??= new Map();
  const { message_id: messageId, sender, sent_at: sentAt } = message;
  if (!session.read.has(messageId)) {
    const opened = await unlock(await getCrypto(), session, NAME, message);
    const content = opened && readContent(opened.plain, { key, me: session.user, sender });
    if (content) session.read.set(messageId, content);
  }
  const content = session.read.get(messageId);
  // Written before it got there, never after.
  return { id: message.id, messageId, sender, mine: sender === session.user, ...content, at: Math.min(content?.at ?? sentAt, sentAt) };
}

/// A page of messages, oldest first: `{ messages, more }`. One that cannot be read, as when
/// it was written before this browser joined, has no `text`, `sticker` or `file`.
export async function loadMessages(session, key, before) {
  const query = new URLSearchParams({ ...place(key), ...(before && { before }) });
  const { messages, more } = await api(`/v1/chat/messages?${query}`, { token: session.token });
  const opened = [];
  for (const message of messages) opened.push(await openMessage(session, key, message));
  return { messages: opened, more };
}

/// Put a newly loaded page together with what is shown. Without `older` it is the newest
/// page, and what is shown goes if there is a gap between them.
export function mergeMessages(shown, { messages, more }, older) {
  if (!shown) return { messages, more };
  if (older) return { messages: [...messages, ...shown.messages], more };
  const first = messages[0]?.id ?? Infinity;
  const last = shown.messages.at(-1)?.id ?? 0;
  if (more && first > last) return { messages, more };
  return { messages: [...shown.messages.filter(({ id }) => id < first), ...messages], more: shown.messages[0]?.id < first ? shown.more : more };
}

/// Everyone's devices, from the newest chains, and this account's own.
async function readers(wasm, session, key) {
  const devices = await refreshDevices(session.user, session.device);
  if (!devices) throw new Error("This browser is no longer in the account.");
  session.devices = devices;
  let users = [key];
  if (key.startsWith("group:")) {
    await loadPeople(session);
    const group = session.groups.find((one) => `group:${one.group_id}` === key && one.accepted);
    if (!group) throw new Error("You are no longer in that group.");
    users = group.members.filter((one) => one.accepted && one.user_id !== session.user).map((one) => one.user_id);
  }
  const wanted = ({ user }) => users.includes(user);
  session.contacts = await refreshContacts(session, session.contacts.filter(wanted));
  const contacts = session.contacts.filter(wanted);
  if (contacts.length < users.length) throw new Error("Someone's devices could not be verified. Try again.");
  return [...devices, ...contacts.flatMap((contact) => contactDevices(wasm, contact))];
}

/// The same as far as this browser knows, for when the server cannot be reached.
const knownReaders = (wasm, session, key) =>
  [...session.devices, ...session.contacts.filter(({ user }) => user === key).flatMap((contact) => contactDevices(wasm, contact))];

/// Seal something small to these devices, signed by this one, under a name that says what
/// it is: `{ message_id, header, body }`.
export async function sealFor(session, recipients, name, content) {
  const cipher = await getCrypto();
  const plain = new TextEncoder().encode(JSON.stringify(content));
  if (plain.length > MOST_BYTES) throw new Error("That message is too long.");
  const id = crypto.getRandomValues(new Uint8Array(16));
  const secret = crypto.getRandomValues(new Uint8Array(32));
  const header = sealShare(cipher.w, { seed: session.seed, id, key: secret, recipients, name, chunkSize: MOST_BYTES, count: 1 });
  const body = header && cipher.encrypt(CIPHER, secret, id, 0, true, plain);
  if (!body || typeof body === "number") throw new Error("The message could not be encrypted.");
  return { message_id: toHex(id), header: toHex(header), body: toHex(body) };
}

/// What a message says in a line of text, if it is not a file.
export const wordsOf = ({ text, sticker }) => text ?? (sticker && stickerText(sticker));

/// Seal `{ text }`, `{ sticker }` or `{ file: { name, size, shares } }` for a chat. With `direct`, being
/// connected to the friend, it also works without the server.
export async function sealMessage(session, key, content, direct) {
  const { w: wasm } = await getCrypto();
  const newest = readers(wasm, session, key);
  const recipients = direct
    ? await Promise.race([newest, new Promise((resolve) => { setTimeout(resolve, 3000); })])
      .catch((error) => { if (error.status) throw error; }) ?? knownReaders(wasm, session, key)
    : await newest;
  return sealFor(session, recipients, NAME, { to: key, at: Math.floor(Date.now() / 1000), ...content });
}

export async function postMessage(session, key, envelope) {
  try {
    await api("/v1/chat/messages", { method: "POST", token: session.token, json: { ...place(key), ...envelope } });
  } catch (error) {
    // It is there already: only the answer was lost.
    if (error.status !== 409) throw error;
  }
}

// --- Messages the server does not have yet --------------------------------------------
// They reached the friend directly. Kept encrypted in this browser until they are stored.

const waitingAt = (session) => `sharely-outbox-${session.user}`;
export function waiting(session) {
  try {
    return JSON.parse(localStorage.getItem(waitingAt(session))) ?? [];
  } catch {
    return [];
  }
}
export function setWaiting(session, list) {
  try {
    if (list.length > 0) localStorage.setItem(waitingAt(session), JSON.stringify(list));
    else localStorage.removeItem(waitingAt(session));
  } catch { /* Storage is blocked or full: they stay in this page. */ }
}

export const markRead = (session, key, id) =>
  api("/v1/chat/read", { method: "POST", token: session.token, json: { ...place(key), id } });
/// Change what others see of this account, and it of them: `{ seen }`, how far it has read,
/// or `{ online }`.
export const setShown = (session, shown) => api("/v1/chat/shown", { method: "PUT", token: session.token, json: shown });
/// Say that the page is on a screen, to be said again within 45 seconds, or no longer is.
export const sayHere = (session, here) => api("/v1/chat/here", { method: "POST", token: session.token, json: { here }, keepalive: true });
/// Resolves to `{ newest, mark, signals }` once there is a message newer than `after`, a
/// signal, or the mark is another, as others have read further or came online. Or after a while.
export const nextNews = (session, after, mark) => api(`/v1/chat/news?after=${after}&mark=${mark}`, { token: session.token });

/// Who a chat is with: `{ name, avatar, about, names }`, where `names` maps user ids.
export function chatWith({ people, groups, contacts }, key, me) {
  const group = groups.find((one) => `group:${one.group_id}` === key);
  if (group) {
    const others = group.members.filter((one) => one.accepted && one.user_id !== me);
    return {
      name: group.name,
      group: true,
      about: others.length === 0 ? "Nobody else has joined yet" : `You, ${others.map(personName).join(", ")}`,
      members: new Map(group.members.map((one) => [one.user_id, one])),
    };
  }
  const friend = people.find((one) => one.user_id === key);
  if (!friend) return null;
  return { name: contacts.find(({ user }) => user === key)?.name ?? personName(friend), avatar: friend.avatar, about: "Friend", members: new Map() };
}
