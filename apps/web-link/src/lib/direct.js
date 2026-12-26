// A file straight from one browser to another, over a WebRTC data channel. Each chunk is
// encrypted as it is for a link, so what sets up the connection cannot read the file.
// `stopped` is a promise that rejects when the other side gives up.
import { CHUNK_SIZE, TAG_BYTES } from "./account.js";
import { getCrypto } from "./api.js";
import { AES, CHACHA, chunkCipher, inOrder } from "./chunks.js";

/// The most a message may hold in every browser.
const PIECE = 64 * 1024;
/// Chunks sent before the other side has to have saved the first of them. Pages from before
/// `fast` take no more than 8, and only the slower cipher.
const ahead = (fast) => (fast ? 16 : 8);
/// Chunks encrypted, decrypted or fetched at the same time.
const WIDTH = 4;
const FULL = 4 * 1024 * 1024;
const CONNECT_TIME = 10_000;
const GATHER_TIME = 3000;

/// `promise`, looking at `check` meanwhile, which throws once the user has cancelled.
async function patiently(promise, check) {
  for (;;) {
    let timer;
    const pause = new Promise((resolve) => { timer = setTimeout(resolve, 300); });
    const answer = await Promise.race([promise.then((value) => ({ value })), pause]);
    clearTimeout(timer);
    if (answer) return answer.value;
    await check();
  }
}

const event = (target, name, done) => new Promise((resolve) => {
  const look = () => {
    if (!done()) return;
    target.removeEventListener(name, look);
    resolve();
  };
  target.addEventListener(name, look);
  look();
});

const within = (time, promise) => {
  let timer;
  const late = new Promise((_, reject) => { timer = setTimeout(() => reject(new Error("No direct connection.")), time); });
  return Promise.race([promise, late]).finally(() => clearTimeout(timer));
};

/// This side's description of the connection, once it holds the addresses to try.
async function describe(connection) {
  await connection.setLocalDescription();
  await within(GATHER_TIME, event(connection, "icegatheringstatechange", () => connection.iceGatheringState === "complete"))
    .catch(() => {});
  return connection.localDescription.sdp;
}

/// The end of a channel as a rejected promise. The other side says why it stopped through
/// the server, which may take a moment longer than the channel to arrive.
const closed = (channel) => new Promise((_, reject) => {
  channel.addEventListener("close", () => {
    setTimeout(() => reject(new Error("The connection was lost. Send the file again.")), 1500);
  });
});

function link(connection, channel) {
  channel.binaryType = "arraybuffer";
  const lost = closed(channel);
  lost.catch(() => {});
  return {
    channel,
    lost,
    /// Answer the sender, if it is still there.
    say(text) {
      if (channel.readyState !== "open") throw new Error("The connection was lost. Send the file again.");
      channel.send(text);
    },
    close() {
      // What was already sent still arrives.
      channel.close();
      setTimeout(() => connection.close(), 2000);
    },
  };
}

/// Connect to the other side: `ask(sdp)` passes it this side's description and resolves to
/// its own. Rejects when the two cannot reach each other.
export async function call(iceServers, ask) {
  const connection = new RTCPeerConnection({ iceServers });
  try {
    const channel = connection.createDataChannel("file");
    const ready = event(channel, "open", () => channel.readyState === "open");
    const sdp = await ask(await describe(connection));
    await connection.setRemoteDescription({ type: "answer", sdp });
    await within(CONNECT_TIME, ready);
    return link(connection, channel);
  } catch (error) {
    connection.close();
    throw error;
  }
}

/// The other end of `call`: `{ sdp, opened, close }`. `opened` stays pending when no
/// connection comes about, as the sender then finds another way.
export async function answer(iceServers, sdp) {
  const connection = new RTCPeerConnection({ iceServers });
  const opened = new Promise((resolve) => {
    connection.addEventListener("datachannel", ({ channel }) => resolve(link(connection, channel)));
  });
  await connection.setRemoteDescription({ type: "offer", sdp });
  return { sdp: await describe(connection), opened, close: () => connection.close() };
}

/// Send the file, and return once the other side has saved it. `fast` once both sides said
/// that they can.
export async function sendOver({ channel, lost }, { file, count, id, key, fast }, transfer, stopped) {
  const cipher = await chunkCipher(await getCrypto(), fast ? AES : CHACHA, key, id);
  let saved = 0;
  let finished = false;
  let wake = () => {};
  channel.addEventListener("message", ({ data }) => {
    if (data === "finished") finished = true;
    else saved = Number(data);
    wake();
  });
  channel.bufferedAmountLowThreshold = FULL / 2;
  channel.addEventListener("bufferedamountlow", () => wake());
  const step = () => Promise.race([transfer.step(saved), stopped, lost]);
  const until = async (done) => {
    while (!done()) {
      const news = new Promise((resolve) => { wake = resolve; });
      await patiently(Promise.race([news, stopped, lost]), step);
    }
  };
  await inOrder(count, { width: WIDTH }, async (index) => {
    const plain = new Uint8Array(await file.slice(index * CHUNK_SIZE, (index + 1) * CHUNK_SIZE).arrayBuffer());
    return cipher.seal(index, index + 1 === count, plain);
  }, async (sealed, index) => {
    await until(() => index - saved < ahead(fast));
    await step();
    if (typeof sealed === "number") throw new Error("The file could not be encrypted.");
    for (let at = 0; at < sealed.length; at += PIECE) {
      await until(() => channel.bufferedAmount < FULL);
      channel.send(sealed.subarray(at, at + PIECE));
    }
  });
  await until(() => finished);
}

/// Listen for the chunks of `offer`: `first` resolves when data starts to arrive, and
/// each `chunk()` resolves to the next encrypted chunk.
export function listen({ channel }, { size, count, fast }) {
  const length = (index) => (index + 1 === count ? size - index * CHUNK_SIZE : CHUNK_SIZE) + TAG_BYTES;
  const whole = [];
  // Who waits for the chunks to come.
  const waiting = [];
  let part = null;
  let filled = 0;
  let index = 0;
  let begin;
  let broken = false;
  const first = new Promise((resolve) => { begin = resolve; });
  channel.addEventListener("message", ({ data }) => {
    if (broken) return;
    const bytes = data instanceof ArrayBuffer ? new Uint8Array(data) : null;
    part ??= index < count ? new Uint8Array(length(index)) : null;
    // Neither more than the file was said to be, nor more than was asked for.
    if (!bytes || !part || filled + bytes.length > part.length || whole.length > ahead(fast)) {
      broken = true;
    } else {
      part.set(bytes, filled);
      filled += bytes.length;
      if (filled === part.length) {
        whole.push(part);
        part = null;
        filled = 0;
        index += 1;
      }
    }
    begin();
    while (waiting.length > 0 && (whole.length > 0 || broken)) waiting.shift()();
  });
  return {
    first,
    async chunk() {
      const take = () => {
        if (broken) throw new Error("The file is damaged and was not saved.");
        return whole.shift();
      };
      if (whole.length > 0 || broken) return take();
      return new Promise((resolve, reject) => {
        waiting.push(() => { try { resolve(take()); } catch (error) { reject(error); } });
      });
    },
  };
}

/// Decrypt and save `count` chunks from `fetchChunk`, reporting each with `saved(done)`.
/// Returns whether the file is known to be on disk. `first` as for `inOrder`.
export async function save({ size, count, id, key, cipher: kind = CHACHA }, sink, fetchChunk, { transfer, stopped, first, saved = () => {} }) {
  const cipher = await chunkCipher(await getCrypto(), kind, key, id);
  let done = 0;
  const step = () => Promise.race([transfer.step(done), stopped]);
  await step();
  await inOrder(count, { width: WIDTH, first, wait: (promise) => patiently(Promise.race([promise, stopped]), step) },
    async (index) => cipher.open(index, index + 1 === count, await fetchChunk(index)),
    async (plain, index) => {
      const length = index + 1 === count ? size - index * CHUNK_SIZE : CHUNK_SIZE;
      if (typeof plain === "number" || plain.length !== length) throw new Error("The file is damaged and was not saved.");
      await sink.write(plain);
      done = index + 1;
      saved(done);
      await step();
    });
  return sink.finish();
}
