// Two friends who both have their chat open are connected directly, over WebRTC, so their
// messages arrive at once and also while neither can reach the server (ADR 0017). The
// server only passes the sealed signals that set the connection up. No DOM here.
import { api } from "./api.js";
import { openSealed, sealFor, SIGNAL } from "./chat.js";
import { answer, call } from "./direct.js";

const PING = 4000;
const GONE = 12_000;
const ACK = 3000;
const AGAIN = 30_000;
/// The most a channel message may hold in every browser.
const MOST = 64 * 1024;
/// Signals older than this, in seconds, are not answered, whoever hands them over.
const FRESH = 120;

const now = () => Math.floor(Date.now() / 1000);

/// `devicesOf(key)` lists a friend's devices, `hear(key, envelope, device)` takes a message
/// and resolves to whether it was genuine, `onChange()` hears of connections.
export function createDirect({ getSession, devicesOf, hear, onChange }) {
  /// The friend whose chat is open. Nobody else can connect.
  let watched = null;
  let link = null;
  let timer = null;
  let dialling = false;
  const answers = new Map();
  const acks = new Map();

  async function signal(key, device, content) {
    const session = getSession();
    if (!session) return;
    const { message_id: id, header, body } = await sealFor(session, [device], SIGNAL, { to: key, at: now(), ...content });
    await api("/v1/chat/signals", { method: "POST", token: session.token, json: { friend: key, device: device.id, message_id: id, header, body } });
  }
  const seek = async () => {
    const key = watched;
    if (!key || link) return;
    for (const device of await devicesOf(key)) await signal(key, device, { t: "here" });
  };

  function drop(mine = link) {
    if (!mine) return;
    clearInterval(mine.pings);
    mine.close();
    if (link !== mine) return;
    link = null;
    onChange();
  }

  function attach(key, device, opened) {
    if (watched !== key) {
      opened.close();
      return;
    }
    drop();
    const mine = { ...opened, key, device, heard: Date.now() };
    link = mine;
    opened.lost.catch(() => drop(mine));
    opened.channel.addEventListener("message", ({ data }) => {
      mine.heard = Date.now();
      take(mine, data).catch(() => {});
    });
    mine.pings = setInterval(() => {
      if (Date.now() - mine.heard > GONE || opened.channel.readyState !== "open") drop(mine);
      else opened.channel.send(JSON.stringify({ t: "ping" }));
    }, PING);
    onChange();
  }

  async function take(mine, data) {
    if (typeof data !== "string" || data.length > MOST) return;
    const message = JSON.parse(data);
    if (message.t === "ping") mine.channel.send(JSON.stringify({ t: "pong" }));
    else if (message.t === "got") acks.get(message.id)?.();
    else if (message.t === "message") {
      const { message_id: id, header, body } = message;
      if (await hear(mine.key, { message_id: id, header, body }, mine.device)) mine.channel.send(JSON.stringify({ t: "got", id }));
    }
  }

  const ice = () => {
    const urls = getSession()?.stun ?? [];
    return urls.length > 0 ? [{ urls }] : [];
  };

  async function dial(key, device) {
    if (dialling || link) return;
    dialling = true;
    const id = crypto.randomUUID();
    try {
      const opened = await call(ice(), async (sdp) => {
        const answered = new Promise((resolve, reject) => {
          answers.set(id, resolve);
          setTimeout(() => reject(new Error("No answer.")), 10_000);
        });
        await signal(key, device, { t: "call", id, sdp });
        return answered;
      });
      attach(key, device, opened);
    } catch {
      // They cannot reach each other; messages go over the internet.
    } finally {
      answers.delete(id);
      dialling = false;
    }
  }

  return {
    /// The friend this browser is connected to, or null.
    linked: () => link?.key ?? null,
    /// Be ready to connect to this friend, and to nobody else.
    watch(key) {
      if (key === watched) return;
      watched = key;
      drop();
      clearInterval(timer);
      if (!key) return;
      seek().catch(() => {});
      timer = setInterval(() => { if (navigator.onLine) seek().catch(() => {}); }, AGAIN);
    },
    /// A signal the server handed over.
    async receive(sealed) {
      const session = getSession();
      const key = sealed.sender;
      if (!session || key !== watched) return;
      const { content, device } = await openSealed(session, SIGNAL, sealed) ?? {};
      if (!content || content.to !== session.user || Math.abs(now() - content.at) > FRESH) return;
      if (content.t === "answer") answers.get(content.id)?.(String(content.sdp));
      else if (content.t === "here" && !link) {
        // One of the two calls, so that they do not both do.
        if (session.device < device.id) await dial(key, device);
        else if (!content.back) await signal(key, device, { t: "here", back: true });
      } else if (content.t === "call") {
        const { sdp, opened, close } = await answer(ice(), String(content.sdp));
        await signal(key, device, { t: "answer", id: content.id, sdp });
        const late = setTimeout(close, 15_000);
        opened.then((there) => {
          clearTimeout(late);
          attach(key, device, there);
        });
      }
    },
    /// Hand a sealed message over directly. Resolves to whether it arrived.
    async deliver(key, envelope) {
      const mine = link;
      const data = JSON.stringify({ t: "message", ...envelope });
      if (mine?.key !== key || data.length > MOST) return false;
      const id = envelope.message_id;
      let timeout;
      const arrived = new Promise((resolve) => {
        acks.set(id, () => resolve(true));
        timeout = setTimeout(() => resolve(false), ACK);
      });
      try {
        mine.channel.send(data);
        return await arrived;
      } catch {
        return false;
      } finally {
        clearTimeout(timeout);
        acks.delete(id);
      }
    },
  };
}
