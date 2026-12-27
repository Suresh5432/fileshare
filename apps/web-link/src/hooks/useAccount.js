import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import * as account from "../lib/account.js";
import { MOST_UNASKED, autosaves, isSaved, keepSaved, markSaved, setAside, startAnew } from "../lib/autosave.js";
import { forgetSeed, loadSeed } from "../lib/keys.js";
import { billingReturn, isPaid } from "../lib/plan.js";
import { countTransfer, loadProfile } from "../lib/profile.js";
import * as chat from "../lib/chat.js";
import { chatPrefs, chime, isMuted, setChatPrefs } from "../lib/chat-prefs.js";
import { createDirect } from "../lib/chat-direct.js";
import { contactDevices } from "../lib/contacts.js";
import { getCrypto } from "../lib/api.js";
import { notifies } from "../lib/notify.js";
import { forgetLinks, keepLink, nameLinks } from "../lib/shared-links.js";
import { forgetLinked, keepLinked, loadLinked } from "../lib/linked-files.js";
import { addFile, clearFiles, forgetFiles, loadFiles, removeFile } from "../lib/file-history.js";
import { describeLink, downloadLink, failureText } from "../lib/download.js";
import { openReceived } from "../lib/save.js";
import { linkIn } from "../lib/sharely-link-core.js";
import { forgetNotes } from "../lib/notes.js";
import * as stickers from "../lib/own-stickers.js";
import * as people from "../lib/people.js";
import { createNearby } from "../lib/nearby.js";
import { createTransfers } from "../lib/transfers.js";

const CLOSED = { open: false, id: null, devices: [], contacts: [], people: [], groups: [], avatar: null, inbox: [], linked: [], files: [], links: [], chats: {}, shown: { seen: true, online: true }, chat: null, direct: null, plan: null, created: null, login: null };
/// Tokens last 15 minutes.
const RENEW = 10 * 60 * 1000;
/// How often to look for new files and requests while the page is in view.
const LOOK = 15 * 1000;
const wait = (time) => new Promise((resolve) => { setTimeout(resolve, time); });

/// The web account's state and everything that can be done with it. The session, which
/// holds the device's key, stays in a ref and never becomes part of what is drawn.
export function useAccount(say) {
  const [transfers] = useState(() => createTransfers({ onDone: (done) => countTransfer(session.current, done) }));
  const [nearby] = useState(() => createNearby({
    say, transfers, getSession: async () => session.current, onMoved: (file) => moved.current(session.current, file),
  }));
  // `undefined` until the browser's storage has been read.
  const [stored, setStored] = useState(undefined);
  const [view, setView] = useState(CLOSED);
  // What stands between the visitor and the account: why opening it failed, or the
  // devices to choose from when there are too many.
  const [gate, setGate] = useState({});
  // The link made without an account, with what can delete it.
  const [guestLink, setGuestLink] = useState(null);
  const session = useRef(null);
  // Adds a file to the history of what was sent and received.
  const moved = useRef(null);
  // What is drawn, for work that began before it was.
  const viewed = useRef(view);
  useEffect(() => { viewed.current = view; }, [view]);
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
      if (!mine || (document.hidden && !autosaves() && !chatPrefs().files && !notifies()) || Date.now() - renewed < RENEW) return;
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
      update(mine, { devices: mine.devices, contacts: people.listed(mine.contacts), people: mine.people, groups: mine.groups, findable: mine.findable, blocked: mine.blocked });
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
    // The chat on the screen, whose messages need no notification.
    let watched = null;
    const showChats = async (mine = session.current) => {
      const { chats, shown } = await chat.loadChats(mine);
      update(mine, { chats, shown });
      return chats;
    };
    const showMessages = async (mine, key, before) => {
      const page = await chat.loadMessages(mine, key, before);
      if (session.current !== mine) return page;
      setView((view) => (view.chat?.key !== key ? view
        : { ...view, chat: { key, extra: unstored(mine, key, page), ...chat.mergeMessages(view.chat.messages && view.chat, page, Boolean(before)) } }));
      return page;
    };
    /// Load everything that is shown of a chat again, as when something in it was changed.
    const showAgain = async (mine, key) => {
      const first = viewed.current.chat?.key === key ? viewed.current.chat.messages?.[0]?.id ?? Infinity : Infinity;
      let page = await chat.loadMessages(mine, key);
      while (page.more && page.messages[0].id > first) {
        const older = await chat.loadMessages(mine, key, page.messages[0].id);
        page = { messages: [...older.messages, ...page.messages], more: older.more };
      }
      if (session.current !== mine) return;
      setView((view) => (view.chat?.key !== key ? view : { ...view, chat: { key, extra: unstored(mine, key, page), ...page } }));
    };
    /// Change something in a chat, and show it.
    const changeChat = async (key, action) => {
      const mine = session.current;
      await action(mine);
      await Promise.all([showAgain(mine, key), showChats(mine)]);
    };
    /// Messages of this chat that the server does not have yet, less those of a page of it.
    const unstored = (mine, key, { messages } = { messages: [] }) => {
      mine.extra = (mine.extra ?? []).filter((one) => !messages.some(({ messageId }) => messageId === one.message.messageId));
      return mine.extra.filter((one) => one.key === key).map(({ message }) => message);
    };
    const showExtra = (mine, key, message) => {
      mine.extra = [...(mine.extra ?? []).filter((one) => one.message.messageId !== message.messageId), { key, message }];
      if (session.current !== mine) return;
      setView((view) => ({
        ...view,
        chats: { ...view.chats, [key]: { newest: 0, unread: 0, ...view.chats[key], last: message } },
        chat: view.chat?.key === key ? { ...view.chat, extra: unstored(mine, key) } : view.chat,
      }));
    };
    const dropExtra = (mine, id) => { mine.extra = (mine.extra ?? []).filter((one) => one.message.messageId !== id); };
    const tell = (mine, key, message) => {
      const { sender } = message;
      const text = chat.wordsOf(message);
      if (isMuted(key) || (watched === key && !document.hidden && document.hasFocus())) return;
      const who = chat.chatWith(mine, key, mine.user);
      const from = who?.group && who.members.get(sender);
      const prefs = chatPrefs();
      if (prefs.sound) chime();
      const words = !prefs.words ? "New message" : text.length > 120 ? `${text.slice(0, 120).trimEnd()}...` : text;
      const by = from && people.personName(from);
      if (who) {
        say(`${by ? `${by} in ${who.name}` : who.name}: ${words}`, false, undefined,
          { kind: "message", title: who.name, detail: by ? `${by}: ${words}` : words, to: `people/${key}` });
      }
    };
    const direct = createDirect({
      getSession: () => session.current,
      async devicesOf(key) {
        const { w: wasm } = await getCrypto();
        return session.current.contacts.filter(({ user }) => user === key).flatMap((contact) => contactDevices(wasm, contact));
      },
      /// A message that came directly. The server's copy takes its place later.
      async hear(key, envelope, device) {
        const mine = session.current;
        if (people.isBlocked(mine, key)) return false;
        const at = Math.floor(Date.now() / 1000);
        const message = await chat.openMessage(mine, key, { ...envelope, sender: key, sender_device: device.id, sent_at: at });
        if (!chat.wordsOf(message) && !message.file) return false;
        mine.told ??= new Set();
        if (mine.told.has(message.messageId)) return true;
        mine.told.add(message.messageId);
        showExtra(mine, key, message);
        if (chat.wordsOf(message)) tell(mine, key, message);
        return true;
      },
      onChange: () => change({ direct: direct.linked() }),
    });
    let storing = false;
    /// Store what only went directly so far, in order, as soon as the server is there.
    const store = async (mine) => {
      if (storing) return;
      storing = true;
      try {
        for (let next; session.current === mine && (next = chat.waiting(mine)[0]);) {
          await chat.postMessage(mine, next.key, next.envelope).catch((error) => {
            // Refused for good, as when they are no friends any more.
            if (![400, 403, 404].includes(error.status)) throw error;
          });
          chat.setWaiting(mine, chat.waiting(mine).filter((one) => one.envelope.message_id !== next.envelope.message_id));
          await showMessages(mine, next.key).catch(() => {});
        }
      } catch {
        // The next look at the news tries again.
      } finally {
        storing = false;
      }
    };
    const showLinks = async (mine = session.current) =>
      update(mine, { links: await nameLinks(mine, await account.listLinks(mine.token)) });
    const showPlan = async (mine = session.current) => {
      const plan = await account.loadPlan(mine.token);
      update(mine, { plan });
      return isPaid(plan.entitlement);
    };
    // Files behind links that were opened, newest first.
    let linked = [];
    const setLinked = (list) => {
      linked = list;
      change({ linked });
      if (session.current) keepLinked(session.current, linked).catch(() => {});
    };
    const changeLinked = (id, values) => setLinked(linked.map((one) => (one.id === id ? { ...one, ...values } : one)));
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

    /// Show the history after a change to it.
    const showFiles = async (work, mine = session.current) => update(mine, { files: await work(mine) });
    moved.current = (mine, file) => {
      if (mine && session.current === mine) showFiles(() => addFile(mine, file), mine).catch(() => {});
    };

    const showLogin = async (mine = session.current) =>
      update(mine, { login: await account.loadLogin(mine) });

    const showPicture = async (mine = session.current) => {
      const { username, avatar } = await loadProfile(mine);
      // What people nearby see.
      mine.username = username;
      update(mine, { avatar });
    };

    /// Sign in with this browser's key and show the account.
    const open = async (seed) => {
      say("Signing in…", false, "quiet");
      session.current = await account.authenticate(seed);
      await Promise.all([showPlan(), refresh().then(() => showLogin()), showLinks(), showPicture()]);
      // Afterwards, as it takes knowing the people to read what they said last.
      await showChats();
      setGate({});
      change({ open: true, id: { user: session.current.user, device: session.current.device } });
      say("Signed in.", false, "quiet");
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
      getSession: () => session.current,
      showPicture: (avatar) => change({ avatar }),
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
      /// `accepted`, here and below, shows that the emailed code was right.
      async create(typed, accepted) {
        say("Creating your account…");
        await account.createAccount(typed);
        await accepted?.();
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
      async reset(name, code, password, accepted) {
        say("Checking the code…");
        unlocked.current = await account.reset(name, code, password);
        await accepted?.();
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
      async setLogin(typed, accepted) {
        await account.setLogin(session.current, typed);
        await accepted?.();
        await showLogin();
        say("You can now sign in with your password in any browser.", false, undefined, { to: "settings" });
      },
      async changePassword(login, password) {
        await account.changePassword(session.current, login, password);
        await showLogin();
        say("Your password was changed.", false, undefined, { to: "settings" });
      },
      async changeContact(login, typed, code, accepted) {
        await account.changeContact(session.current, login, typed, code);
        await accepted?.();
        await showLogin();
        say("Saved. Sign in with it from now on.", false, undefined, { to: "settings" });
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
        nearby.reset();
        if (mine) {
          chat.setWaiting(mine, []);
          forgetNotes(mine);
          forgetLinks(mine);
          forgetLinked(mine);
          forgetFiles(mine);
          setChatPrefs({ muted: [] });
          startAnew();
          stickers.forgetStickers(mine);
        }
        direct.watch(null);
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
          ...inbox.map((share) => [share.share_id, share.sender && `${share.sender.name} sent you ${share.name ?? "a file"}.`,
            { kind: "waiting", title: share.name ?? "A file", label: `${share.sender?.name} sent you`, to: "receive" }]),
          ...mine.people.filter(({ state }) => state === "asks").map((one) => [one.user_id, `${people.personName(one)} wants to be your friend.`,
            { kind: "waiting", title: people.personName(one), label: "wants to be your friend", to: "people" }]),
          ...mine.groups.filter(({ accepted }) => !accepted).map((group) => [group.group_id, `You are invited to the group ${group.name}.`,
            { kind: "waiting", title: group.name, label: "invites you to the group", to: "people" }]),
        ];
        // What was there when the page opened is on it already.
        if (mine.seen) for (const [id, text, about] of news) if (text && !seen.has(id)) say(text, false, undefined, about);
        mine.seen = new Set(news.map(([id]) => id));
        // One after another, and each tried once: what fails or is cancelled waits for a click.
        const aside = setAside(inbox.map((share) => share.share_id));
        for (const share of inbox) {
          if (session.current !== mine) return;
          const id = share.share_id;
          const wanted = !people.isBlocked(mine, share.sender?.contact?.user) && people.isInChat(share.sender, mine.people)
            ? chatPrefs().files && !aside.has(id) && share.size_bytes <= MOST_UNASKED
            : autosaves() && people.isTrusted(share.sender);
          if (!wanted || share.saved || tried.has(id)) continue;
          // Another tab may be saving it, or have done so.
          await navigator.locks.request(`sharely-save-${id}`, { ifAvailable: true }, async (lock) => {
            if (lock && !isSaved(id)) await this.receive(share, async () => {});
          }).catch((error) => say(error.message, true));
        }
      },
      /// Save a waiting file. Returns whether it still waits for `remove`, as when the
      /// browser cannot tell that the download arrived.
      async receive(share, fold) {
        const id = share.share_id;
        if (saving.has(id)) throw new Error("That file is already being saved.");
        saving.add(id);
        tried.add(id);
        const mine = session.current;
        const result = await account.receive(share, mine, show).finally(() => saving.delete(id));
        if (!result) {
          say("");
          return false;
        }
        moved.current(mine, { direction: "received", name: result.name, size: share.size_bytes, who: share.sender?.name });
        if (!result.onDisk) {
          markSaved(id);
          setView((view) => ({ ...view, inbox: view.inbox.map((one) => (one.share_id === id ? { ...one, saved: true } : one)) }));
          say(`${result.name} is in your downloads. Delete it from the inbox once you have it.`, false, undefined,
            { kind: "received", title: result.name, label: "in your downloads", detail: "Delete it from the inbox once you have it.", figure: "100%", to: "receive" });
          return true;
        }
        await dropShare(share, fold);
        say(`Saved ${result.name}.`, false, undefined, { kind: "received", title: result.name, label: "saved", figure: "100%", to: "receive" });
        return false;
      },
      showFiles: () => showFiles(loadFiles),
      removeFile: (id) => showFiles((mine) => removeFile(mine, id)),
      clearFiles: (direction) => showFiles((mine) => clearFiles(mine, direction)),
      /// Put back the files behind links that were opened earlier.
      async showLinked() {
        const mine = session.current;
        const files = await loadLinked(mine);
        if (session.current !== mine) return;
        linked = files;
        change({ linked });
      },
      /// Put the file behind a link in the inbox, and return it.
      async openLink(text) {
        const link = linkIn(text, location.origin);
        const meta = await describeLink(link).catch(() => { throw new Error("Sharely cannot be reached. Check your internet connection."); });
        if (!meta) throw new Error("This link has expired, was switched off, or has reached its download limit.");
        const [url] = /https?:\/\/[^\s<>"']+/i.exec(text);
        const file = { id: link.linkId, url, name: link.name, size: meta.size_bytes, expires: meta.expires_at, saved: false };
        setLinked([file, ...linked.filter(({ id }) => id !== file.id)]);
        say(`${file.name} is in your inbox.`, false, "passing");
        return file;
      },
      async saveLinked({ id, url }) {
        if (saving.has(id)) throw new Error("That file is already being saved.");
        saving.add(id);
        const mine = session.current;
        const showProgress = (progress) => {
          if (session.current !== mine) return;
          linked = linked.map((one) => (one.id === id ? { ...one, progress } : one));
          change({ linked });
        };
        try {
          const link = linkIn(url, location.origin);
          const meta = await describeLink(link).catch(() => { throw new Error("Sharely cannot be reached. Check your internet connection."); });
          if (!meta) throw new Error(`The link to ${link.name} has expired, was switched off, or has reached its download limit.`);
          showProgress(0);
          const onDisk = await downloadLink({
            link, meta, open: (name) => openReceived(name, meta.size_bytes),
            onProgress: (done, total) => showProgress(Math.round((done / total) * 100)),
          }).catch((error) => { throw error?.name === "AbortError" ? error : new Error(failureText(error)); });
          if (session.current !== mine) return;
          changeLinked(id, { saved: true });
          moved.current(mine, { direction: "received", name: link.name, size: meta.size_bytes });
          say(`${onDisk ? "Saved" : "Downloaded"} ${link.name}.`, false, undefined, { kind: "received", title: link.name, label: "saved from a link", figure: "100%", to: "receive" });
        } finally {
          saving.delete(id);
          showProgress(undefined);
        }
      },
      /// Only from this inbox: the link itself belongs to whoever made it.
      async removeLinked({ id }, fold) {
        await fold();
        setLinked(linked.filter((one) => one.id !== id));
      },
      /// Save what is not saved yet, one after another. What fails is said and skipped.
      async saveAll() {
        const works = [
          ...linked.filter(({ saved }) => !saved).map((file) => () => this.saveLinked(file)),
          ...viewed.current.inbox.filter(({ saved, sender }) => !saved && sender).map((share) => () => this.receive(share, async () => {})),
        ];
        for (const work of works) await work().catch((error) => { if (error?.name !== "AbortError") say(error.message, true); });
      },
      async deleteAll() {
        setLinked([]);
        for (const share of viewed.current.inbox) await this.removeShare(share, async () => {});
        say("The inbox is empty.", false, "passing");
      },
      async removeShare(share, fold) {
        await account.finishShare(share, session.current);
        await dropShare(share, fold);
      },

      async send(file, to) {
        const mine = session.current;
        const { receivers, shares } = to.startsWith("group:")
          ? await people.sendToGroup(mine, file, to.slice("group:".length), show)
          : await account.send(mine, file, to, show);
        showPeople(mine);
        moved.current(mine, { direction: "sent", name: file.name, size: file.size, who: receivers });
        say(`Sent ${file.name} to ${receivers}.`, false, undefined,
          { kind: "sent", title: file.name, label: `sent to ${receivers}`, figure: "100%", to: chat.hasChat(mine, to) ? `people/${to}` : "send-view" });
        if (!chat.hasChat(mine, to)) return;
        // The file has arrived either way; the chat only tells of it.
        await chat.sealMessage(mine, to, { file: { name: file.name, size: file.size, shares } })
          .then((envelope) => chat.postMessage(mine, to, envelope)).catch(() => {});
        await showMessages(mine, to).catch(() => {});
      },
      /// Offer a file to one browser nearby, or to all of them. Each decides for itself.
      async sendNearby(file, id) {
        account.chosenFile(file);
        const to = nearby.getState().peers.filter((peer) => !peer.sending && (!id || peer.id === id));
        if (to.length === 0) {
          throw new Error(id ? "They are no longer near you, or already have an offer." : "Nobody is near you yet. Ask them to open Receive in Sharely.");
        }
        for (const peer of to) {
          nearby.send(peer, file).catch((error) => {
            if (error?.name === "AbortError") say("Cancelled.");
            else say(error.message, true);
          });
        }
        say(`Waiting for ${to.length === 1 ? to[0].name : `${to.length} people`} to accept ${file.name}…`);
      },

      openChat(key) {
        const mine = session.current;
        setView((view) => (view.chat?.key === key ? view : { ...view, chat: { key, messages: null, extra: unstored(mine, key), more: false } }));
        // Only friends: a group's messages always go through the server.
        direct.watch(key.startsWith("group:") || people.isBlocked(mine, key) ? null : key);
        return showMessages(mine, key);
      },
      closeChat() {
        direct.watch(null);
        change({ chat: null });
      },
      disconnect: () => direct.watch(null),
      async earlierMessages(key) {
        const mine = session.current;
        await showMessages(mine, key, viewed.current.chat?.messages?.[0]?.id);
      },
      /// Never rejects: the message is shown at once, and says there if it could not be sent.
      /// `content` is `{ text }` or `{ sticker }`; `again` is the one that is tried once more.
      sendMessage(key, content, again) {
        const mine = session.current;
        const messageId = again ?? `new-${crypto.randomUUID()}`;
        const shown = { messageId, sender: mine.user, mine: true, ...content, at: Math.floor(Date.now() / 1000) };
        showExtra(mine, key, { ...shown, state: "sending" });
        // One after another, so that they arrive in order.
        mine.queue = (mine.queue ?? Promise.resolve()).then(() => this.pass(mine, key, content, messageId))
          .catch((error) => showExtra(mine, key, { ...shown, state: "failed", problem: error.message }));
        return mine.queue;
      },
      async pass(mine, key, content, shown) {
        const linked = direct.linked() === key;
        const envelope = await chat.sealMessage(mine, key, content, linked);
        if (linked && await direct.deliver(key, envelope)) {
          const at = Math.floor(Date.now() / 1000);
          const message = await chat.openMessage(mine, key, { ...envelope, sender: mine.user, sender_device: mine.device, sent_at: at });
          dropExtra(mine, shown);
          showExtra(mine, key, message);
          chat.setWaiting(mine, [...chat.waiting(mine), { key, envelope }]);
          // Not awaited: it has arrived, and there may be no internet.
          store(mine);
          return;
        }
        await chat.postMessage(mine, key, envelope);
        dropExtra(mine, shown);
        // It is there; the news shows it too, should this fail.
        await showMessages(mine, key).catch(() => {});
      },
      editMessage: (key, message, text) => changeChat(key, (mine) => chat.editMessage(mine, key, message, text)),
      deleteMessage: (key, message, everyone) => changeChat(key, (mine) => chat.deleteMessage(mine, message, everyone)),
      react: (key, message, emoji) => changeChat(key, (mine) => chat.react(mine, key, message, emoji)),
      clearChat: (key) => changeChat(key, (mine) => chat.clearChat(mine, key)),
      ownStickers: () => stickers.ownStickers(session.current),
      addSticker: (sticker) => stickers.addSticker(session.current, sticker),
      removeSticker: (picture) => stickers.removeSticker(session.current, picture),
      /// The chat `key` is on the screen, read up to the message `id`; null when none is.
      readChat(key, id) {
        watched = key;
        const mine = session.current;
        if (!key || !id || !mine) return;
        setView((view) => (view.chats[key]?.unread ? { ...view, chats: { ...view.chats, [key]: { ...view.chats[key], unread: 0 } } } : view));
        chat.markRead(mine, key, id).catch(() => {});
      },
      async setShown(shown) {
        await chat.setShown(session.current, shown);
        await showChats();
      },
      /// Never rejects: it is said again soon.
      sayHere: async (here) => { if (session.current) await chat.sayHere(session.current, here).catch(() => {}); },
      /// Show messages as they come, until `isOver()`.
      async followChats(isOver) {
        const mine = session.current;
        const over = () => isOver() || session.current !== mine;
        let after = Math.max(0, ...Object.values(viewed.current.chats).map(({ newest }) => newest));
        // Not a mark the server can have, so the first answer comes at once.
        let mark = "";
        while (!over()) {
          try {
            const news = await chat.nextNews(mine, after, mark);
            const { newest, signals } = news;
            if (over()) return;
            store(mine);
            // Opened while the server could not be reached.
            const shown = viewed.current.chat;
            if (shown && !shown.messages) await showMessages(mine, shown.key);
            for (const signal of signals) direct.receive(signal).catch(() => {});
            if (newest === after && news.mark === mark) continue;
            const chats = await showChats(mine);
            // Something was edited, deleted or reacted to.
            const changed = news.mark.split("-").at(-1) !== mark.split("-").at(-1);
            mark = news.mark;
            const open = viewed.current.chat?.key;
            if (open && changed) await showAgain(mine, open);
            else if (open && chats[open]?.newest > after) await showMessages(mine, open);
            let files = false;
            for (const [key, one] of Object.entries(chats)) {
              if (one.newest <= after || one.unread === 0) continue;
              const { messages } = await showMessages(mine, key);
              const fresh = messages.filter((message) => message.id > after && !message.mine && !mine.told?.has(message.messageId));
              files ||= fresh.some(({ file }) => file);
              const last = fresh.findLast(chat.wordsOf);
              if (last) tell(mine, key, last);
            }
            // The file itself is in the inbox, which is otherwise looked at less often.
            if (files) await this.look();
            after = newest;
          } catch {
            // Offline, or this browser's place ran out while the computer slept. Nobody can
            // be said to be online then.
            mark = "";
            setView((view) => (session.current !== mine ? view : { ...view, chats: Object.fromEntries(Object.entries(view.chats).map(([key, one]) => [key, { ...one, online: false }])) }));
            await wait(5000);
          }
        }
      },
      async createLink(file, options) {
        const mine = session.current;
        const { id, url } = await account.createLink(mine, file, options, show);
        const kept = await keepLink(mine, { id, url, name: file.name });
        update(mine, { created: { id, url, name: file.name } });
        say(kept ? "Link ready. It is under the links you have shared." : "Link ready. Copy it now: this browser cannot keep it.");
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
      showLinks: () => showLinks(),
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
        say(state === "friend" ? `You and ${username} are friends now.` : `Friend request sent to ${username}. You can share files once they accept.`, false, undefined,
          { kind: "friend", title: username, label: state === "friend" ? "you are friends now" : "friend request sent", to: "people" });
      },
      async acceptPerson(person) {
        await people.acceptPerson(session.current, person);
        await refresh();
        say(`You and ${people.personName(person)} are friends now.`, false, undefined,
          { kind: "friend", title: people.personName(person), label: "you are friends now", to: `people/${person.user_id}` });
      },
      async dropPerson(person, fold) {
        await people.dropPerson(session.current, person.user_id);
        await fold();
        await refresh();
      },
      async createGroup(name, members, settings) {
        const { group_id: id } = await people.createGroup(session.current, name, members, settings);
        await refresh();
        const detail = members.length > 0 ? "The others are in once they accept." : "Your friends can find and join it.";
        say(`${name.trim()} was created. ${detail}`, false, undefined,
          { kind: "group", title: name.trim(), label: "new group", detail, to: `people/group:${id}` });
        return id;
      },
      googleId: people.googleId,
      googleContacts: (answer) => people.googleContacts(session.current, answer),
      findContacts: (contacts) => people.findContacts(session.current, contacts),
      async setBlocked(person, on) {
        const { user_id: user } = person;
        await people.setBlocked(session.current, user, on);
        await refresh();
        // The direct connection ends with it.
        if (viewed.current.chat?.key === user) direct.watch(on ? null : user);
        await showChats();
        say(on ? `You blocked ${people.personName(person)}.` : `You unblocked ${people.personName(person)}.`, false, "passing");
      },
      async setFindable(on) {
        await people.setFindable(session.current, on);
        await refresh();
      },
      findGroups: (name) => people.findGroups(session.current, name),
      async changeGroup(group, settings) {
        await people.changeGroup(session.current, group, { public: group.public, admin_only: group.admin_only, ...settings });
        await refresh();
      },
      async inviteToGroup(group, member) {
        await people.inviteToGroup(session.current, group, [member.user_id]);
        await refresh();
        say(`${people.personName(member)} was invited to ${group.name}.`, false, undefined,
          { kind: "group", title: group.name, label: `invited ${people.personName(member)}`, to: `people/group:${group.group_id}` });
      },
      async joinGroup(group) {
        await people.joinGroup(session.current, group);
        await refresh();
        say(`You joined ${group.name}.`, false, undefined,
          { kind: "group", title: group.name, label: "you joined", to: `people/group:${group.group_id}` });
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
      /// Move a contact by so many places among the `shown` ones.
      moveContact(contact, by, shown = viewed.current.contacts) {
        const contacts = [...session.current.contacts];
        const place = (one) => contacts.findIndex((other) => account.contactKey(other) === account.contactKey(one));
        const to = place(shown[shown.findIndex((one) => account.contactKey(one) === account.contactKey(contact)) + by]);
        contacts.splice(to, 0, ...contacts.splice(place(contact), 1));
        account.orderContacts(session.current, contacts)
          .catch(() => say("The new order could not be saved.", true));
        showPeople();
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
  }, [say, transfers, nearby, change, showStored]);

  useEffect(() => {
    if (!view.open) return undefined;
    let looking = false;
    const look = async () => {
      if (looking || (document.hidden && !autosaves() && !chatPrefs().files && !notifies())) return;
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

  useEffect(() => {
    if (!view.open) return undefined;
    let over = false;
    actions.followChats(() => over);
    window.addEventListener("pagehide", actions.disconnect);
    return () => {
      over = true;
      window.removeEventListener("pagehide", actions.disconnect);
    };
  }, [actions, view.open]);

  // Leaving the page makes it disappear for others at once.
  useEffect(() => {
    window.addEventListener("pagehide", nearby.unload);
    return () => window.removeEventListener("pagehide", nearby.unload);
  }, [nearby]);

  return { stored, gate, guestLink, view, transfers, nearby, actions };
}
