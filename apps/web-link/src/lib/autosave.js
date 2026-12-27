// Whether files from the account's own devices and people are saved without asking, and
// which waiting files this browser already has. Kept in this browser only.
const ON = "sharely-autosave";
const SAVED = "sharely-saved";
const ASIDE = "sharely-chat-files-aside";

// Storage can be blocked; then nothing is automatic and nothing is remembered.
const read = (key) => {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
};
const write = (key, value) => {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch { /* Not remembered. */ }
};

export const autosaves = () => read(ON) === "yes";
export const setAutosave = (on) => write(ON, on ? "yes" : null);

/// A file from a chat above this asks first, however the switch is set.
export const MOST_UNASKED = 1024 * 1024 * 1024;

/// The files of chats that waited when saving them was switched on, or when this browser
/// first looked. They still ask: only what comes later is saved by itself.
export function setAside(waiting) {
  const stored = read(ASIDE);
  if (stored === null) write(ASIDE, waiting.join(" "));
  const ids = stored === null ? waiting : stored.split(" ").filter((id) => waiting.includes(id));
  if (stored !== null && ids.join(" ") !== stored) write(ASIDE, ids.join(" "));
  return new Set(ids);
}
/// The next look sets aside what waits then.
export const startAnew = () => write(ASIDE, null);

const saved = () => new Set((read(SAVED) ?? "").split(" ").filter(Boolean));
export const isSaved = (id) => saved().has(id);
export const markSaved = (id) => write(SAVED, [...saved().add(id)].join(" "));
/// Forget files that no longer wait.
export function keepSaved(waiting) {
  const ids = [...saved()];
  const kept = ids.filter((id) => waiting.includes(id));
  if (kept.length < ids.length) write(SAVED, kept.length > 0 ? kept.join(" ") : null);
}
