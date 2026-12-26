// Signing in with a username, email address or phone number and a password (ADR 0013): what of it needs no server. The
// password and the recovery code each open the vault key, and the vault key opens the
// seed of a device in the account, which lets this browser in. The server stores the
// three sealed boxes and can open none.
import { callWasm, toHex } from "./device.js";
import { hexToBytes } from "./sharely-link-core.js";

const utf8 = (string) => new TextEncoder().encode(string);
const random = (length) => crypto.getRandomValues(new Uint8Array(length));

/// The least characters in a password. Its strength is all that protects the boxes from
/// someone who has copied the server's database.
export const PASSWORD_LENGTH = 10;

export function readUsername(typed) {
  const username = typed.trim().toLowerCase();
  // With a letter in it, so that it is never taken for a phone number.
  if (!/^(?=.*[a-z])[a-z0-9][a-z0-9._-]{2,29}$/.test(username)) {
    throw new Error("A username is 3 to 30 letters, digits, dots, dashes or underscores, with at least one letter.");
  }
  return username;
}

/// A phone number as `+`, country code and digits; `null` for what is not written as one.
function readPhone(typed) {
  if (!/^\+?[\d\s().-]+$/.test(typed)) return null;
  const number = typed.replace(/[\s().-]/g, "").replace(/^00/, "+");
  if (!/^\+[1-9]\d{7,14}$/.test(number)) {
    throw new Error("Type a phone number with + and its country code, like +91 98765 43210.");
  }
  return number;
}

/// The email address or phone number an account is made with.
export function readContact(typed) {
  const contact = typed.trim();
  const phone = readPhone(contact);
  if (phone) return phone;
  if (contact.length > 254 || !/^[^\s@]+@[^\s@.]+(\.[^\s@.]+)+$/.test(contact)) {
    throw new Error("Type an email address, or a phone number with its country code.");
  }
  return contact.toLowerCase();
}

/// Any of the three names an account goes by.
export function readName(typed) {
  const name = typed.trim();
  if (!name) throw new Error("Type your email address, phone number or username.");
  return name.includes("@") ? readContact(name) : readPhone(name) ?? readUsername(name);
}

/// The same characters can be typed in more than one way; make them one.
const plainPassword = (typed) => typed.normalize("NFKC");

/// `names` are what the account goes by, which someone guessing would try first.
export function readNewPassword(typed, names) {
  const password = plainPassword(typed);
  if ([...password].length < PASSWORD_LENGTH) {
    throw new Error(`Use at least ${PASSWORD_LENGTH} characters for the password.`);
  }
  const guesses = names.map((name) => name.split("@")[0].replace("+", "")).filter((name) => name.length > 2);
  if (guesses.some((guess) => password.toLowerCase().includes(guess)) || new Set(password).size < 4) {
    throw new Error("That password is too easy to guess.");
  }
  return password;
}

// Digits and letters that cannot be taken for one another.
const CODE_LETTERS = "0123456789abcdefghjkmnpqrstvwxyz";
const CODE_LENGTH = 32;

/// A recovery code: 160 random bits, in groups of four.
export const newRecoveryCode = () =>
  [...random(CODE_LENGTH)].map((byte) => CODE_LETTERS[byte % 32]).join("").match(/..../g).join("-");

export function readRecoveryCode(typed) {
  const code = typed.toLowerCase().replace(/[\s-]/g, "").replace(/o/g, "0").replace(/[il]/g, "1");
  if (code.length !== CODE_LENGTH || [...code].some((letter) => !CODE_LETTERS.includes(letter))) {
    throw new Error("That is not a recovery code: it has 32 letters and digits.");
  }
  return code;
}

/// What an account's password and code are stretched with, in hex.
export const newSalt = () => toHex(random(16));

/// The proof to send, and the lock to keep, for a password or (`recovery`) a code.
function secretKeys(wasm, salt, secret, recovery) {
  const keys = callWasm(wasm, "login_keys", hexToBytes(salt), utf8(secret), recovery ? 1 : 0);
  if (!keys) throw new Error("This browser could not prepare the password.");
  return { proof: toHex(keys.subarray(0, 32)), lock: keys.slice(32) };
}

export const passwordKeys = (wasm, salt, typed) => secretKeys(wasm, salt, plainPassword(typed), false);
export const recoveryKeys = (wasm, salt, typed) => secretKeys(wasm, salt, readRecoveryCode(typed), true);

const seal = (wasm, key, purpose, plain) => toHex(callWasm(wasm, "login_seal", key, utf8(purpose), random(24), plain));
const unseal = (wasm, key, purpose, sealed) => callWasm(wasm, "login_open", key, utf8(purpose), hexToBytes(sealed));

/// A new vault: `{ id, key }`. The id tells the server's copies of one vault from another's.
export const newVault = () => ({ id: toHex(random(16)), key: random(32) });

/// The vault key locked with a secret's keys, as the server stores it.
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
