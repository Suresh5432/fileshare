// People this account agreed to exchange files with, and groups of them, as the server
// keeps them (ADR 0015). Each becomes a contact in this browser, whose devices come from
// their verified chain as for any other contact. No DOM here.
import { contactKey, refreshContacts, sendTo } from "./account.js";
import { api, getCrypto } from "./api.js";
import { contactDevices, withChain } from "./contacts.js";
import { openShare } from "./device.js";
import { loadContacts, saveContacts } from "./keys.js";
import { hexToBytes, sanitizeName } from "./sharely-link-core.js";

export const personName = ({ username, user_id: user }) => username ?? `Account ${user.slice(0, 8)}`;

/// The contacts this browser should have: those added by hand, then friends, then people
/// known only from a group, or only from public ones, which any friend of
/// their admin can join. `from` tells where one came from, and those go when the
/// server no longer lists them. Returns `{ contacts, missing }`.
export function mergePeople(contacts, { people, groups }, me) {
  const wanted = new Map();
  // The public ones first, so that being in a private one as well counts.
  const joined = groups.filter(({ accepted }) => accepted).sort((a, b) => Boolean(b.public) - Boolean(a.public));
  for (const group of joined) {
    for (const one of group.members) {
      if (one.accepted && one.user_id !== me) wanted.set(one.user_id, { ...one, from: group.public ? "public" : "group" });
    }
  }
  for (const one of people) if (one.state === "friend") wanted.set(one.user_id, { ...one, from: "friend" });
  const kept = contacts.filter(({ from, user }) => !from || wanted.has(user)).map((contact) => (
    contact.from ? { ...contact, from: wanted.get(contact.user).from } : contact));
  const missing = [...wanted.values()].filter((one) => !contacts.some(({ user }) => user === one.user_id));
  return { contacts: orderPeople(kept), missing };
}

const hidden = ({ from }) => from === "group" || from === "public";
/// Whether files from `sender` may be saved without asking: not from someone who is only
/// in the same public group.
export const isTrusted = (sender) => Boolean(sender) && sender.contact?.from !== "public";
/// Whether a file from `sender` is one of a chat: with a friend, or a group that is not public.
export const isInChat = (sender, people) => {
  const { from, user } = sender?.contact ?? {};
  return from === "friend" || from === "group"
    || Boolean(user) && from !== "public" && people.some((one) => one.state === "friend" && one.user_id === user);
};
/// Those the page lists come first, so that their places in the list are the same.
const orderPeople = (contacts) => [...contacts.filter((one) => !hidden(one)), ...contacts.filter(hidden)];
export const listed = (contacts) => contacts.filter((one) => !hidden(one));

/// Fetch people and groups, and keep this browser's contacts in step with them.
export async function loadPeople(session) {
  const { w: wasm } = await getCrypto();
  const listedNow = await api("/v1/people", { token: session.token });
  const { missing } = mergePeople(await loadContacts(session.user), listedNow, session.user);
  const added = await Promise.all(missing.map(async (one) => {
    const answer = await api(`/v1/accounts/${one.user_id}/chain`).catch(() => null);
    return answer && withChain(wasm, { name: personName(one), user: one.user_id, chain: [], from: one.from }, answer.chain);
  }));
  // Read again: something else may have changed them meanwhile.
  const before = await loadContacts(session.user);
  const known = new Set(before.map(contactKey));
  const { contacts } = mergePeople([...before, ...added.filter((one) => one && !known.has(one.user))], listedNow, session.user);
  if (JSON.stringify(contacts) !== JSON.stringify(before)) await saveContacts(session.user, contacts);
  session.contacts = contacts;
  session.people = listedNow.people;
  session.groups = listedNow.groups;
  session.blocked = listedNow.blocked;
  session.findable = listedNow.findable;
}

export const askPerson = (session, name) =>
  api("/v1/people", { method: "POST", token: session.token, json: { name: name.trim() } });
/// Who of these addresses and numbers has an account.
export const findContacts = async (session, contacts) =>
  (await api("/v1/people/find", { method: "POST", token: session.token, json: { contacts } })).people;
/// What Google knows this server by, when it can read contacts there.
export const googleId = async () => (await api("/v1/auth/options")).google_client_id ?? null;
export const googleContacts = async (session, answer) =>
  (await api("/v1/people/google", { method: "POST", token: session.token, json: answer })).contacts;
export const setFindable = (session, findable) =>
  api("/v1/people/findable", { method: "PUT", token: session.token, json: { findable } });
/// While someone is blocked, neither of the two reaches the other.
export const setBlocked = (session, user, on) =>
  api(`/v1/people/${user}/block`, { method: on ? "PUT" : "DELETE", token: session.token });
export const isBlocked = ({ blocked = [] }, user) => blocked.some((one) => one.user_id === user);
export const acceptPerson = (session, { user_id: user }) =>
  api(`/v1/people/${user}/accept`, { method: "POST", token: session.token });
export const dropPerson = (session, user) =>
  api(`/v1/people/${user}`, { method: "DELETE", token: session.token });

/// `settings` is `{ public, admin_only }`: the admin's friends can join, and only the admin writes.
export const createGroup = (session, name, members, settings) =>
  api("/v1/groups", { method: "POST", token: session.token, json: { name: name.trim(), members, ...settings } });
export const changeGroup = (session, { group_id: id }, settings) =>
  api(`/v1/groups/${id}`, { method: "PUT", token: session.token, json: settings });
export const findGroups = async (session, name) =>
  (await api(`/v1/groups/public?${new URLSearchParams({ name })}`, { token: session.token })).groups;
/// Whether this account can write and send files in a group.
export const canWrite = (group, me) => !group.admin_only || group.owner === me;
export const inviteToGroup = (session, { group_id: id }, members) =>
  api(`/v1/groups/${id}/members`, { method: "POST", token: session.token, json: { members } });
export const joinGroup = (session, { group_id: id }) =>
  api(`/v1/groups/${id}/accept`, { method: "POST", token: session.token });
export const leaveGroup = (session, { group_id: id }, user = session.user) =>
  api(`/v1/groups/${id}/members/${user}`, { method: "DELETE", token: session.token });
export const deleteGroup = (session, { group_id: id }) =>
  api(`/v1/groups/${id}`, { method: "DELETE", token: session.token });

/// Send a file to everyone who joined a group, on all their devices. Returns who got it,
/// and the ids it has in their mailboxes. A plan limits the
/// devices one upload is for, so a large group takes several.
export async function sendToGroup(session, file, id, show) {
  await loadPeople(session);
  const group = session.groups.find((one) => one.group_id === id && one.accepted);
  if (!group) throw new Error("You are no longer in that group.");
  if (!canWrite(group, session.user)) throw new Error(`Only the admin can send in ${group.name}.`);
  const users = group.members.filter((one) => one.accepted && one.user_id !== session.user).map((one) => one.user_id);
  if (users.length === 0) throw new Error(`Nobody else has joined ${group.name} yet.`);
  const { w: wasm } = await getCrypto();
  const isMember = ({ user }) => users.includes(user);
  session.contacts = await refreshContacts(session, session.contacts.filter(isMember));
  const members = session.contacts.filter(isMember);
  if (members.length < users.length) throw new Error("Someone's devices could not be verified. Try again.");
  const recipients = members.flatMap((contact) => contactDevices(wasm, contact));
  const { recipients_per_share: most } = await api("/v1/usage", { token: session.token });
  const shares = [];
  for (let at = 0; at < recipients.length; at += most) {
    try {
      shares.push(await sendTo(session, file, recipients.slice(at, at + most), show));
    } catch (error) {
      if (at === 0) throw error;
      throw new Error(`Only part of ${group.name} got the file. ${error.message}`);
    }
  }
  return { receivers: group.name, shares };
}

/// Read the names of waiting files, once each. A file that cannot be verified has none.
export async function nameInbox(session, inbox) {
  const { w: wasm } = await getCrypto();
  session.names ??= new Map();
  return Promise.all(inbox.map(async (share) => {
    const id = share.share_id;
    if (share.sender && !session.names.has(id)) {
      const record = await api(`/v1/mailbox/shares/${id}`, { token: session.token }).catch(() => null);
      const opened = record && openShare(wasm, hexToBytes(record.header), hexToBytes(id), session.seed, share.sender.device);
      if (opened) session.names.set(id, sanitizeName(opened.name));
    }
    return { ...share, name: session.names.get(id) };
  }));
}

