import { useCallback, useRef, useState } from "react";
import { useSay } from "./useMessages.jsx";

/// Run a button's work, `action`: `[run, busy]`. One run at a time, and what goes wrong is said.
export function useAction(action) {
  const say = useSay();
  const [busy, setBusy] = useState(false);
  const running = useRef(false);
  const run = useCallback(async (...values) => {
    if (running.current) return;
    running.current = true;
    setBusy(true);
    try {
      await action(...values);
    } catch (error) {
      if (error?.name === "AbortError") say("Cancelled.");
      else say(error?.message || "Something went wrong. Try again.", true);
    } finally {
      running.current = false;
      setBusy(false);
    }
  }, [action, say]);
  return [run, busy];
}
