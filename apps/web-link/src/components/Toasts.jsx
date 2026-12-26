import { useEffect, useRef, useState } from "react";
import { NoteCard } from "./NoteCard.jsx";

const SHOWN = 6000;

function Toast({ toast, onDismiss, onOpen, pile }) {
  const [leaving, setLeaving] = useState(false);
  useEffect(() => {
    // An error stays until it is dismissed.
    if (toast.error || leaving) return undefined;
    let timer;
    const expire = () => {
      timer = setTimeout(() => {
        if (pile.current?.matches(":hover, :focus-within")) expire();
        else setLeaving(true);
      }, SHOWN);
    };
    expire();
    return () => clearTimeout(timer);
  }, [toast.text, toast.error, leaving, pile]);
  useEffect(() => {
    if (!leaving) return undefined;
    const timer = setTimeout(() => onDismiss(toast.id), 260);
    return () => clearTimeout(timer);
  }, [leaving, onDismiss, toast.id]);
  return (
    <NoteCard note={toast} className={`toast${leaving ? " leaving" : ""}`} onOpen={onOpen && ((note) => { onDismiss(toast.id); onOpen(note); })}>
      <button type="button" className="note-close" aria-label="Dismiss" onClick={() => setLeaving(true)}>×</button>
    </NoteCard>
  );
}

/// Messages as a pile of cards under the bell: the newest in front, those before it behind
/// and above, spread out while the pointer or focus is on them. `#status` holds the latest
/// and is what screen readers announce.
export function Toasts({ messages: { latest, toasts, dismiss }, onOpen }) {
  const pile = useRef(null);
  return (
    <>
      <p id="status" className={`status${latest.error ? " error" : ""}`} role="status">{latest.text}</p>
      <div id="toasts" className="toasts note-pile" ref={pile}>
        {toasts.map((toast) => <Toast key={toast.id} toast={toast} onDismiss={dismiss} onOpen={onOpen} pile={pile} />)}
      </div>
    </>
  );
}
