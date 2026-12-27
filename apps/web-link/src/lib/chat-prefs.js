// How chats look and behave in this browser, and which ones are muted. Kept here only.
const PLACE = "sharely-chat-prefs";
export const SIZES = { small: "Small", normal: "Normal", large: "Large" };
export const LOOKS = { dots: "Dots", plain: "Plain", ocean: "Ocean", sunset: "Sunset", forest: "Forest" };
/// `enter`: Enter sends. `words`: notifications say what was written. `files`: those from
/// friends and groups are saved as they come.
export const USUAL = { enter: true, size: "normal", look: "dots", sound: false, words: true, files: true, muted: [] };

let known = null;
const listeners = new Set();

/// What was stored, with the usual for anything missing or unknown.
export function readPrefs(stored) {
  let given;
  try {
    given = JSON.parse(stored);
  } catch { /* As if there were none. */ }
  const prefs = { ...USUAL };
  for (const name of ["enter", "sound", "words", "files"]) if (typeof given?.[name] === "boolean") prefs[name] = given[name];
  if (Object.hasOwn(SIZES, given?.size ?? "")) prefs.size = given.size;
  if (Object.hasOwn(LOOKS, given?.look ?? "")) prefs.look = given.look;
  if (Array.isArray(given?.muted)) prefs.muted = given.muted.filter((key) => typeof key === "string");
  return prefs;
}

export function chatPrefs() {
  if (!known) {
    let stored = null;
    try {
      stored = localStorage.getItem(PLACE);
    } catch { /* Storage is blocked. */ }
    known = readPrefs(stored);
  }
  return known;
}

export function setChatPrefs(change) {
  known = { ...chatPrefs(), ...change };
  try {
    localStorage.setItem(PLACE, JSON.stringify(known));
  } catch { /* Until the page is closed. */ }
  for (const listener of listeners) listener();
}

export function onChatPrefs(listener) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export const isMuted = (key) => chatPrefs().muted.includes(key);
export const setMuted = (key, on) =>
  setChatPrefs({ muted: [...chatPrefs().muted.filter((one) => one !== key), ...(on ? [key] : [])] });

/// Two short notes. Browsers keep quiet until the page was clicked once.
export function chime() {
  const audio = new AudioContext();
  [[660, 0], [880, 0.11]].forEach(([pitch, after]) => {
    const at = audio.currentTime + after;
    const [tone, volume] = [audio.createOscillator(), audio.createGain()];
    tone.frequency.value = pitch;
    volume.gain.setValueAtTime(0.12, at);
    volume.gain.exponentialRampToValueAtTime(0.001, at + 0.25);
    tone.connect(volume).connect(audio.destination);
    tone.start(at);
    tone.stop(at + 0.26);
  });
  setTimeout(() => audio.close().catch(() => {}), 1000);
}
