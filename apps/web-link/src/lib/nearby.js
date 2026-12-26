// Finding browsers nearby and exchanging files with them, without the page. The server
// introduces the browsers and passes their sealed messages (`crates/server/src/nearby.rs`,
// ADR 0014); files go straight from one to the other, or behind a one-time encrypted link
// when the two cannot reach each other.
import {
  CHUNK_SIZE, chosenFile, createLink, currentDevice, findSender, revokeLink,
} from "./account.js";
import { api, getCrypto } from "./api.js";
import { contactDevices } from "./contacts.js";
import { openShare, sealShare, toHex } from "./device.js";
import { answer, call, listen, save, sendOver } from "./direct.js";
import { browserName } from "./login.js";
import { autosaves } from "./autosave.js";
import { askPerson, loadPeople } from "./people.js";
import { openReceived } from "./save.js";
import { hexToBytes, parseLink, sanitizeName } from "./sharely-link-core.js";

const OFFER_TIME = 2 * 60 * 1000;
const MOST_OFFERS = 5;
const ROOM_LETTERS = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const FIRST = ["Amber", "Blue", "Brave", "Calm", "Clever", "Coral", "Golden", "Green", "Happy", "Jolly", "Lucky", "Mellow", "Quick", "Quiet", "Silver", "Sunny"];
const SECOND = ["Badger", "Dolphin", "Falcon", "Fox", "Heron", "Koala", "Lynx", "Otter", "Owl", "Panda", "Parrot", "Penguin", "Robin", "Seal", "Tiger", "Turtle"];

const pick = (from) => from[crypto.getRandomValues(new Uint8Array(1))[0] % from.length];
const wait = (time) => new Promise((resolve) => { setTimeout(resolve, time); });
const utf8 = (text) => new TextEncoder().encode(text);

export const newRoom = () => Array.from({ length: 6 }, () => pick(ROOM_LETTERS)).join("");

/// A typed or scanned room code, or null.
export function readRoom(typed) {
  const code = typed.toUpperCase().replace(/[\s-]/g, "");
  return code.length === 6 && [...code].every((letter) => ROOM_LETTERS.includes(letter)) ? code : null;
}

// --- Sealed messages ----------------------------------------------------------------

/// This page's key pair for messages, new each time the page opens.
export async function newPair() {
  const { publicKey, privateKey } = await crypto.subtle.generateKey({ name: "ECDH", namedCurve: "P-256" }, false, ["deriveBits"]);
  return { secret: privateKey, open: toHex(new Uint8Array(await crypto.subtle.exportKey("raw", publicKey))) };
}

/// The key two browsers share for their messages.
export async function sharedKey(pair, theirs) {
  const other = await crypto.subtle.importKey("raw", hexToBytes(theirs), { name: "ECDH", namedCurve: "P-256" }, false, []);
  const bits = await crypto.subtle.deriveBits({ name: "ECDH", public: other }, pair.secret, 256);
  const base = await crypto.subtle.importKey("raw", bits, "HKDF", false, ["deriveKey"]);
  const info = utf8(`sharely nearby 1 ${[pair.open, theirs].sort().join(" ")}`);
  return crypto.subtle.deriveKey({ name: "HKDF", hash: "SHA-256", salt: new Uint8Array(32), info },
    base, { name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
}

/// Bound to who sends it to whom, so it cannot be turned around.
const direction = (from, to) => utf8(`${from}>${to}`);

export async function seal(key, from, to, message) {
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const sealed = await crypto.subtle.encrypt({ name: "AES-GCM", iv, additionalData: direction(from, to) }, key, utf8(JSON.stringify(message)));
  return toHex(iv) + toHex(new Uint8Array(sealed));
}

export async function unseal(key, from, to, body) {
  const bytes = hexToBytes(body);
  const plain = await crypto.subtle.decrypt(
    { name: "AES-GCM", iv: bytes.subarray(0, 12), additionalData: direction(from, to) }, key, bytes.subarray(12));
  return JSON.parse(new TextDecoder().decode(plain));
}

// --- Offers -------------------------------------------------------------------------

/// What tells the other side about a file. For a verified device the name and key are in
/// a header only it can open, signed by this one; otherwise in the sealed message itself.
async function describeFile({ session, device }, { id, key, name, count }) {
  if (!device) return { key: toHex(key), name };
  const { w: wasm } = await getCrypto();
  const header = sealShare(wasm, { seed: session.seed, id, key, recipients: [device], name, chunkSize: CHUNK_SIZE, count });
  if (!header) throw new Error("The file could not be encrypted.");
  return { header: toHex(header) };
}

/// Read what `describeFile` made: `{ id, key, name, size, count }`, or null if it is not
/// genuine. `sender` is the verified device that must have signed it, if there is one.
export async function readFile({ session, sender }, { id: hex, size, key, name, header }) {
  if (!/^[0-9a-f]{32}$/.test(hex) || !Number.isSafeInteger(size) || size <= 0) return null;
  const id = hexToBytes(hex);
  const count = Math.ceil(size / CHUNK_SIZE);
  if (header) {
    if (!sender) return null;
    const { w: wasm } = await getCrypto();
    const opened = openShare(wasm, hexToBytes(header), id, session.seed, sender.device);
    if (!opened || opened.chunkSize !== CHUNK_SIZE || opened.count !== count) return null;
    return { id, key: opened.key, name: sanitizeName(opened.name), size, count };
  }
  const plain = hexToBytes(key);
  if (plain.length !== 32) return null;
  return { id, key: plain, name: sanitizeName(String(name)), size, count };
}

// --- The page's state ---------------------------------------------------------------

/// `getSession()` resolves to the signed-in session with a fresh token, or null.
export function createNearby({ say, transfers, getSession, open = openReceived }) {
  const label = `${pick(FIRST)} ${pick(SECOND)}`;
  const start = { status: "off", me: null, network: true, room: null, peers: [], offers: [], met: [] };
  let state = start;
  const listeners = new Set();
  const set = (change) => {
    state = { ...state, ...change };
    for (const listener of listeners) listener();
  };

  /// Set while only what is under way keeps this page here.
  let leaving = false;
  // This page's place on the server; replaced each time it arrives.
  let place = null;
  let keys = new Map();
  /// What waits for messages about a transfer, by its id.
  const jobs = new Map();

  const keyFor = (peer) => {
    if (!keys.has(peer.id)) keys.set(peer.id, sharedKey(place.pair, peer.key));
    return keys.get(peer.id);
  };
  const post = async (peer, message) => {
    const here = place;
    if (!here) throw new Error("You are no longer connected.");
    const body = await seal(await keyFor(peer), here.id, peer.id, message);
    await api("/v1/nearby/messages", { method: "POST", token: here.token, json: { to: peer.id, body } });
  };

  /// Follow a transfer's messages: `next(type)` resolves to the next of a type, and
  /// `stopped` rejects when the other side gives up.
  function follow(peer, id) {
    const box = [];
    let wake = () => {};
    let stop;
    const stopped = new Promise((_, reject) => { stop = reject; });
    stopped.catch(() => {});
    const job = {
      peer,
      stopped,
      stop,
      hear(message) {
        if (message.t === "stop") {
          stop(new Error(message.why === "cancelled" ? `${peer.name} cancelled the transfer.` : `The transfer failed on ${peer.name}.`));
          return;
        }
        box.push(message);
        wake();
      },
      async next(...types) {
        for (;;) {
          const at = box.findIndex(({ t }) => types.includes(t));
          if (at >= 0) return box.splice(at, 1)[0];
          await Promise.race([new Promise((resolve) => { const last = wake; wake = () => { last(); resolve(); }; }), stopped]);
        }
      },
      tell: (message) => post(peer, { ...message, id }),
      end() {
        jobs.delete(id);
        settle();
      },
    };
    jobs.set(id, job);
    return job;
  }
  const giveUp = (job, error) => job.tell({ t: "stop", why: error?.name === "AbortError" ? "cancelled" : "failed" }).catch(() => {});
  const cancelled = () => new DOMException("The transfer was cancelled.", "AbortError");
  const drop = (id) => set({ offers: state.offers.filter((offer) => offer.id !== id) });

  async function hear({ from, body }) {
    const peer = state.peers.find(({ id }) => id === from);
    if (!peer) return;
    const message = await unseal(await keyFor(peer), from, place.id, body);
    if (message.t !== "offer") {
      const job = jobs.get(message.id);
      if (job?.peer.id === from) job.hear(message);
      return;
    }
    if (jobs.has(message.id) || state.offers.filter((offer) => offer.peer.id === from).length >= MOST_OFFERS) return;
    // Only a header proves who sent it; without one it comes from someone unverified.
    const file = await readFile({ session: place.session, sender: peer.sender }, message);
    if (!file) return;
    const name = message.header ? peer.name : peer.username ?? peer.label;
    const job = follow({ ...peer, name }, message.id);
    job.stopped.catch(() => {
      if (!state.offers.some(({ id }) => id === message.id)) return;
      drop(message.id);
      job.end();
    });
    const offer = { id: message.id, peer, name, verified: Boolean(message.header), file, job };
    set({ offers: [...state.offers, offer] });
    // Not awaited: other messages arrive meanwhile. A large file needs a click for its dialog.
    if (offer.verified && autosaves()) accept(offer).catch((error) => say(error.message, true));
  }

  async function show(listed) {
    const { w: wasm } = await getCrypto();
    const { session } = place;
    const find = (device) => (device && session ? findSender(wasm, session, device) : null);
    // Someone who became a friend meanwhile is not among this browser's contacts yet.
    if (session && listed.some(({ device_id: device }) => device && !find(device))) {
      await getSession().then(loadPeople).catch(() => {});
    }
    const peers = listed.map(({ peer_id: id, name, public_key: key, device_id: device, username, avatar, friend }) => {
      const before = state.peers.find((peer) => peer.id === id);
      const sender = find(device);
      const label = [...name].slice(0, 60).join("");
      const own = sender ? !sender.contact : Boolean(username) && username === session?.username;
      return {
        id, key: before?.key ?? key, label, username, avatar, friend, sender, sending: before?.sending ?? null,
        name: own ? (username ? `${username} (you)` : sender.name) : sender?.name ?? username ?? label,
        // What it runs on, where the name does not say so.
        device: username || (sender && !own) ? sender?.device.name ?? label : null,
        kind: own ? "own" : sender ? "contact" : "stranger",
      };
    });
    // Who became a friend needs no asking any more.
    const relation = (one) => peers.find(({ username }) => username === one.username)?.friend ?? one.friend;
    const met = state.met.map((one) => ({ ...one, friend: relation(one) })).filter(({ friend }) => friend !== "friend");
    // Whoever left before a transfer began will not answer any more.
    for (const { id } of state.offers.filter(({ peer }) => !peers.some((one) => one.id === peer.id))) jobs.get(id)?.stop(new Error("gone"));
    for (const job of jobs.values()) {
      if (job.asking && !peers.some((one) => one.id === job.peer.id)) job.stop(new Error(`${job.peer.name} left.`));
    }
    set({ peers, met });
  }

  /// After a file went between them, suggest adding someone who is no friend yet.
  function meet({ username }) {
    const peer = state.peers.find((one) => one.username === username);
    if (!username || !place?.session?.username || !peer || peer.kind !== "stranger" || peer.friend === "friend") return;
    set({ met: [...state.met.filter((one) => one.username !== username), { username, avatar: peer.avatar, friend: peer.friend }] });
  }

  /// Ask someone to be a friend, or accept if they asked first.
  async function befriend(username) {
    const { state: friend } = await askPerson(await getSession(), username);
    const same = (one) => (one.username === username ? { ...one, friend } : one);
    set({ peers: state.peers.map(same), met: state.met.map(same).filter((one) => one.friend !== "friend") });
    say(friend === "friend" ? `You and ${username} are friends now.` : `Friend request sent to ${username}.`, false, undefined,
      { kind: "friend", title: username, label: friend === "friend" ? "you are friends now" : "friend request sent", to: "people" });
  }

  async function arrive({ mode, room }) {
    const session = await getSession();
    const { w: wasm } = await getCrypto();
    const pair = await newPair();
    const { peer_id: id, token, network, stun_urls: stun } = await api("/v1/nearby", {
      method: "POST",
      token: session?.token,
      json: {
        // The server adds the username of whoever is signed in.
        name: `${session?.username ? "" : `${label} · `}${browserName(navigator.userAgent)}`,
        public_key: pair.open,
        network: mode === "anyone",
        ...(room && { room }),
        known: session ? session.contacts.flatMap((contact) => contactDevices(wasm, contact)).map((one) => one.id) : [],
      },
    });
    return { id, token, pair, session, network, ice: stun.length > 0 ? [{ urls: stun }] : [] };
  }

  const gone = ({ token }) => api("/v1/nearby", { method: "DELETE", token, keepalive: true }).catch(() => {});

  /// The search under way. A newer one, or leaving, ends it.
  let search = null;
  async function run(mine, options) {
    let version = "";
    let got = [];
    let failures = 0;
    while (search === mine) {
      try {
        if (!place) {
          const arrived = await arrive(options);
          if (search !== mine) {
            gone(arrived);
            return;
          }
          place = arrived;
          keys = new Map();
          version = "";
          got = [];
          set({ status: "on", me: arrived.session?.username ?? label, network: arrived.network });
        }
        const news = await api("/v1/nearby/news", { method: "POST", token: place.token, json: { version, got } });
        if (search !== mine) return;
        if (failures > 0) set({ status: "on" });
        failures = 0;
        // A message whose receipt was lost comes again.
        const fresh = news.messages.filter(({ id }) => !got.includes(id));
        if (news.version !== version) await show(news.peers);
        version = news.version;
        got = news.messages.map(({ id }) => id);
        for (const message of fresh) await hear(message).catch(() => {});
      } catch (error) {
        if (search !== mine) return;
        if (error.status === 401) {
          // The server forgot this page, as when the computer slept: arrive again.
          place = null;
          set({ peers: [] });
          failures += 1;
          if (failures < 2) continue;
        } else {
          failures += 1;
        }
        if (error.status === 403 || error.status === 400) {
          search = null;
          set({ status: "off" });
          say(error.message, true);
          return;
        }
        set({ status: "lost" });
        await wait(Math.min(3000 * failures, 15_000));
      }
    }
  }

  function leave() {
    leaving = false;
    search = null;
    if (place) gone(place);
    place = null;
    for (const { stop } of jobs.values()) stop(new Error("You left Nearby."));
    // Whom to add as a friend can still be answered.
    set({ ...start, met: state.met });
  }
  function settle() {
    if (leaving && jobs.size === 0) leave();
  }

  const mark = (id, sending) => set({ peers: state.peers.map((peer) => (peer.id === id ? { ...peer, sending } : peer)) });

  /// Offer a file, and send it once it is accepted.
  async function send(peer, picked) {
    const chosen = chosenFile(picked);
    const { file, count } = chosen;
    const { session, ice } = place;
    const known = peer.sender ? await currentDevice(session, peer.sender.device.id) : null;
    if (peer.sender && !known) throw new Error("That device is no longer one of your devices or contacts.");
    const to = { session, device: known?.device };
    const id = crypto.getRandomValues(new Uint8Array(16));
    const key = crypto.getRandomValues(new Uint8Array(32));
    const job = follow(peer, toHex(id));
    job.asking = true;
    let transfer = null;
    let direct = null;
    let link = null;
    try {
      await job.tell({ t: "offer", size: file.size, ...await describeFile(to, { id, key, name: file.name, count }) });
      mark(peer.id, () => job.stop(cancelled()));
      const late = setTimeout(() => job.stop(new Error(`${peer.name} did not answer.`)), OFFER_TIME);
      const reply = await job.next("yes", "no").finally(() => clearTimeout(late));
      job.asking = false;
      if (reply.t === "no") throw new Error(`${peer.name} did not accept the file.`);
      say(`Connecting to ${peer.name}…`);
      direct = await Promise.race([
        call(ice, async (sdp) => {
          await job.tell({ t: "rtc", sdp });
          return (await job.next("rtc")).sdp;
        }).catch(() => null),
        job.stopped,
      ]);
      if (direct) {
        transfer = transfers.start({ name: file.name, size: file.size, count, direction: "sent" });
        await sendOver(direct, { file, count, id, key }, transfer, job.stopped);
        transfer.end();
        transfer = null;
      } else {
        say("These two browsers cannot reach each other, so the file goes through Sharely, encrypted.");
        const fresh = session && await getSession();
        link = await createLink(fresh, file, { days: 1, once: true }, { say, transfers });
        const { linkId, key: linkKey } = parseLink(new URL(link.url).pathname, new URL(link.url).hash);
        const about = await describeFile(to, { id: hexToBytes(linkId), key: linkKey, name: file.name, count });
        await job.tell({ t: "link", link: linkId, ...about });
        say(`Waiting for ${peer.name} to download the file…`);
        await job.next("saved");
      }
      say(`Sent ${file.name} to ${peer.name}.`, false, undefined, { kind: "sent", title: file.name, label: `sent to ${peer.name}`, figure: "100%", to: "home" });
      meet(peer);
    } catch (error) {
      transfer?.end(error);
      await giveUp(job, error);
      throw error;
    } finally {
      direct?.close();
      job.end();
      mark(peer.id, null);
      if (link) revokeLink(link.token ?? (await getSession())?.token, link.id).catch(() => {});
    }
  }

  /// Take a file. A place for a large one is asked for first, while the click still counts.
  async function accept({ id, name: from, file, job, peer }) {
    drop(id);
    const { ice, session } = place;
    let sink = null;
    let transfer = null;
    let connection = null;
    try {
      sink = await open(file.name, file.size);
      await Promise.race([job.tell({ t: "yes" }), job.stopped]);
      say(`Connecting to ${from}…`);
      // The sender decides: data over the direct connection, or else a link.
      const directly = job.next("rtc").then(async ({ sdp }) => {
        connection = await answer(ice, sdp);
        await job.tell({ t: "rtc", sdp: connection.sdp });
        const opened = await connection.opened;
        const chunks = listen(opened, file);
        await chunks.first;
        return { opened, chunks };
      });
      // Without WebRTC here the sender hears nothing and finds the other way.
      const failed = directly.catch(() => job.tell({ t: "rtc", sdp: "" }).catch(() => {}).then(() => new Promise(() => {})));
      const way = await Promise.race([failed, job.next("link"), job.stopped]);
      const begin = () => transfers.start({ name: file.name, size: file.size, count: file.count, direction: "received" });
      let onDisk;
      if (way.opened) {
        const { opened, chunks } = way;
        transfer = begin();
        const stopped = Promise.race([job.stopped, opened.lost]);
        stopped.catch(() => {});
        onDisk = await save(file, sink, chunks.chunk, { transfer, stopped, saved: (done) => opened.channel.send(String(done)) });
        opened.channel.send("finished");
      } else {
        const sent = await readFile({ session, sender: way.header ? peer.sender : null }, { ...way, id: way.link, size: file.size });
        if (!sent) throw new Error("This file could not be verified, so it was not opened.");
        transfer = begin();
        const path = `/v1/public/links/${way.link}/chunks`;
        onDisk = await save(sent, sink, (index) => api(`${path}/${index}`), { transfer, stopped: job.stopped });
        await job.tell({ t: "saved" }).catch(() => {});
      }
      sink = null;
      transfer.end();
      transfer = null;
      say(onDisk ? `Saved ${file.name}.` : `${file.name} is in your downloads.`, false, undefined,
        { kind: "received", title: file.name, label: onDisk ? "saved" : "in your downloads", figure: "100%", to: "home" });
      meet(peer);
    } catch (error) {
      transfer?.end(error);
      await giveUp(job, error);
      await sink?.abort?.();
      throw error;
    } finally {
      job.end();
      const ending = connection;
      setTimeout(() => ending?.close(), 3000);
    }
  }

  return {
    getState: () => state,
    subscribe: (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    /// Look for others: `mode` is "anyone", "known" or "room". With a `room`, whoever
    /// has its code finds this page too.
    join(options) {
      leave();
      const mine = {};
      search = mine;
      set({ status: "joining", room: options.room ?? null });
      return run(mine, options);
    },
    leave,
    /// Come back to where `depart` left, or arrive with these options.
    visit(options) {
      if (!leaving) return this.join(options);
      leaving = false;
      return undefined;
    },
    /// Leave once nothing is offered or on its way any more.
    depart() {
      leaving = true;
      settle();
    },
    /// Leave for good, as when signing out.
    reset() {
      leave();
      set(start);
    },
    send,
    accept,
    befriend,
    /// Stop suggesting someone as a friend.
    forget: ({ username }) => set({ met: state.met.filter((one) => one.username !== username) }),
    async decline({ id, job }) {
      drop(id);
      job.end();
      await job.tell({ t: "no" }).catch(() => {});
    },
  };
}
