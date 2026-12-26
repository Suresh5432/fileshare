import { createContext, useCallback, useContext, useMemo, useState } from "react";

const Say = createContext(() => {});

/// `say(message, isError)`: tell the user something, from any component.
export const useSay = () => useContext(Say);

const MOST = 5;
/// Progress ("… 2 of 7") gives way to whatever is said next.
const isProgress = (text) => /\d+ of \d+$/.test(text);
let nextId = 0;

/// The latest message, for screen readers, and the pile of recent ones.
export function useMessages() {
  const [{ latest, toasts }, set] = useState({ latest: { text: "", error: false }, toasts: [] });
  const say = useCallback((text, error = false) => set(({ toasts }) => {
    const [front, ...rest] = toasts;
    const older = front && isProgress(front.text) ? rest : toasts;
    // A new count takes the old one's place instead of moving in anew.
    const id = older === rest ? front.id : nextId++;
    return {
      latest: { text, error },
      toasts: (text ? [{ id, text, error }, ...older] : older).slice(0, MOST),
    };
  }), []);
  const dismiss = useCallback((id) => set(({ latest, toasts }) => (
    { latest, toasts: toasts.filter((toast) => toast.id !== id) })), []);
  return useMemo(() => ({ latest, toasts, say, dismiss }), [latest, toasts, say, dismiss]);
}

export const SayProvider = ({ say, children }) => <Say value={say}>{children}</Say>;
