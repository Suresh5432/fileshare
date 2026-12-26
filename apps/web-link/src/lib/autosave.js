// Whether files from the account's own devices and people are saved without asking, and
// which waiting files this browser already has. Kept in this browser only.
const ON = "sharely-autosave";
const SAVED = "sharely-saved";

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

const saved = () => new Set((read(SAVED) ?? "").split(" ").filter(Boolean));
export const isSaved = (id) => saved().has(id);
export const markSaved = (id) => write(SAVED, [...saved().add(id)].join(" "));
/// Forget files that no longer wait.
export function keepSaved(waiting) {
  const ids = [...saved()];
  const kept = ids.filter((id) => waiting.includes(id));
  if (kept.length < ids.length) write(SAVED, kept.length > 0 ? kept.join(" ") : null);
}
