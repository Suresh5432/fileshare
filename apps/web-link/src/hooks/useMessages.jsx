import { createContext, useCallback, useContext, useMemo, useState } from "react";
import { isWanted, notify, wants } from "../lib/notify.js";

const Say = createContext(() => {});

/// `say(message, isError, how, about)`: tell the user something, from any component. It
/// shows for a moment and stays under the bell. A `"passing"` one does not stay, as with
/// anything that ends in "…"; a `"quiet"` one is only for screen readers.
///
/// `about` is how it looks on a card: `{ kind, title, label, detail, figure, to }`, where
/// `to` is the address after "#" that pressing it opens. Messages of one chat share a card.
export const useSay = () => useContext(Say);

const MOST = 3;
const MOST_NOTES = 50;
/// Progress ("… 2 of 7") gives way to whatever is said next.
const isProgress = (text) => /\d+ of \d+$/.test(text);
let nextId = 0;

/// The latest message, for screen readers, and the pile of recent ones.
export function useMessages() {
  const [{ latest, toasts, notes, unread }, set] = useState({ latest: { text: "", error: false }, toasts: [], notes: [], unread: 0 });
  const say = useCallback((text, error = false, how = undefined, about = undefined) => {
    const stays = text && !how && !text.endsWith("…") && !isProgress(text);
    const wanted = error || isWanted(about);
    if (stays && !error && wanted) notify({ ...about, text }).catch(() => {});
    // Problems, and what is said in passing, are shown whatever was switched off.
    const shown = text && (error || !stays || (wanted && wants("cards")));
    const at = new Date();
    set((now) => {
      if (how === "quiet") return { ...now, latest: { text, error } };
      const [front, ...rest] = now.toasts;
      // A new count takes the old one's place instead of moving in anew.
      const replaces = front && isProgress(front.text);
      const same = (one) => about?.kind === "message" && one.kind === "message" && one.to === about.to;
      const before = now.notes.find((one) => same(one) && !one.read);
      const note = { ...about, id: replaces ? front.id : nextId++, text, error, at, ...(about?.kind === "message" && { count: (before?.count ?? 0) + 1 }) };
      const older = (replaces ? rest : now.toasts).filter((one) => !same(one));
      return {
        latest: { text, error },
        notes: stays ? [note, ...now.notes.filter((one) => one !== before)].slice(0, MOST_NOTES) : now.notes,
        unread: now.unread + (stays && !before ? 1 : 0),
        toasts: (shown ? [note, ...older] : older).slice(0, MOST),
      };
    });
  }, []);
  const dismiss = useCallback((id) => set((now) => (
    { ...now, toasts: now.toasts.filter((toast) => toast.id !== id) })), []);
  /// The panel was opened, which shows them all.
  const read = useCallback(() => set((now) => ({ ...now, unread: 0, toasts: [] })), []);
  /// It was closed: what was on it is no longer new, but stays until it is cleared.
  const seen = useCallback(() => set((now) => ({ ...now, notes: now.notes.map((note) => ({ ...note, read: true })) })), []);
  /// Put back those of an earlier visit, below what happened since.
  const restore = useCallback((kept) => set((now) => ({
    ...now, notes: [...now.notes, ...kept].slice(0, MOST_NOTES), unread: now.unread + kept.filter((note) => !note.read).length,
  })), []);
  const clear = useCallback(() => set((now) => ({ ...now, notes: [], unread: 0 })), []);
  return useMemo(() => ({ latest, toasts, notes, unread, say, dismiss, read, seen, restore, clear }), [latest, toasts, notes, unread, say, dismiss, read, seen, restore, clear]);
}

export const SayProvider = ({ say, children }) => <Say value={say}>{children}</Say>;
