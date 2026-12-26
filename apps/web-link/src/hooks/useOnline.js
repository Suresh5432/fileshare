import { useEffect } from "react";

const AGAIN = 20_000;

/// Friends see this account as online while the page is `open` and on the screen.
export function useOnline(open, sayHere) {
  useEffect(() => {
    if (!open) return undefined;
    const tell = () => sayHere(!document.hidden);
    const again = () => { if (!document.hidden) sayHere(true); };
    const leave = () => sayHere(false);
    tell();
    const timer = setInterval(again, AGAIN);
    document.addEventListener("visibilitychange", tell);
    window.addEventListener("pagehide", leave);
    window.addEventListener("pageshow", tell);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", tell);
      window.removeEventListener("pagehide", leave);
      window.removeEventListener("pageshow", tell);
    };
  }, [open, sayHere]);
}
