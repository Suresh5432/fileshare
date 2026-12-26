import { notify } from "../lib/notify.js";
import { createContext, useCallback, useContext, useMemo, useState } from "react";

const Say = createContext(() => {});

/// `say(message, isError, how)`: tell the user something, from any component. It shows for
/// a moment and stays under the bell. A `"passing"` one does not stay, as with anything that
/// ends in "…"; a `"quiet"` one is only for screen readers.
export const useSay = () => useContext(Say);

const MOST = 5;
const MOST_NOTES = 50;
/// Progress ("… 2 of 7") gives way to whatever is said next.
const isProgress = (text) => /\d+ of \d+$/.test(text);
let nextId = 0;

/// The latest message, for screen readers, and the pile of recent ones.
export function useMessages() {
  const [{ latest, toasts, notes, unread }, set] = useState({ latest: { text: "", error: false }, toasts: [], notes: [], unread: 0 });
  const say = useCallback((text, error = false, how) => {
    const stays = text && !how && !text.endsWith("…") && !isProgress(text);
    if (stays && !error) notify(text).catch(() => {});
    set((now) => {
    const { toasts } = now;
    if (how === "quiet") return { ...now, latest: { text, error } };
    const [front, ...rest] = toasts;
    const older = front && isProgress(front.text) ? rest : toasts;
    // A new count takes the old one's place instead of moving in anew.
    const id = older === rest ? front.id : nextId++;
    return {
      latest: { text, error },
      notes: stays ? [{ id, text, error, at: new Date() }, ...now.notes].slice(0, MOST_NOTES) : now.notes,
      unread: now.unread + (stays ? 1 : 0),
      toasts: (text ? [{ id, text, error }, ...older] : older).slice(0, MOST),
    };
    });
  }, []);
  const dismiss = useCallback((id) => set((now) => (
    { ...now, toasts: now.toasts.filter((toast) => toast.id !== id) })), []);
  const read = useCallback(() => set((now) => ({ ...now, unread: 0, toasts: [] })), []);
  const clear = useCallback(() => set((now) => ({ ...now, notes: [], unread: 0 })), []);
  return useMemo(() => ({ latest, toasts, notes, unread, say, dismiss, read, clear }), [latest, toasts, notes, unread, say, dismiss, read, clear]);
}

export const SayProvider = ({ say, children }) => <Say value={say}>{children}</Say>;
