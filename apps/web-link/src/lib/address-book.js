// People from someone's address book: picked with the phone's own list where the browser
// has one (Chrome on Android), or read from a file it saved. No DOM here.
const EMAIL = /[^\s@<>,;:"']+@[^\s@<>,;:"']+\.[^\s@<>,;:"']+/g;
/// As many as the server looks up at once.
export const MOST_LOOKUPS = 1000;

export const canPick = () => "contacts" in navigator && "select" in navigator.contacts;

/// Only with its country code is a number the same everywhere.
export function phoneOf(text) {
  const number = text.replace(/^tel:/i, "").replace(/[\s().-]/g, "").replace(/^00/, "+");
  return /^\+\d{8,15}$/.test(number) ? number : null;
}

/// `{ name, emails, phones }`, or null for one with nothing to go by. `phones` are kept as
/// they were written, to invite someone with.
function person(name, emails, phones) {
  const one = {
    name: name.replace(/\s+/g, " ").trim(),
    emails: [...new Set(emails.flatMap((text) => text.toLowerCase().match(EMAIL) ?? []))],
    phones: [...new Set(phones.map((text) => text.replace(/^tel:/i, "").trim()).filter((text) => /^\+?[\d\s().-]{5,24}$/.test(text)))],
  };
  one.name ||= one.emails[0] ?? one.phones[0] ?? "";
  return one.emails.length + one.phones.length > 0 ? one : null;
}

/// What the server read at Google.
export const fromGoogle = (contacts) => contacts.map(({ name, emails, phones }) => person(name, emails, phones)).filter(Boolean);

export async function pickContacts() {
  const picked = await navigator.contacts.select(["name", "email", "tel"], { multiple: true });
  return picked.map((one) => person(one.name?.[0] ?? "", one.email ?? [], one.tel ?? [])).filter(Boolean);
}

function unquote(text) {
  const bytes = [];
  for (let at = 0; at < text.length; at += 1) {
    const code = text[at] === "=" && /^[0-9a-f]{2}$/i.test(text.slice(at + 1, at + 3));
    bytes.push(...(code ? [parseInt(text.slice(at + 1, at + 3), 16)] : new TextEncoder().encode(text[at])));
    if (code) at += 2;
  }
  return new TextDecoder().decode(new Uint8Array(bytes));
}

/// A vCard file, as phones, iCloud and Google save it.
function readCards(text) {
  // A long line goes on in the next, after a space, or after "=" when it is encoded.
  const lines = text.replace(/=\r?\n(?=[^\r\n]*)/g, (all, at) => (/QUOTED-PRINTABLE[^\n]*$/i.test(text.slice(Math.max(0, text.lastIndexOf("\n", at - 1)), at)) ? "" : all))
    .replace(/\r?\n[ \t]/g, "").split(/\r?\n/);
  const people = [];
  let card = null;
  for (const line of lines) {
    const [, head, value] = /^([^:]+):(.*)$/.exec(line) ?? [];
    if (!head) continue;
    const field = head.split(";")[0].split(".").at(-1).toUpperCase();
    const plain = (/QUOTED-PRINTABLE/i.test(head) ? unquote(value) : value).replace(/\\n/gi, " ").replace(/\\(.)/g, "$1");
    if (field === "BEGIN") card = { name: "", emails: [], phones: [] };
    else if (!card) continue;
    else if (field === "FN") card.name = plain;
    else if (field === "N" && !card.name) card.name = plain.split(";").slice(0, 2).reverse().join(" ");
    else if (field === "EMAIL") card.emails.push(plain);
    else if (field === "TEL") card.phones.push(plain);
    else if (field === "END") {
      people.push(person(card.name, card.emails, card.phones));
      card = null;
    }
  }
  return people.filter(Boolean);
}

function readRows(text) {
  const rows = [[]];
  let [cell, quoted] = ["", false];
  const end = () => { rows.at(-1).push(cell); cell = ""; };
  for (let at = 0; at < text.length; at += 1) {
    const one = text[at];
    if (quoted) {
      if (one !== '"') cell += one;
      else if (text[at + 1] === '"') { cell += one; at += 1; } else quoted = false;
    } else if (one === '"') quoted = true;
    else if (one === ",") end();
    else if (one === "\n") { end(); rows.push([]); } else if (one !== "\r") cell += one;
  }
  end();
  return rows;
}

/// A table, as Google and Outlook save contacts, told apart by what its columns are called.
function readTable(text) {
  const [titles, ...rows] = readRows(text);
  const columns = (pattern) => titles.flatMap((title, at) => (pattern.test(title) ? [at] : []));
  const phones = columns(/(phone|mobile|tel).*(value|number|phone)$|^(phone|mobile|tel)/i).filter((at) => !/label|type/i.test(titles[at]));
  const full = columns(/^(name|full name|display name)$/i);
  const names = full.length > 0 ? full : columns(/^(first|given|last|family)[ _-]?name$/i);
  return rows.map((row) => person(names.map((at) => row[at] ?? "").join(" "), row, phones.flatMap((at) => (row[at] ?? "").split(":::")))).filter(Boolean);
}

export const readAddressBook = (text) => (/^\uFEFF?\s*BEGIN:VCARD/i.test(text) ? readCards(text) : readTable(text.replace(/^\uFEFF/, "")));

/// What to look people up by, email addresses first.
export const lookupsOf = (people) => [...new Set([...people.flatMap(({ emails }) => emails), ...people.flatMap(({ phones }) => phones.map(phoneOf).filter(Boolean))])];

/// Tell those with an account, `found` by the server, from the others.
export function sortOut(people, found) {
  const accounts = new Map(found.map((one) => [one.contact, one]));
  const known = new Map();
  const others = [];
  for (const one of people) {
    const account = lookupsOf([one]).map((id) => accounts.get(id)).find(Boolean);
    if (account) known.set(account.user_id, { ...account, name: one.name });
    else others.push(one);
  }
  const byName = (a, b) => a.name.localeCompare(b.name);
  return { known: [...known.values()].sort(byName), others: others.sort(byName) };
}

/// A link that opens the person's own mail or messages app with an invitation in it.
export function inviteLink({ emails, phones }, site, me) {
  const text = `Join me on Sharely to chat and share files, end-to-end encrypted: ${site}${me ? ` My username is ${me}.` : ""}`;
  return emails.length > 0
    ? `mailto:${encodeURIComponent(emails[0])}?subject=${encodeURIComponent("Join me on Sharely")}&body=${encodeURIComponent(text)}`
    : `sms:${phones[0].replace(/[^\d+]/g, "")}?&body=${encodeURIComponent(text)}`;
}
