import { useEffect, useState } from "react";
import { loadNotes, saveNotes } from "../lib/notes.js";

/// Keeps what is under the bell for the next visit, while the account is `open`.
export function useKeptNotes({ notes, restore, clear }, open, getSession) {
  // Whose notes have been put back. Nothing is saved before, or it would replace them.
  const [loaded, setLoaded] = useState(null);
  useEffect(() => {
    if (!open) return undefined;
    const mine = getSession();
    let over = false;
    loadNotes(mine).then((kept) => {
      if (over) return;
      restore(kept);
      setLoaded(mine);
    });
    return () => {
      over = true;
      setLoaded(null);
      // The next account to sign in here sees none of them.
      clear();
    };
  }, [open, getSession, restore, clear]);
  useEffect(() => {
    if (loaded && loaded === getSession()) saveNotes(loaded, notes).catch(() => {});
  }, [loaded, notes, getSession]);
}
