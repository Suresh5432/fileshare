// Which notifications are wanted, and the system's own ones, shown while Sharely is open
// but not in front. All are on until switched off; that is kept in this browser only.
const CHOICE = "sharely-notify-";
const ASKED = "sharely-notify-asked";
const CHANGED = "sharely-notify";
const worker = () => navigator.serviceWorker.register("/l/sw.js");

// Storage can be blocked; then everything stays on.
const read = (key) => {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
};
const write = (key, value) => {
  try {
    localStorage.setItem(key, value);
  } catch { /* Not remembered. */ }
};

/// `name` is "system", "cards", "messages", "files" or "people".
export const wants = (name) => read(CHOICE + name) !== "no";
/// Not on iPhones, for one, unless the page is on the Home Screen.
export const canNotify = () => "Notification" in window && "serviceWorker" in navigator;
/// Whether the system's own are shown: that also takes the browser's permission.
export const notifies = () => canNotify() && Notification.permission === "granted" && wants("system");

/// Calls `listener` when any of this changes. Returns how to stop.
export function onChoice(listener) {
  window.addEventListener(CHANGED, listener);
  return () => window.removeEventListener(CHANGED, listener);
}
const changed = () => window.dispatchEvent(new Event(CHANGED));

export async function setWants(name, on) {
  if (name === "system" && on && await Notification.requestPermission() !== "granted") {
    throw new Error("Your browser blocks notifications from Sharely. Allow them in its settings for this site, then try again.");
  }
  write(CHOICE + name, on ? "yes" : "no");
  changed();
}

/// Ask for the browser's permission, once: browsers only let a page ask on a click.
export async function askOnce() {
  if (!canNotify() || Notification.permission !== "default" || !wants("system") || read(ASKED)) return;
  write(ASKED, "yes");
  await Notification.requestPermission();
  changed();
}

/// Whether to show something of this kind, rather than only list it under the bell.
export function isWanted({ kind, to } = {}) {
  if (kind === "message") return wants("messages");
  if (kind === "sent" || kind === "received" || (kind === "waiting" && to === "receive")) return wants("files");
  return kind === "friend" || kind === "group" || kind === "waiting" ? wants("people") : true;
}

/// Show it, unless the person is looking at the page. Pressing it opens `to`, the address
/// after "#" in the account. A new message replaces the one before it from the same chat.
export async function notify({ text, title, label, detail, kind, to }) {
  if (!notifies() || (!document.hidden && document.hasFocus())) return;
  const registration = await worker();
  await navigator.serviceWorker.ready;
  await registration.showNotification(title ?? "Sharely", {
    body: title ? detail ?? label : text,
    data: { to },
    ...(kind === "message" && { tag: to, renotify: true }),
  });
}

/// Calls `go(to)` when a notification is pressed. Returns how to stop.
export function followNotifications(go) {
  if (!("serviceWorker" in navigator)) return () => {};
  const hear = ({ data }) => { if (typeof data?.to === "string") go(data.to); };
  navigator.serviceWorker.addEventListener("message", hear);
  return () => navigator.serviceWorker.removeEventListener("message", hear);
}
