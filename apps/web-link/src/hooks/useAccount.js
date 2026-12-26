import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import * as account from "../lib/account.js";
import { forgetSeed, saveSeed } from "../lib/keys.js";
import { billingReturn, isPaid } from "../lib/plan.js";
import { createTransfers } from "../lib/transfers.js";

const CLOSED = { open: false, id: null, devices: [], contacts: [], inbox: [], links: [], plan: null, created: null };
const wait = (time) => new Promise((resolve) => { setTimeout(resolve, time); });

/// The web account's state and everything that can be done with it. The session, which
/// holds the device's key, stays in a ref and never becomes part of what is drawn.
export function useAccount(say) {
  const [transfers] = useState(() => createTransfers());
  // `undefined` until the browser's storage has been read.
  const [stored, setStored] = useState(undefined);
  const [view, setView] = useState(CLOSED);
  const session = useRef(null);
  // Why the payment provider sent the user back here, until it has been dealt with.
  const returned = useRef(null);
  const change = useCallback((values) => setView((view) => ({ ...view, ...values })), []);

  const showStored = useCallback(async () => setStored(await account.storedDevice()), []);

  useEffect(() => {
    const reason = billingReturn(location.search);
    if (reason) {
      returned.current = reason;
      // Drop the parameter, so a reload or a bookmark does not repeat the message.
      history.replaceState(null, "", location.pathname);
      say(reason === "done"
        ? "Payment finished. Sign in to see your plan here; the apps show it too."
        : "The payment was cancelled. Your plan has not changed.");
    }
    showStored().catch(() => {
      setStored(null);
      say("This browser does not allow storage, so it cannot keep a device key.", true);
    });
  }, [say, showStored]);

  const actions = useMemo(() => {
    const show = { say, transfers };
    // The device may be forgotten while the server answers; its answer is then dropped.
    const update = (mine, values) => {
      if (session.current === mine) change(values);
    };
    const showPeople = (mine = session.current) =>
      update(mine, { devices: mine.devices, contacts: mine.contacts });
    const refresh = async () => {
      const mine = session.current;
      const inbox = await account.loadInbox(mine);
      update(mine, { inbox });
      showPeople(mine);
    };
    const showLinks = async (mine = session.current) =>
      update(mine, { links: await account.listLinks(mine.token) });
    const showPlan = async (mine = session.current) => {
      const plan = await account.loadPlan(mine.token);
      update(mine, { plan });
      return isPaid(plan.entitlement);
    };
    const dropShare = async (share, fold) => {
      await fold();
      setView((view) => ({ ...view, inbox: view.inbox.filter((one) => one.share_id !== share.share_id) }));
    };

    /// After a payment the provider tells the server separately, usually within
    /// seconds, so check for a while before asking the user to come back.
    const awaitPaidPlan = async () => {
      const mine = session.current;
      for (let attempt = 0; attempt < 20; attempt += 1) {
        // The user may have forgotten the device meanwhile.
        if (session.current !== mine) return;
        if (await showPlan(mine)) {
          say("Thank you. Your paid plan is active.");
          return;
        }
        // Said once, so it does not cover what other buttons report.
        if (attempt === 0) say("Signed in. Waiting for the payment to be confirmed…");
        await wait(3000);
      }
      say("The payment is not confirmed yet. If you completed it, sign in again in a few minutes.");
    };

    /// Sign in and show the account. `accepted` runs once the seed has proved good, before
    /// the page says so.
    const open = async (seed, accepted = async () => {}) => {
      say("Signing in…");
      session.current = await account.authenticate(seed);
      await Promise.all([showPlan(), refresh(), showLinks()]);
      await accepted();
      change({ open: true, id: { user: session.current.user, device: session.current.device } });
      say("Signed in.");
      if (returned.current === "done") {
        returned.current = null;
        // Not awaited: the rest of the page is usable meanwhile.
        awaitPaidPlan().catch((error) => say(error.message, true));
      }
    };

    return {
      async create(name) {
        const seed = await account.createAccount(name);
        await showStored();
        await open(seed);
        say("Account created. Add a second device soon: if this browser's data is cleared, nothing else can open the account.");
      },
      async join(user, name) {
        await account.askToJoin(user, name);
        await showStored();
        say("");
      },
      async finishJoining() {
        const seed = await account.finishJoining();
        await showStored();
        await open(seed);
      },
      async signIn(typed, accepted) {
        const { seed, typed: isNew } = await account.chooseSeed(typed);
        await open(seed, async () => {
          if (isNew) await saveSeed(seed);
          accepted();
        });
        await showStored();
      },
      async forget() {
        await forgetSeed();
        session.current = null;
        setView(CLOSED);
        // Forgetting the device forgets what it moved, too.
        transfers.clear();
        await showStored();
        say("This browser no longer has the device's key.");
      },

      refresh,
      /// Save a waiting file. Returns whether it still waits for `remove`, as when the
      /// browser cannot tell that the download arrived.
      async receive(share, fold) {
        const result = await account.receive(share, session.current, show);
        if (!result) {
          say("");
          return false;
        }
        if (!result.onDisk) {
          say(`${result.name} is in your downloads. Remove it from the inbox once you have it.`);
          return true;
        }
        await dropShare(share, fold);
        say(`Saved ${result.name}.`);
        return false;
      },
      async removeShare(share, fold) {
        await account.finishShare(share, session.current);
        await dropShare(share, fold);
      },

      async send(file, to) {
        const mine = session.current;
        const receivers = await account.send(mine, file, to, show);
        showPeople(mine);
        say(`Sent ${file.name} to ${receivers}.`);
      },
      async createLink(file, options) {
        const mine = session.current;
        const url = await account.createLink(mine.token, file, options, show);
        update(mine, { created: { url, name: file.name } });
        say("Link ready. Copy it now: it cannot be shown again.");
        await showLinks(mine);
      },
      async revokeLink(id, fold) {
        await account.revokeLink(session.current.token, id);
        await fold();
        setView((view) => ({ ...view, links: view.links.filter((link) => link.link_id !== id) }));
      },

      async addContact(name, code) {
        const added = await account.addContact(session.current, name, code);
        await refresh();
        say(`${added} was added.`);
      },
      async removeContact(contact, fold) {
        await account.removeContact(session.current, contact);
        await fold();
        await refresh();
      },
      favourContact(contact, favourite) {
        account.favourContact(session.current, contact, favourite)
          .catch(() => say("The favourite could not be saved.", true));
        showPeople();
      },
      moveContact(from, to) {
        const contacts = [...session.current.contacts];
        contacts.splice(to, 0, ...contacts.splice(from, 1));
        account.orderContacts(session.current, contacts)
          .catch(() => say("The new order could not be saved.", true));
        showPeople();
      },

      readRequest: (text) => account.readRequest(session.current, text),
      async approve(asked) {
        const mine = session.current;
        const devices = await account.approveRequest(mine, asked);
        await refresh();
        say(await account.finishDeviceChange(mine, devices,
          `${asked.name} was added. Finish joining on that device.`, say));
      },
      async removeDevice({ id, name }, fold) {
        const mine = session.current;
        const devices = await account.removeDevice(mine, id);
        await fold();
        await refresh();
        say(await account.finishDeviceChange(mine, devices, `${name} was removed.`, say));
      },

      async upgrade() {
        const url = await account.checkoutPage(session.current.token);
        if (url) {
          location.assign(url);
          return;
        }
        // Bought on another device since this page loaded.
        await showPlan();
        say("This account already has a subscription.");
      },
      async manageBilling() {
        location.assign(await account.billingPage(session.current.token));
      },
    };
  }, [say, transfers, change, showStored]);

  return { stored, view, transfers, actions };
}
