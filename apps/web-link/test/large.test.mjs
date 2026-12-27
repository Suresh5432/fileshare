// A link at the free plan's 2 GB limit, saved by browsers without a save dialog.
// Build first: scripts/build-web-link.sh.
//
//   node --test apps/web-link/test/large.test.mjs
//
// Needs 2 GB of free disk for each browser in turn (SHARELY_BROWSER_TMP picks where).
// SHARELY_BROWSERS lists the browsers to use: Chrome,Firefox,WebKit unless set, and
// Safari on a Mac.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { createReadStream } from "node:fs";
import { readFile, rm, stat } from "node:fs/promises";
import { createServer } from "node:http";
import { once } from "node:events";
import { join } from "node:path";
import test from "node:test";
import { openChrome, openFirefox, openSafari, openWebKit, waitFor } from "./browsers.mjs";
import { loadCrypto } from "../src/lib/sharely-link-core.js";

const CHUNK = 1024 * 1024;
const TAG = 16;
// The most 1 MiB chunks whose ciphertext fits the plan's limit.
const count = Math.floor((2 * 1024 ** 3) / (CHUNK + TAG));
const size = count * CHUNK;

const dist = new URL("../dist/", import.meta.url);
const cipher = await loadCrypto(await readFile(new URL("sharely_link.wasm", dist)));
const linkId = randomBytes(16);
const key = randomBytes(32);
// The same noise in every chunk except its number, so a chunk that is lost,
// repeated or out of place changes the file's hash.
const noise = randomBytes(CHUNK);
const chunk = (index) => {
  noise.writeUInt32LE(index);
  return noise;
};

const types = { html: "text/html", js: "text/javascript", css: "text/css", wasm: "application/wasm", svg: "image/svg+xml", webp: "image/webp" };
const server = createServer(async (req, res) => {
  const { pathname } = new URL(req.url, "http://localhost");
  const file = async (name) => res
    .writeHead(200, { "content-type": types[name.split(".").pop()] })
    .end(await readFile(new URL(name, dist)));
  const wanted = /\/chunks\/(\d+)$/.exec(pathname);
  if (wanted) {
    const index = Number(wanted[1]);
    return res.writeHead(200).end(cipher.encrypt(1, key, linkId, index, index + 1 === count, chunk(index)));
  }
  if (pathname.startsWith("/l/assets/")) return file(pathname.split("/").pop());
  if (pathname.startsWith("/l/")) return file("index.html");
  if (pathname.startsWith("/v1/public/links/")) {
    return res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({
      cipher: 1, chunk_count: count, size_bytes: size + count * TAG, expires_at: "2030-01-01 00:00:00+00",
    }));
  }
  return res.writeHead(404).end();
});
server.listen(0, "127.0.0.1");
await once(server, "listening");
test.after(() => server.close());
const base = `http://127.0.0.1:${server.address().port}`;
// Unlike any file already in the Downloads folder Safari saves to.
const fileName = `sharely-large-${linkId.toString("hex")}.bin`;
const name = Buffer.from(fileName).toString("base64url");
const url = `${base}/l/${linkId.toString("hex")}#k=${key.toString("base64url")}&n=${name}`;

const expected = createHash("sha256");
for (let index = 0; index < count; index += 1) expected.update(chunk(index));
const digest = expected.digest("hex");

const browsers = {
  Chrome: () => openChrome({ onNewDocument: "delete window.showSaveFilePicker" }),
  Firefox: openFirefox,
  WebKit: openWebKit,
  Safari: openSafari,
};
for (const browserName of (process.env.SHARELY_BROWSERS ?? "Chrome,Firefox,WebKit").split(",")) {
  test(`${browserName} saves a 2 GB file without a save dialog`, async () => {
    const browser = await browsers[browserName]();
    const saved = join(browser.downloads, fileName);
    try {
      await browser.navigate(url);
      await waitFor("the download button", () => browser.evaluate(
        `document.getElementById("download")?.hidden === false`));
      await browser.evaluate(`void document.getElementById("download").click()`);
      await waitFor("the page to finish", async () => {
        const status = await browser.evaluate(`document.getElementById("status").textContent`);
        return /^(Done|The )/.test(status) && status;
      }, 600).then((status) => assert.match(status, /^Done/));
      await waitFor("the whole file", async () => (await stat(saved)).size === size, 180);
      const actual = createHash("sha256");
      for await (const part of createReadStream(saved, { highWaterMark: CHUNK })) actual.update(part);
      assert.equal(actual.digest("hex"), digest);
    } finally {
      await browser.close();
      await rm(saved, { force: true });
    }
  });
}
