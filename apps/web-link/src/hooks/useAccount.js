import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import * as account from "../lib/account.js";
import { autosaves, isSaved, keepSaved, markSaved } from "../lib/autosave.js";
import { forgetSeed, loadSeed } from "../lib/keys.js";
import { billingReturn, isPaid } from "../lib/plan.js";
import { countTransfer, loadProfile } from "../lib/profile.js";
import * as people from "../lib/people.js";
import { createTransfers } from "../lib/transfers.js";

const CLOSED = { open: false, id: null, devices: [], contacts: [], people: [], groups: [], avatar: null, inbox: [], links: [], plan: null, created: null, login: null };
/// Tokens last 15 minutes.
const RENEW = 10 * 60 * 1000;
/// How often to look for new files and requests while the page is in view.
const LOOK = 15 * 1000;
const wait = (time) => new Promise((resolve) => { setTimeout(resolve, time); });

/// The web account's state and everything that can be done with it. The session, which
/// holds the device's key, stays in a ref and never becomes part of what is drawn.
export function useAccount(say) {
  const [transfers] = useState(() => createTransfers({ onDone: (done) => countTransfer(session.current, done) }));
  // `undefined` until the browser's storage has been read.
  const [stored, setStored] = useState(undefined);
  const [view, setView] = useState(CLOSED);
  // What stands between the visitor and the account: why opening it failed, or the
  // devices to choose from when there are too many.
  const [gate, setGate] = useState({});
  // The link made without an account, with what can delete it.
  const [guestLink, setGuestLink] = useState(null);
  const session = useRef(null);
  // An account whose password was right, until this browser has a place in it.
  const unlocked = useRef(null);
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
        ? "Payment finished. Opening your account…"
        : "The payment was cancelled. Your plan has not changed.");
    }
    showStored().catch(() => {
      setStored(null);
      say("This browser does not allow storage, so it cannot stay signed in.", true);
    });
  }, [say, showStored]);

  // Keep the session going while the page is open, also after the computer slept.
  useEffect(() => {
    let renewed = Date.now();
    const renew = () => {
      const mine = session.current;
      if (!mine || (document.hidden && !autosaves()) || Date.now() - renewed < RENEW) return;
      renewed = Date.now();
      account.renew(mine).catch(() => { renewed = 0; });
    };
    const timer = setInterval(renew, 60 * 1000);
    document.addEventListener("visibilitychange", renew);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", renew);
    };
  }, []);

  const actions = useMemo(() => {
    const show = { say, transfers };
    // Files being saved, and those this page has tried to.
    const saving = new Set();
    const tried = new Set();
    // The device may be forgotten while the server answers; its answer is then dropped.
    const update = (mine, values) => {
      if (session.current === mine) change(values);
    };
    const showPeople = (mine = session.current) =>
      update(mine, { devices: mine.devices, contacts: people.listed(mine.contacts), people: mine.people, groups: mine.groups });
    const refresh = async () => {
      const mine = session.current;
      await people.loadPeople(mine);
      const waiting = await people.nameInbox(mine, await account.loadInbox(mine));
      keepSaved(waiting.map((share) => share.share_id));
      const inbox = waiting.map((share) => ({ ...share, saved: isSaved(share.share_id) }));
      update(mine, { inbox });
      showPeople(mine);
      return inbox;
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
        if (attempt === 0) say("Waiting for the payment to be confirmed…");
        await wait(3000);
      }
      say("The payment is not confirmed yet. If you completed it, reload this page in a few minutes.");
    };

    const showLogin = async (mine = session.current) =>
      update(mine, { login: await account.loadLogin(mine) });

    const showPicture = async (mine = session.current) =>
      update(mine, { avatar: (await loadProfile(mine)).avatar });

    /// Sign in with this browser's key and show the account.
    const open = async (seed) => {
      say("Signing in…");
      session.current = await account.authenticate(seed);
      await Promise.all([showPlan(), refresh().then(() => showLogin()), showLinks(), showPicture()]);
      setGate({});
      change({ open: true, id: { user: session.current.user, device: session.current.device } });
      say("Signed in.");
      if (returned.current === "done") {
        returned.current = null;
        // Not awaited: the rest of the page is usable meanwhile.
        awaitPaidPlan().catch((error) => say(error.message, true));
      }
    };

    /// Take a place in the unlocked account, or ask which device should give up its own.
    /// The page opens the account once it is stored.
    const enter = async () => {
      try {
        await account.enter(unlocked.current, say);
      } catch (error) {
        await forgetSeed();
        if (error.full) setGate({ full: error.full });
        throw error;
      }
      unlocked.current = null;
      setGate({});
      await showStored();
    };

    return {
      /// Open the account this browser already belongs to.
      async resume() {
        try {
          await open(await loadSeed());
        } catch (error) {
          session.current = null;
          setGate({
            problem: error.status === 401
              ? "This browser was removed from the account. Forget it here to sign in again."
              : "Your account could not be opened.",
          });
          throw error;
        }
      },
      async create(typed) {
        say("Creating your account…");
        await account.createAccount(typed);
        await showStored();
        say("Account created.");
      },
      async signIn(name, password) {
        say("Checking your password…");
        unlocked.current = await account.unlock(name, password);
        await enter();
      },
      /// Send a code to a new address. Returns the address, or `null` if none is needed.
      async sendCode(typed) {
        const sentTo = await account.sendCode(typed, session.current);
        if (sentTo) say(`We sent a code to ${sentTo}.`);
        return sentTo;
      },
      async sendReset(name) {
        await account.sendReset(name);
        say("If that account has a confirmed email address, a code is on its way to it.");
        return "your email address";
      },
      async reset(name, code, password) {
        say("Checking the code…");
        unlocked.current = await account.reset(name, code, password);
        await enter();
      },
      /// Remove a device from a full account, then sign in.
      async makeRoom({ id }, fold) {
        const { keeper } = unlocked.current;
        const devices = await account.removeDevice(keeper, id);
        await fold();
        await account.finishDeviceChange(keeper, devices, "", say);
        await enter();
      },
      /// Put the choice of devices away.
      passGate() {
        unlocked.current = null;
        setGate({});
      },
      async setLogin(typed) {
        await account.setLogin(session.current, typed);
        await showLogin();
        say("You can now sign in with your password in any browser.");
      },
      async changePassword(login, password) {
        await account.changePassword(session.current, login, password);
        await showLogin();
        say("Your password was changed.");
      },
      async changeContact(login, typed, code) {
        await account.changeContact(session.current, login, typed, code);
        await showLogin();
        say("Saved. Sign in with it from now on.");
      },

      async join(user) {
        await account.askToJoin(user);
        await showStored();
        say("");
      },
      async finishJoining() {
        await account.finishJoining();
        await showStored();
      },
      /// Leave the account, if its password can bring this browser back; else only forget it.
      async forget() {
        const mine = session.current;
        const left = mine ? await account.signOut(mine, say) : (await forgetSeed(), false);
        session.current = null;
        // Together: an account that is closed but still stored would be opened again.
        setStored(null);
        setView(CLOSED);
        setGate({});
        setGuestLink(null);
        // Forgetting the device forgets what it moved, too.
        transfers.clear();
        say(left ? "Signed out." : "This browser forgot the account. If your other devices still list it, remove it there.");
      },

      refresh,
      /// Look for what others did meanwhile, and tell the user of it.
      async look() {
        const mine = session.current;
        if (!mine) return;
        const { seen = new Set() } = mine;
        const inbox = await refresh();
        if (session.current !== mine) return;
        const news = [
          // One from someone unknown is noted too, so that adding them later is no news of it.
          ...inbox.map((share) => [share.share_id, share.sender && `${share.sender.name} sent you ${share.name ?? "a file"}.`]),
          ...mine.people.filter(({ state }) => state === "asks").map((one) => [one.user_id, `${people.personName(one)} wants to be your friend.`]),
          ...mine.groups.filter(({ accepted }) => !accepted).map((group) => [group.group_id, `You are invited to the group ${group.name}.`]),
        ];
        // What was there when the page opened is on it already.
        if (mine.seen) for (const [id, text] of news) if (text && !seen.has(id)) say(text);
        mine.seen = new Set(news.map(([id]) => id));
        // One after another, and each tried once: what fails or is cancelled waits for a click.
        for (const share of inbox) {
          if (!autosaves() || session.current !== mine) return;
          if (!share.sender || share.saved || tried.has(share.share_id)) continue;
          await this.receive(share, async () => {}).catch((error) => say(error.message, true));
        }
      },
      /// Save a waiting file. Returns whether it still waits for `remove`, as when the
      /// browser cannot tell that the download arrived.
      async receive(share, fold) {
        const id = share.share_id;
        if (saving.has(id)) throw new Error("That file is already being saved.");
        saving.add(id);
        tried.add(id);
        const result = await account.receive(share, session.current, show).finally(() => saving.delete(id));
        if (!result) {
          say("");
          return false;
        }
        if (!result.onDisk) {
          markSaved(id);
          setView((view) => ({ ...view, inbox: view.inbox.map((one) => (one.share_id === id ? { ...one, saved: true } : one)) }));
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
        const receivers = to.startsWith("group:")
          ? await people.sendToGroup(mine, file, to.slice("group:".length), show)
          : await account.send(mine, file, to, show);
        showPeople(mine);
        say(`Sent ${file.name} to ${receivers}.`);
      },
      async createLink(file, options) {
        const mine = session.current;
        const { url } = await account.createLink(mine, file, options, show);
        update(mine, { created: { url, name: file.name } });
        say("Link ready. Copy it now: it cannot be shown again.");
        await showLinks(mine);
      },
      /// Share a file without an account. Its link can be deleted here while this page is open.
      async shareAsGuest(file, options) {
        const link = await account.createLink(null, file, options, show);
        setGuestLink({ ...link, name: file.name });
        say("Link ready. Copy it now: it cannot be shown again.");
      },
      async deleteGuestLink({ id, token }) {
        await account.revokeLink(token, id);
        setGuestLink(null);
        say("The link was deleted.");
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
      async askPerson(name) {
        const { username, state } = await people.askPerson(session.current, name);
        await refresh();
        say(state === "friend" ? `You and ${username} are friends now.` : `Friend request sent to ${username}. You can share files once they accept.`);
      },
      async acceptPerson(person) {
        await people.acceptPerson(session.current, person);
        await refresh();
        say(`You and ${people.personName(person)} are friends now.`);
      },
      async dropPerson(person, fold) {
        await people.dropPerson(session.current, person.user_id);
        await fold();
        await refresh();
      },
      async createGroup(name, members) {
        await people.createGroup(session.current, name, members);
        await refresh();
        say(`${name.trim()} was created. The others are in once they accept.`);
      },
      async inviteToGroup(group, member) {
        await people.inviteToGroup(session.current, group, [member.user_id]);
        await refresh();
        say(`${people.personName(member)} was invited to ${group.name}.`);
      },
      async joinGroup(group) {
        await people.joinGroup(session.current, group);
        await refresh();
        say(`You joined ${group.name}.`);
      },
      /// Leave a group or decline its invitation, or take `member` out of an own one.
      async leaveGroup(group, member) {
        await people.leaveGroup(session.current, group, member?.user_id);
        await refresh();
      },
      async deleteGroup(group) {
        await people.deleteGroup(session.current, group);
        await refresh();
        say(`${group.name} was deleted.`);
      },
      async removeContact(contact, fold) {
        const mine = session.current;
        if (mine.people.some((one) => one.user_id === contact.user)) await people.dropPerson(mine, contact.user);
        await account.removeContact(mine, contact);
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

  useEffect(() => {
    if (!view.open) return undefined;
    let looking = false;
    const look = async () => {
      if (looking || (document.hidden && !autosaves())) return;
      looking = true;
      // The next look tries again.
      await actions.look().catch(() => {});
      looking = false;
    };
    look();
    const timer = setInterval(look, LOOK);
    document.addEventListener("visibilitychange", look);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", look);
    };
  }, [actions, view.open]);

  return { stored, gate, guestLink, view, transfers, actions };
}
