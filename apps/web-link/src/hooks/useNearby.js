import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import * as account from "../lib/account.js";
import { loadSeed } from "../lib/keys.js";
import { loadPeople } from "../lib/people.js";
import { createNearby } from "../lib/nearby.js";
import { createTransfers } from "../lib/transfers.js";

/// Tokens last 15 minutes.
const RENEW = 10 * 60 * 1000;

/// The Nearby page's state. `signedIn` is `undefined` until the browser's storage has been
/// read. The session stays in a ref and never becomes part of what is drawn.
export function useNearby(say) {
  const [signedIn, setSignedIn] = useState(undefined);
  const session = useRef(null);
  const renewed = useRef(0);
  const getSession = useCallback(async () => {
    const mine = session.current;
    if (mine && Date.now() - renewed.current > RENEW) {
      await account.renew(mine);
      renewed.current = Date.now();
    }
    return mine;
  }, []);
  const [transfers] = useState(() => createTransfers());
  const [nearby] = useState(() => createNearby({ say, transfers, getSession }));
  const state = useSyncExternalStore(nearby.subscribe, nearby.getState, nearby.getState);

  useEffect(() => {
    const open = async () => {
      const stored = await account.storedDevice().catch(() => null);
      if (!stored || stored.waiting) return false;
      const mine = await account.authenticate(await loadSeed());
      await loadPeople(mine);
      await account.loadInbox(mine);
      mine.username = (await account.loginOf(mine))?.username;
      session.current = mine;
      renewed.current = Date.now();
      return true;
    };
    open().then(setSignedIn, () => {
      setSignedIn(false);
      say("Your account could not be opened, so your devices and contacts are not shown.", true);
    });
  }, [say]);

  // Leaving the page makes it disappear for others at once.
  useEffect(() => {
    window.addEventListener("pagehide", nearby.leave);
    return () => window.removeEventListener("pagehide", nearby.leave);
  }, [nearby]);

  return { signedIn, state, transfers, nearby };
}
