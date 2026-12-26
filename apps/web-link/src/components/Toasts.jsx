import { useEffect, useLayoutEffect, useRef, useState } from "react";

const SHOWN = 5000;

function Toast({ toast, onDismiss, pile }) {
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
    <div className={`toast${toast.error ? " error" : ""}${leaving ? " leaving" : ""}`}>
      <p>{toast.text}</p>
      <button type="button" aria-label="Dismiss" onClick={() => setLeaving(true)}>×</button>
    </div>
  );
}

/// Messages as a pile under the bell: the newest in front, all of them spread out while the pointer or
/// focus is on it. `#status` holds the latest and is what screen readers announce.
export function Toasts({ messages: { latest, toasts, dismiss } }) {
  const pile = useRef(null);
  useLayoutEffect(() => {
    let above = 0;
    [...pile.current.children].forEach((toast, index) => {
      toast.style.setProperty("--index", String(index));
      toast.style.setProperty("--above", `${above}px`);
      above += toast.offsetHeight + 10;
    });
    pile.current.style.setProperty("--spread", `${above}px`);
  }, [toasts]);
  return (
    <>
      <p id="status" className={`status${latest.error ? " error" : ""}`} role="status">{latest.text}</p>
      <div id="toasts" className="toasts" ref={pile}>
        {toasts.map((toast) => <Toast key={toast.id} toast={toast} onDismiss={dismiss} pile={pile} />)}
      </div>
    </>
  );
}
