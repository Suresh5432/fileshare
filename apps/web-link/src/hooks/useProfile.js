import { useCallback, useEffect, useMemo, useState } from "react";
import * as profile from "../lib/profile.js";

/// What the profile screen shows, loaded anew each time it opens. `getSession()` is the
/// signed-in session, and `onPicture` hears of a new picture.
export function useProfile({ say, open, getSession, onPicture }) {
  const [view, setView] = useState({ mine: null, history: null, filter: "all" });
  const change = useCallback((values) => setView((now) => ({ ...now, ...values })), []);

  const actions = useMemo(() => {
    const wanted = (filter) => (filter === "all" ? {} : { direction: filter });
    const load = async (filter = "all") => {
      const mine = getSession();
      const [about, history] = await Promise.all([profile.loadProfile(mine), profile.loadHistory(mine, wanted(filter))]);
      if (getSession() === mine) change({ mine: about, history, filter });
    };
    return {
      load,
      async more(history, filter) {
        const next = await profile.loadHistory(getSession(), { ...wanted(filter), before: history.transfers.at(-1).id });
        change({ history: { ...next, transfers: [...history.transfers, ...next.transfers] } });
      },
      async choose(mine, avatar) {
        change({ mine: { ...mine, avatar } });
        try {
          await profile.chooseAvatar(getSession(), avatar);
        } catch (error) {
          change({ mine });
          throw error;
        }
        onPicture(avatar);
        say(avatar === null ? "Your picture was removed." : "Your picture was changed.");
      },
      async clear() {
        await profile.clearHistory(getSession());
        await load();
        say("Your history and totals were cleared.");
      },
    };
  }, [change, say, getSession, onPicture]);

  useEffect(() => {
    if (open) actions.load().catch((error) => say(`Your profile could not be opened. ${error.message}`, true));
  }, [actions, open, say]);
  return { view, actions };
}
