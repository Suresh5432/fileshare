import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import * as account from "../lib/account.js";
import { loadSeed } from "../lib/keys.js";
import * as profile from "../lib/profile.js";

/// Tokens last 15 minutes.
const RENEW = 10 * 60 * 1000;

/// The profile page's state. `signedIn` is `undefined` until that is known.
export function useProfile(say) {
  const [view, setView] = useState({ signedIn: undefined, mine: null, history: null, filter: "all" });
  const session = useRef(null);
  const renewed = useRef(0);
  const change = useCallback((values) => setView((now) => ({ ...now, ...values })), []);

  const actions = useMemo(() => {
    const signed = async () => {
      if (Date.now() - renewed.current > RENEW) {
        await account.renew(session.current);
        renewed.current = Date.now();
      }
      return session.current;
    };
    const wanted = (filter) => (filter === "all" ? {} : { direction: filter });
    const load = async (filter = "all") => {
      const mine = await signed();
      const [about, history] = await Promise.all([profile.loadProfile(mine), profile.loadHistory(mine, wanted(filter))]);
      change({ signedIn: true, mine: about, history, filter });
    };
    return {
      async open() {
        const stored = await account.storedDevice();
        if (!stored || stored.waiting) {
          change({ signedIn: false });
          return;
        }
        session.current = await account.authenticate(await loadSeed());
        renewed.current = Date.now();
        await load();
      },
      load,
      async more(history, filter) {
        const next = await profile.loadHistory(await signed(), { ...wanted(filter), before: history.transfers.at(-1).id });
        change({ history: { ...next, transfers: [...history.transfers, ...next.transfers] } });
      },
      async choose(mine, avatar) {
        change({ mine: { ...mine, avatar } });
        try {
          await profile.chooseAvatar(await signed(), avatar);
        } catch (error) {
          change({ mine });
          throw error;
        }
        say(avatar === null ? "Your picture was removed." : "Your picture was changed.");
      },
      async clear() {
        await profile.clearHistory(await signed());
        await load();
        say("Your history and totals were cleared.");
      },
    };
  }, [change, say]);

  useEffect(() => {
    actions.open().catch((error) => {
      change({ signedIn: false });
      say(`Your account could not be opened. ${error.message}`, true);
    });
  }, [actions, change, say]);
  return { view, actions };
}
