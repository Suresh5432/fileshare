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
import { AES, CHACHA } from "./chunks.js";
import { answer, call, listen, save, sendOver } from "./direct.js";
import { browserName } from "./login.js";
import { autosaves } from "./autosave.js";
import { isTrusted } from "./people.js";
import { askPerson, loadPeople } from "./people.js";
import { openReceived } from "./save.js";
import { hexToBytes, parseLink, sanitizeName } from "./sharely-link-core.js";

/// Who can find this browser on Send and Receive: anyone near, or only people it knows.
export const VISIBLE = { anyone: "Everyone", contacts: "Contacts only", friends: "Friends" };
const PLACE = "sharely-visible";
export function visibility() {
  try {
    const stored = localStorage.getItem(PLACE);
    return Object.hasOwn(VISIBLE, stored ?? "") ? stored : "anyone";
  } catch {
    return "anyone";
  }
}
export function keepVisibility(mode) {
  try {
    localStorage.setItem(PLACE, mode);
  } catch { /* Until the page is closed. */ }
}

/// Whose devices are told to the server, to be shown to each other. It knows the friends
/// itself. Members of a group are contacts too, but nobody chose them.
export const toldOf = (contacts, mode) => contacts.filter(({ from }) =>
  mode !== "friends" && (mode !== "contacts" || !from || from === "friend"));

const OFFER_TIME = 2 * 60 * 1000;
const MOST_OFFERS = 5;
/// So many can be brought into a connection by one message.
const MOST_LINKED = 50;
/// Someone connected who is out of sight this long has left. Changing rooms or reloading
/// the page takes less.
const GRACE = 20_000;
/// How long to look for a connection by its ID.
const JOIN_TIME = 15_000;
const TRIES = 3;
const REUNION = 5000;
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

/// A connection's ID: the room its people meet in, then a part the server never hears,
/// which shows that whoever has it got it from one of them.
const newConnection = () => newRoom() + newRoom().slice(0, 4);
const roomOf = (id) => id.slice(0, 6);
/// A typed or scanned connection ID, or null.
export function readConnection(typed) {
  const id = typed.toUpperCase().replace(/[\s-]/g, "");
  return id.length === 10 && [...id].every((letter) => ROOM_LETTERS.includes(letter)) ? id : null;
}
/// The connection ID in what a scanned QR code says, or null.
export const connectionIn = (text) => readConnection(/#([^#]*)$/.exec(text)?.[1] ?? "");

/// A code as it is shown, easier to read out.
export const spaced = (code) => [code.slice(0, 3), code.slice(3, 6), code.slice(6)].join(" ").trim();
/// The code in what a scanned QR code says, or null.
export const codeIn = (text) => readRoom(/#([^#]*)$/.exec(text)?.[1] ?? "");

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

/// What this tab needs to come back to its connection after a reload: the connection's ID,
/// who this page was in it, who else is, and the files that went between them. With it the
/// page also draws the connection again before it is back. Gone with the tab.
const MEMORY = "sharely-connection";
function recall() {
  try {
    const { id, was, label, me, avatar, people, shared } = JSON.parse(sessionStorage.getItem(MEMORY));
    if (!readConnection(id)) return null;
    // What was on its way when the page went did not arrive.
    const ended = ({ status }) => (status === "waiting" || status === "moving" ? "failed" : status);
    return { id, was, label, me, avatar, people: people ?? [], shared: shared.map((one) => ({ ...one, at: new Date(one.at), status: ended(one) })) };
  } catch {
    return null;
  }
}
function memorize(what) {
  try {
    if (what) sessionStorage.setItem(MEMORY, JSON.stringify(what));
    else sessionStorage.removeItem(MEMORY);
  } catch { /* A reload then ends the connection. */ }
}

/// The connection as it is shown. While the page comes back to it after a reload, those it
/// has not met again yet are `away`.
export function connectionOf({ me, peers, shared, connection, away }) {
  const here = peers.filter(({ link }) => link === "connected");
  if (!away) return { me, here, people: here, shared, connection };
  const left = [...here];
  const people = away.people.map((one) => {
    // The page of someone who reloaded too has another id by now.
    const index = left.findIndex(({ name }) => name === one.name);
    return index < 0 ? { ...one, away: true } : left.splice(index, 1)[0];
  });
  return {
    me: me ?? away.me, avatar: away.avatar, here, people: [...people, ...left],
    shared: here.length > 0 ? shared : away.shared, connection: connection ?? away.id,
  };
}

/// `getSession()` resolves to the signed-in session with a fresh token, or null.
export function createNearby({ say, transfers, getSession, open = openReceived, onMoved }) {
  /// The connection to come back to, until that worked or failed.
  let back = recall();
  const label = back?.label ?? `${pick(FIRST)} ${pick(SECOND)}`;
  const start = { status: "off", mode: null, me: null, network: true, room: null, peers: [], offers: [], met: [], shared: [], connection: null };
  let state = { ...start, returning: Boolean(back), away: back };
  /// The number of this person's own picture.
  let face = back?.avatar ?? null;
  const snapshot = () => {
    const { me, people, shared, connection } = connectionOf(state);
    return {
      id: connection, was: place?.id, label, me, avatar: face, shared,
      people: people.map(({ id, name, label: called, username, avatar }) => ({ id, name, label: called, username, avatar })),
    };
  };
  const listeners = new Set();
  const set = (change) => {
    state = { ...state, ...change };
    if (!back && ("connection" in change || "shared" in change || "peers" in change)) {
      memorize(state.connection && place && linked().length > 0 && snapshot());
    }
    for (const listener of listeners) listener();
  };

  /// Set while only what is under way keeps this page here.
  let leaving = false;
  /// Where to go once it has left: to be seen by others than before.
  let next = null;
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

  /// The same for someone who may be changing rooms just now.
  async function tell(peer, message) {
    for (let tries = 0; ; tries += 1) {
      try {
        return await post(peer, message);
      } catch (error) {
        if (error.status !== 404 || tries === 4) throw error;
        await wait(500);
      }
    }
  }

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
          const by = message.why === "cancelled";
          stop(Object.assign(new Error(by ? `${peer.name} cancelled the transfer.` : `The transfer failed on ${peer.name}.`), { cancelled: by }));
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

  const peerOf = (id) => state.peers.find((peer) => peer.id === id);
  /// How far a connection with someone is: null, "asked" by this page, "asks" from
  /// theirs, or "connected", when their files are taken without asking each time.
  const setLink = (id, link) => set({ peers: state.peers.map((peer) => (peer.id === id ? { ...peer, link } : peer)) });
  const linked = () => state.peers.filter(({ link }) => link === "connected");
  /// Who left the connection, and is not brought back by someone who has not heard yet.
  const parted = new Set();
  /// Pages that were reloaded, whose places outlive them for a moment.
  const ghosts = new Set();
  /// Who was introduced before they appeared here.
  const expected = new Set();
  function connected(peer, text) {
    // Another connection starts with an empty list of files.
    if (linked().length === 0) {
      set({ shared: back?.shared ?? [] });
      parted.clear();
    }
    parted.delete(peer.id);
    expected.delete(peer.id);
    setLink(peer.id, "connected");
    // Met again after a reload, which is no news.
    if ((back ?? state.away)?.people.some(({ name }) => name === peer.name)) return;
    say(text ?? `You and ${peer.name} are connected. You can both send files now.`, false, undefined,
      { kind: "friend", title: peer.name, label: text ? "joined the connection" : "you are connected", to: "connection" });
  }
  // --- The connection's ID. `state.connection` is the same for everyone in it.
  /// The connection being joined by its ID: `{ id, done, fail }`.
  let joining = null;
  let moving = Promise.resolve();
  /// Go where the connection meets, or back to this page's own room.
  function move() {
    const here = place;
    moving = moving.catch(() => {}).then(() => {
      if (!here || place !== here) return undefined;
      const id = joining?.id ?? state.connection;
      return api("/v1/nearby/room", { method: "POST", token: here.token, json: { room: id ? roomOf(id) : state.room } });
    });
    return moving;
  }
  /// Take an ID the others have. Of two the smaller one stays. True if it is new here.
  async function adopt(id) {
    if (!id || (state.connection && state.connection <= id)) return false;
    set({ connection: id });
    await move().catch(() => {});
    return true;
  }
  /// The last one left alone has no connection any more.
  function close() {
    if (!state.connection || linked().length > 0) return;
    set({ connection: null });
    move().catch(() => {});
  }
  /// Take no more answers from those who were asked to let this page in.
  const stopAsking = () => set({ peers: state.peers.map((peer) => (peer.link === "joins" ? { ...peer, link: null } : peer)) });
  /// Join a connection by its ID.
  async function enter(id) {
    if (linked().length > 0) throw new Error(state.connection === id ? "You are already in this connection." : "Leave the connection you are in first.");
    if (!place) throw new Error("Turn on Nearby sharing first.");
    joining?.fail(new Error("Looking for another connection instead."));
    const mine = { id };
    const found = new Promise((resolve, reject) => { Object.assign(mine, { done: resolve, fail: reject }); });
    const late = setTimeout(() => mine.fail(new Error("No connection with this ID was found. Ask them for the one they see now.")), JOIN_TIME);
    joining = mine;
    try {
      move().catch(mine.fail);
      greet();
      await found;
      // The first answer is enough to be in, but everyone else answers too.
      const here = place;
      setTimeout(() => { if (place === here && !joining) stopAsking(); }, JOIN_TIME);
    } catch (error) {
      if (joining === mine) stopAsking();
      throw error;
    } finally {
      clearTimeout(late);
      if (joining === mine) {
        joining = null;
        if (!state.connection) move().catch(() => {});
      }
    }
  }
  /// Come back to the connection this page was in, after a reload or a long sleep.
  async function comeBack() {
    ghosts.add(back.was);
    const mine = place;
    try {
      await enter(back.id);
    } catch {
      // Left before it was done: the next arrival tries again.
      if (place !== mine || !back) return;
      say("The connection ended while you were away.", false, "passing");
    }
    back = null;
    set({ returning: false, connection: state.connection, away: linked().length > 0 ? state.away : null });
    // Whoever is not here by then has left meanwhile.
    setTimeout(() => { if (!back && state.away) set({ away: null }); }, REUNION);
  }
  /// Ask whoever is in the room of the connection being joined.
  function greet() {
    if (!joining) return;
    const { id } = joining;
    for (const peer of state.peers.filter(({ byCode, link }) => byCode && link === null)) {
      setLink(peer.id, "joins");
      tell(peer, { t: "join", id, was: back?.was }).catch(() => {});
    }
  }

  /// Everyone connected with this page is connected with each other: tell them who is.
  /// `fresh` just joined, perhaps again after leaving.
  function introduce(fresh) {
    const all = linked();
    for (const peer of all) {
      tell(peer, { t: "circle", connection: state.connection, fresh, ids: all.filter(({ id }) => id !== peer.id).map(({ id }) => id) }).catch(() => {});
    }
  }
  /// Someone connected says who else is. Those are connected too, now or once they appear.
  function meetAll(ids, fresh) {
    parted.delete(fresh);
    let more = false;
    for (const id of ids.slice(0, MOST_LINKED)) {
      if (typeof id !== "string" || id === place.id || parted.has(id) || ghosts.has(id)) continue;
      const peer = peerOf(id);
      if (!peer) expected.add(id);
      else if (peer.link !== "connected") {
        connected(peer, `${peer.name} joined the connection.`);
        more = true;
      }
    }
    if (more) introduce();
  }

  // --- The files of a connection
  const change = (id, now) => {
    if (state.shared.some((one) => one.id === id)) set({ shared: state.shared.map((one) => (one.id === id ? { ...one, ...now } : one)) });
  };
  /// Put a file on the list, if it goes between people who are connected.
  const track = (id, peer, file, direction, { batch = id, again } = {}) => {
    if (peerOf(peer.id)?.link !== "connected") return;
    set({ shared: [{ id, batch, name: file.name, size: file.size, direction, who: peer.name, avatar: peer.avatar, picture: peer.username ?? peer.label, at: new Date(), status: "waiting", percent: 0 },
      // Another try takes the place of the one that failed.
      ...state.shared.filter((one) => !again || one.id !== again || one.status !== "failed")] });
  };
  const ended = (id, error) => change(id, { status: !error ? "done" : error.name === "AbortError" || error.cancelled ? "cancelled" : "failed" });
  /// The same transfer, which the list follows too.
  const followed = (id, count, transfer) => ({
    ...transfer,
    step(done) {
      change(id, { status: "moving", percent: Math.round((done / count) * 100) });
      return transfer.step(done);
    },
  });

  /// Ask someone to connect, or agree if they asked first.
  async function connect({ id }) {
    const peer = peerOf(id);
    if (!peer) throw new Error("They are no longer near you.");
    if (peer.link === "connected" || peer.link === "asked") return;
    if (peer.link === "asks") {
      // Whoever asked from a connection brings its ID.
      const id = state.connection ?? (peer.others > 0 ? null : newConnection());
      await post(peer, { t: "connected", connection: id });
      connected(peer);
      await adopt(id);
      introduce(peer.id);
      return;
    }
    const mine = place;
    setLink(id, "asked");
    try {
      await post(peer, { t: "connect", others: linked().length });
    } catch (error) {
      setLink(id, null);
      throw error;
    }
    say(`Asked ${peer.name} to connect. Waiting for them to accept.`);
    setTimeout(() => {
      if (place !== mine || peerOf(id)?.link !== "asked") return;
      disconnect(peer).catch(() => {});
      say(`${peer.name} did not answer.`, true);
    }, OFFER_TIME);
  }
  /// End a connection, decline one, or take back having asked.
  async function disconnect({ id }) {
    const peer = peerOf(id);
    if (!peer?.link) return;
    setLink(id, null);
    parted.add(id);
    try {
      await post(peer, { t: "apart" });
    } finally {
      close();
    }
  }
  /// Leave the connection with everyone.
  const part = () => {
    if (back) {
      // Before it came back.
      back = null;
      joining?.fail(new Error("You left the connection."));
      set({ returning: false, connection: null });
    }
    set({ away: null });
    stopAsking();
    return Promise.all(linked().map((peer) => disconnect(peer).catch(() => {})));
  };
  /// What the other side says about a connection.
  async function hearLink(peer, { t, ids, fresh, others, id, was, connection: theirs }) {
    const connection = typeof theirs === "string" ? readConnection(theirs) : null;
    if (t === "circle") {
      // Only whoever this page agreed to connect with can bring others.
      if (peer.link !== "connected" || !Array.isArray(ids)) return;
      meetAll(ids, fresh);
      if (await adopt(connection)) introduce();
    } else if (t === "join") {
      // Whoever has the ID was given it by someone in the connection.
      // Two that were both reloaded let each other in.
      if (typeof id === "string" && (id === state.connection || id === joining?.id)) {
        await tell(peer, { t: "connected", connection: id });
        const old = typeof was === "string" && linked().find((one) => one.id === was);
        if (old) {
          // The same person after a reload, so nobody joined or left.
          ghosts.add(was);
          setLink(peer.id, "connected");
          set({ peers: state.peers.filter((one) => one.id !== was) });
        } else if (peerOf(peer.id)?.link !== "connected") connected(peer, `${peer.name} joined the connection.`);
        await adopt(id);
        if (joining?.id === id) joining.done();
        introduce(peer.id);
      } else await tell(peer, { t: "apart" });
    } else if (t === "connect") {
      if (peer.link === "asked") {
        const mine = state.connection ?? newConnection();
        tell(peer, { t: "connected", connection: mine }).catch(() => {});
        connected(peer);
        await adopt(mine);
        introduce(peer.id);
      } else if (peer.link === null) {
        set({ peers: state.peers.map((one) => (one.id === peer.id ? { ...one, link: "asks", others: Number.isSafeInteger(others) ? others : 0 } : one)) });
        say(`${peer.name} wants to connect with you.`, false, undefined,
          { kind: "waiting", title: peer.name, label: "wants to connect · press to accept", to: "connection", peer: peer.id });
      }
    } else if (t === "connected") {
      // Only an answer to what was asked from here.
      if (peer.link !== "asked" && peer.link !== "joins") return;
      connected(peer);
      await adopt(connection ?? (state.connection ? null : newConnection()));
      joining?.done();
      introduce(peer.id);
    } else if (peer.link) {
      setLink(peer.id, null);
      if (peer.link === "connected") parted.add(peer.id);
      if (peer.link === "asked") say(`${peer.name} did not accept the connection.`, true);
      else if (peer.link === "connected") say(`${peer.name} left the connection.`);
      close();
    }
  }

  async function hear({ from, body }) {
    const peer = state.peers.find(({ id }) => id === from);
    if (!peer) return;
    const message = await unseal(await keyFor(peer), from, place.id, body);
    if (["connect", "connected", "circle", "join", "apart"].includes(message.t)) {
      await hearLink(peer, message);
      return;
    }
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
    const offer = { id: message.id, again: message.again, peer, name, verified: Boolean(message.header), file, job };
    set({ offers: [...state.offers, offer] });
    // Not awaited: other messages arrive meanwhile. A large file needs a click for its dialog.
    const trusted = offer.verified && autosaves() && isTrusted(peer.sender);
    const inside = peerOf(from)?.link === "connected";
    // In a connection the list shows what failed, and the sender tries again.
    if (trusted || inside) accept(offer).catch((error) => { if (!inside) say(error.message, true); });
  }

  // The last list the server sent, and since when someone connected is missing from it.
  let latest = [];
  const missing = new Map();
  async function show(now) {
    latest = now;
    const { w: wasm } = await getCrypto();
    const { session } = place;
    const find = (device) => (device && session ? findSender(wasm, session, device) : null);
    // Someone who became a friend meanwhile is not among this browser's contacts yet.
    if (session && latest.some(({ device_id: device }) => device && !find(device))) {
      await getSession().then(loadPeople).catch(() => {});
    }
    const listed = latest.filter(({ peer_id: id }) => !ghosts.has(id)).map(({ peer_id: id, name, public_key: key, device_id: device, username, avatar, friend, by_code: byCode }) => {
      const before = state.peers.find((peer) => peer.id === id);
      const sender = find(device);
      const label = [...name].slice(0, 60).join("");
      const own = sender ? !sender.contact : Boolean(username) && username === session?.username;
      return {
        id, key: before?.key ?? key, label, username, avatar, friend, byCode, sender, sending: before?.sending ?? null, link: before?.link ?? null, others: before?.others ?? 0,
        name: own ? (username ? `${username} (you)` : sender.name) : sender?.name ?? username ?? label,
        // What it runs on, where the name does not say so.
        device: username || (sender && !own) ? sender?.device.name ?? label : null,
        kind: own ? "own" : sender ? "contact" : "stranger",
      };
    });
    for (const { id } of listed) missing.delete(id);
    const away = state.peers.filter(({ id, link }) => link && !listed.some((one) => one.id === id)).filter(({ id }) => {
      if (!missing.has(id)) {
        missing.set(id, Date.now());
        const here = place;
        setTimeout(() => { if (place === here) show(latest).catch(() => {}); }, GRACE + 50);
      }
      return Date.now() - missing.get(id) < GRACE;
    });
    const peers = [...listed, ...away];
    // Who became a friend needs no asking any more.
    const relation = (one) => peers.find(({ username }) => username === one.username)?.friend ?? one.friend;
    const met = state.met.map((one) => ({ ...one, friend: relation(one) })).filter(({ friend }) => friend !== "friend");
    // Whoever left before a transfer began will not answer any more.
    for (const { id } of state.offers.filter(({ peer }) => !peers.some((one) => one.id === peer.id))) jobs.get(id)?.stop(new Error("gone"));
    for (const job of jobs.values()) {
      if (job.asking && !peers.some((one) => one.id === job.peer.id)) job.stop(new Error(`${job.peer.name} left.`));
    }
    const left = state.peers.filter((peer) => peer.link === "connected" && !peers.some(({ id }) => id === peer.id));
    set({ peers, met });
    for (const { name } of left) say(`${name} left the connection.`);
    for (const peer of peers.filter(({ id }) => expected.has(id))) connected(peer, `${peer.name} joined the connection.`);
    close();
    greet();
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
        known: session ? toldOf(session.contacts, mode).flatMap((contact) => contactDevices(wasm, contact)).map((one) => one.id) : [],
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
          if (back) comeBack();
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
          const was = place;
          place = null;
          joining?.fail(new Error("The connection was lost. Try again."));
          if (state.connection) back = { ...snapshot(), was: was.id };
          set({ peers: [], connection: null, returning: Boolean(back), away: back });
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

  /// The page goes away. If that is a reload, it comes back to its connection.
  function unload() {
    const what = back ?? (state.connection && place ? snapshot() : null);
    leave();
    if (what) memorize(what);
  }
  function leave() {
    leaving = false;
    next = null;
    search = null;
    if (place) gone(place);
    place = null;
    parted.clear();
    expected.clear();
    missing.clear();
    joining?.fail(new Error("You left Nearby."));
    for (const { stop } of jobs.values()) stop(new Error("You left Nearby."));
    // Whom to add as a friend can still be answered.
    set({ ...start, met: state.met, returning: Boolean(back) });
  }
  function settle() {
    if (!leaving || jobs.size > 0) return;
    const then = next;
    leave();
    if (then) join(then);
  }
  function join(options) {
    leave();
    const mine = {};
    search = mine;
    set({ status: "joining", mode: options.mode, room: options.room ?? null });
    return run(mine, options);
  }

  const mark = (id, sending) => set({ peers: state.peers.map((peer) => (peer.id === id ? { ...peer, sending } : peer)) });

  /// Offer a file, and send it once it is accepted.
  async function send(peer, picked, options) {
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
    track(toHex(id), peer, file, "sent", options);
    let failure = null;
    let transfer = null;
    let direct = null;
    let fast = false;
    let link = null;
    try {
      await job.tell({ t: "offer", size: file.size, again: options?.again, ...await describeFile(to, { id, key, name: file.name, count }) });
      mark(peer.id, () => job.stop(cancelled()));
      const late = setTimeout(() => job.stop(Object.assign(new Error(`${peer.name} did not answer.`), { final: true })), OFFER_TIME);
      const reply = await job.next("yes", "no").finally(() => clearTimeout(late));
      job.asking = false;
      if (reply.t === "no") throw new Error(`${peer.name} did not accept the file.`);
      say(`Connecting to ${peer.name}…`);
      direct = await Promise.race([
        call(ice, async (sdp) => {
          // Older pages know nothing of `fast` and do not say it back.
          await job.tell({ t: "rtc", sdp, fast: true });
          const theirs = await job.next("rtc");
          fast = theirs.fast === true;
          return theirs.sdp;
        }).catch(() => null),
        job.stopped,
      ]);
      if (direct) {
        transfer = followed(toHex(id), count, transfers.start({ name: file.name, size: file.size, count, direction: "sent" }));
        await sendOver(direct, { file, count, id, key, fast }, transfer, job.stopped);
        transfer.end();
        transfer = null;
      } else {
        say("These two browsers cannot reach each other, so the file goes through Sharely, encrypted.");
        const fresh = session && await getSession();
        link = await createLink(fresh, file, { days: 1, once: true, cipher: fast ? AES : CHACHA }, { say, transfers });
        const { linkId, key: linkKey } = parseLink(new URL(link.url).pathname, new URL(link.url).hash);
        const about = await describeFile(to, { id: hexToBytes(linkId), key: linkKey, name: file.name, count });
        await job.tell({ t: "link", link: linkId, cipher: link.cipher, ...about });
        say(`Waiting for ${peer.name} to download the file…`);
        await job.next("saved");
      }
      say(`Sent ${file.name} to ${peer.name}.`, false, undefined, { kind: "sent", title: file.name, label: `sent to ${peer.name}`, figure: "100%", to: "send-view" });
      onMoved?.({ direction: "sent", name: file.name, size: file.size, who: peer.name });
      meet(peer);
    } catch (error) {
      failure = Object.assign(error, { id: toHex(id) });
      transfer?.end(error);
      await giveUp(job, error);
      throw error;
    } finally {
      ended(toHex(id), failure);
      direct?.close();
      job.end();
      mark(peer.id, null);
      if (link) revokeLink(link.token ?? (await getSession())?.token, link.id).catch(() => {});
    }
  }

  /// Take a file. A place for a large one is asked for first, while the click still counts.
  async function accept({ id, again, name: from, file, job, peer }) {
    drop(id);
    const { ice, session } = place;
    track(id, peer, file, "received", { again });
    let failure = null;
    let sink = null;
    let transfer = null;
    let connection = null;
    try {
      sink = await open(file.name, file.size);
      await Promise.race([job.tell({ t: "yes" }), job.stopped]);
      say(`Connecting to ${from}…`);
      // The sender decides: data over the direct connection, or else a link.
      const directly = job.next("rtc").then(async ({ sdp, fast }) => {
        connection = await answer(ice, sdp);
        await job.tell({ t: "rtc", sdp: connection.sdp, fast: fast === true });
        const opened = await connection.opened;
        const chunks = listen(opened, { ...file, fast: fast === true });
        await chunks.first;
        return { opened, chunks, cipher: fast === true ? AES : CHACHA };
      });
      // Without WebRTC here the sender hears nothing and finds the other way.
      const failed = directly.catch(() => job.tell({ t: "rtc", sdp: "", fast: true }).catch(() => {}).then(() => new Promise(() => {})));
      const way = await Promise.race([failed, job.next("link"), job.stopped]);
      const begin = () => followed(id, file.count, transfers.start({ name: file.name, size: file.size, count: file.count, direction: "received" }));
      let onDisk;
      if (way.opened) {
        const { opened, chunks, cipher } = way;
        transfer = begin();
        const stopped = Promise.race([job.stopped, opened.lost]);
        stopped.catch(() => {});
        onDisk = await save({ ...file, cipher }, sink, chunks.chunk, { transfer, stopped, saved: (done) => opened.say(String(done)) });
        opened.say("finished");
      } else {
        const sent = await readFile({ session, sender: way.header ? peer.sender : null }, { ...way, id: way.link, size: file.size });
        if (!sent) throw new Error("This file could not be verified, so it was not opened.");
        transfer = begin();
        const path = `/v1/public/links/${way.link}/chunks`;
        onDisk = await save({ ...sent, cipher: way.cipher === AES ? AES : CHACHA }, sink, (index) => api(`${path}/${index}`), { transfer, stopped: job.stopped, first: true });
        await job.tell({ t: "saved" }).catch(() => {});
      }
      sink = null;
      transfer.end();
      transfer = null;
      say(onDisk ? `Saved ${file.name}.` : `${file.name} is in your downloads.`, false, undefined,
        { kind: "received", title: file.name, label: onDisk ? "saved" : "in your downloads", figure: "100%", to: "receive" });
      onMoved?.({ direction: "received", name: file.name, size: file.size, who: from });
      meet(peer);
    } catch (error) {
      failure = error;
      transfer?.end(error);
      await giveUp(job, error);
      await sink?.abort?.();
      throw error;
    } finally {
      ended(id, failure);
      job.end();
      const ending = connection;
      setTimeout(() => ending?.close(), 3000);
    }
  }

  /// Send a file, and again if the connection between the two broke on the way.
  async function deliver(peer, file, batch) {
    let again;
    for (let tries = 1; ; tries += 1) {
      try {
        return await send(peer, file, { batch, again });
      } catch (error) {
        if (error?.name === "AbortError") return say("Cancelled.");
        const over = error.cancelled || error.final || tries === TRIES || peerOf(peer.id)?.link !== "connected";
        if (over) return say(error.message, true);
        again = error.id;
        await wait(1000);
      }
    }
  }
  /// Send files to everyone connected, or to those with these ids.
  function share(files, ids) {
    files.forEach(chosenFile);
    const to = linked().filter(({ id }) => !ids || ids.includes(id));
    if (to.length === 0) throw new Error("Nobody is connected any more.");
    for (const file of files) {
      const batch = crypto.randomUUID();
      for (const peer of to) deliver(peer, file, batch);
    }
  }

  return {
    getState: () => state,
    subscribe: (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    /// The state before anything is known, which the built HTML shows.
    getFirst: () => start,
    /// This person's own picture, for after a reload.
    wear: (avatar) => { face = avatar; },
    /// Look for others: `mode` is one of `VISIBLE`, "known" or "room". With a `room`,
    /// whoever has its code finds this page too.
    join,
    leave,
    unload,
    /// Come back to where `depart` left, or arrive with these options. Being seen by
    /// others than before waits until nothing is on its way.
    visit(options) {
      if (!leaving) return join(options);
      if (options.mode === state.mode && options.room === state.room) leaving = false;
      else next = options;
      return undefined;
    },
    /// Leave once nothing is offered or on its way any more.
    depart() {
      leaving = true;
      next = null;
      settle();
    },
    /// Leave for good, as when signing out.
    reset() {
      back = null;
      face = null;
      leave();
      set({ ...start, away: null });
    },
    send,
    accept,
    connect,
    disconnect,
    part,
    share,
    enter,
    /// Stop files on their way, by their ids on the list.
    cancel: (ids) => ids.forEach((id) => jobs.get(id)?.stop(cancelled())),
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
