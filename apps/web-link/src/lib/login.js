// Signing in with a username or email address and a password (ADR 0013): what of it needs
// no server. The password opens the vault key, and the vault key opens the seed of a device in the
// account, which lets this browser in.
import { callWasm, toHex } from "./device.js";
import { hexToBytes } from "./sharely-link-core.js";

const utf8 = (string) => new TextEncoder().encode(string);
const random = (length) => crypto.getRandomValues(new Uint8Array(length));

/// The least characters in a password. Its strength is all that protects the boxes from
/// someone who has copied the server's database.
export const PASSWORD_LENGTH = 10;

export function readUsername(typed) {
  const username = typed.trim().toLowerCase();
  if (!/^(?=.*[a-z])[a-z0-9][a-z0-9._-]{2,29}$/.test(username)) {
    throw new Error("A username is 3 to 30 letters, digits, dots, dashes or underscores, with at least one letter.");
  }
  return username;
}

/// The email address an account is made with.
export function readContact(typed) {
  const contact = typed.trim();
  if (contact.length > 254 || !/^[^\s@]+@[^\s@.]+(\.[^\s@.]+)+$/.test(contact)) {
    throw new Error("Type an email address, like name@example.com.");
  }
  return contact.toLowerCase();
}

/// Mail services many people use, which a slip of the finger is compared with.
const COMMON = ["gmail.com", "googlemail.com", "yahoo.com", "ymail.com", "outlook.com", "hotmail.com", "icloud.com", "protonmail.com", "rediffmail.com"];
/// Real ones that look like those.
const ALIKE = ["mail.com", "email.com", "yahoo.co.in", "yahoo.co.uk"];

/// How many letters to add, drop, change or swap to make `b` from `a`.
function distance(a, b) {
  const rows = [Array.from({ length: b.length + 1 }, (_, column) => column)];
  for (let i = 1; i <= a.length; i += 1) {
    rows.push([i]);
    for (let j = 1; j <= b.length; j += 1) {
      const same = a[i - 1] === b[j - 1];
      rows[i][j] = Math.min(rows[i - 1][j] + 1, rows[i][j - 1] + 1, rows[i - 1][j - 1] + (same ? 0 : 1));
      if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1]) {
        rows[i][j] = Math.min(rows[i][j], rows[i - 2][j - 2] + 1);
      }
    }
  }
  return rows[a.length][b.length];
}

/// The address that was probably meant, if this one looks mistyped: `ann@gmial.con` gives
/// `ann@gmail.com`. Otherwise `null`.
export function likelyContact(contact) {
  const at = contact.lastIndexOf("@");
  const domain = contact.slice(at + 1);
  if (COMMON.includes(domain) || ALIKE.includes(domain)) return null;
  const meant = COMMON.find((common) => distance(domain, common) <= 2);
  return meant ? `${contact.slice(0, at)}@${meant}` : null;
}

/// Either of the two names an account goes by.
export function readName(typed) {
  const name = typed.trim();
  if (!name) throw new Error("Type your email address or username.");
  return name.includes("@") ? readContact(name) : readUsername(name);
}

/// The same characters can be typed in more than one way; make them one.
const plainPassword = (typed) => typed.normalize("NFKC");

/// `names` are what the account goes by, which someone guessing would try first.
export function readNewPassword(typed, names) {
  const password = plainPassword(typed);
  if ([...password].length < PASSWORD_LENGTH) {
    throw new Error(`Use at least ${PASSWORD_LENGTH} characters for the password.`);
  }
  const guesses = names.map((name) => name.split("@")[0]).filter((name) => name.length > 2);
  if (guesses.some((guess) => password.toLowerCase().includes(guess)) || new Set(password).size < 4) {
    throw new Error("That password is too easy to guess.");
  }
  return password;
}

/// The six digits of an emailed code.
export function readCode(typed) {
  const code = typed.replace(/[\s-]/g, "");
  if (!/^\d{6}$/.test(code)) throw new Error("Type the 6 digits from the email.");
  return code;
}

/// What an account's password is stretched with, in hex.
export const newSalt = () => toHex(random(16));

/// The proof to send, and the lock to keep, for a password.
export function passwordKeys(wasm, salt, typed) {
  const keys = callWasm(wasm, "login_keys", hexToBytes(salt), utf8(plainPassword(typed)));
  if (!keys) throw new Error("This browser could not prepare the password.");
  return { proof: toHex(keys.subarray(0, 32)), lock: keys.slice(32) };
}

const seal = (wasm, key, purpose, plain) => toHex(callWasm(wasm, "login_seal", key, utf8(purpose), random(24), plain));
const unseal = (wasm, key, purpose, sealed) => callWasm(wasm, "login_open", key, utf8(purpose), hexToBytes(sealed));

/// A new vault: `{ id, key }`. The id tells the server's copies of one vault from another's.
export const newVault = () => ({ id: toHex(random(16)), key: random(32) });

/// The vault key locked with a password's keys, as the server stores it.
export const lockVault = (wasm, vault, { proof, lock }) =>
  ({ proof, sealed: seal(wasm, lock, "vault", vault.key) });

export function unlockVault(wasm, id, sealed, { lock }) {
  const key = unseal(wasm, lock, "vault", sealed);
  if (!key) throw new Error("The server's copy of this account's key is damaged.");
  return { id, key };
}

/// A device's seed and its account's id, sealed in the vault. The id travels with the
/// seed so that the server cannot name another account.
export const sealKey = (wasm, vault, seed, user) =>
  seal(wasm, vault.key, "key", Uint8Array.from([...seed, ...hexToBytes(user)]));

export function openKey(wasm, vault, sealed) {
  const plain = unseal(wasm, vault.key, "key", sealed);
  if (plain?.length !== 96) throw new Error("The server's copy of this account's key is damaged.");
  return { seed: plain.slice(0, 64), user: toHex(plain.subarray(64)) };
}

/// What to call this browser in the list of devices, from its user agent: "Chrome on
/// Windows", with a number when `taken` has that already.
export function browserName(agent, taken = []) {
  const first = (names) => names.find(([, pattern]) => pattern.test(agent))?.[0];
  const browser = first([
    ["Edge", /\bEdg/], ["Opera", /\bOPR\//], ["Samsung Internet", /SamsungBrowser/],
    ["Firefox", /Firefox|FxiOS/], ["Chrome", /Chrome|CriOS/], ["Safari", /Safari/],
  ]) ?? "Browser";
  const system = first([
    ["iPhone", /iPhone/], ["iPad", /iPad/], ["Android", /Android/], ["Windows", /Windows/],
    ["ChromeOS", /CrOS/], ["Mac", /Macintosh/], ["Linux", /Linux/],
  ]);
  const name = system ? `${browser} on ${system}` : browser;
  let unique = name;
  for (let count = 2; taken.includes(unique); count += 1) unique = `${name} ${count}`;
  return unique;
}
