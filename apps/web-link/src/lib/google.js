// Going to Google and back, so that it lets the server read the person's contacts once
// (ADR 0015). No Google script runs on the page.
import { toHex } from "./device.js";

const PLACE = "sharely-google";
const SCOPE = "https://www.googleapis.com/auth/contacts.readonly";
const base64Url = (bytes) =>
  btoa(String.fromCharCode(...bytes)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");

/// Where Google sends people back to. It has to know the address beforehand.
const back = (origin) => `${origin}/l/dashboard`;

/// Where to ask Google, and what to keep until it answers.
export async function askGoogle(clientId, origin) {
  const [state, verifier] = [0, 1].map(() => toHex(crypto.getRandomValues(new Uint8Array(32))));
  const challenge = base64Url(new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(verifier))));
  const url = new URL("https://accounts.google.com/o/oauth2/v2/auth");
  url.search = new URLSearchParams({
    client_id: clientId, redirect_uri: back(origin), response_type: "code", scope: SCOPE,
    state, code_challenge: challenge, code_challenge_method: "S256", prompt: "select_account",
  });
  return { url: url.href, kept: JSON.stringify({ state, verifier }) };
}

/// What Google answered: null when this is no answer to what was asked from this tab.
export function readAnswer(search, kept, origin) {
  const answer = new URLSearchParams(search);
  let asked;
  try {
    asked = JSON.parse(kept);
  } catch { /* As if nothing was asked. */ }
  if (!asked?.state || answer.get("state") !== asked.state) return null;
  const code = answer.get("code");
  return code ? { code, verifier: asked.verifier, redirect_uri: back(origin) } : { refused: true };
}

export async function goToGoogle(clientId) {
  const { url, kept } = await askGoogle(clientId, location.origin);
  sessionStorage.setItem(PLACE, kept);
  location.assign(url);
}

let answered = null;
/// Before the page is drawn: keep Google's answer, take it out of the address, and show
/// the screen it was asked from.
export function returnFromGoogle() {
  if (!/[?&]state=/.test(location.search)) return;
  try {
    answered = readAnswer(location.search, sessionStorage.getItem(PLACE), location.origin);
    sessionStorage.removeItem(PLACE);
  } catch { /* Storage is blocked. */ }
  history.replaceState(null, "", `${location.pathname}#people`);
}
export const hasAnswer = () => answered !== null;
/// The answer, once.
export function takeAnswer() {
  const answer = answered;
  answered = null;
  return answer;
}
