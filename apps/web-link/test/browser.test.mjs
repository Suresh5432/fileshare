// The built pages in a real Chromium; requires google-chrome (or CHROME_BIN).
// Build first: scripts/build-web-link.sh. Tests against a real server, and in
// Firefox, are in e2e.test.mjs.
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { readFile, readdir } from "node:fs/promises";
import { once } from "node:events";
import { join } from "node:path";
import test from "node:test";
import { openChrome, waitFor } from "./browsers.mjs";

const root = new URL("../", import.meta.url);
const vectors = JSON.parse(await readFile(new URL("test/vectors.json", root), "utf8"));
const plaintext = Buffer.from(vectors.plaintext_hex, "hex");
const link = new URL(vectors.url);
const linkId = link.pathname.split("/").pop();

// The server's own policy: it blocks inline styles and scripts, among other things.
const policy = /const PAGE_CSP: &str = "([^"]+)"/.exec(
  await readFile(new URL("../../crates/server/src/links.rs", root), "utf8"))[1].replace(/\\\n\s*/g, "");

// Serves the built files the way the server does, and one link's public API.
const types = { html: "text/html", js: "text/javascript", css: "text/css", wasm: "application/wasm", svg: "image/svg+xml", webp: "image/webp" };
const server = createServer(async (req, res) => {
  const { pathname } = new URL(req.url, "http://localhost");
  const file = async (name) => res
    .writeHead(200, { "content-type": types[name.split(".").pop()], "content-security-policy": policy })
    .end(await readFile(new URL(`dist/${name}`, root)));
  const chunk = new RegExp(`^/v1/public/links/${linkId}/chunks/(\\d+)$`).exec(pathname);
  if (pathname === "/l/dashboard") return file("dashboard.html");
  if (pathname === "/l/nearby") return file("nearby.html");
  if (pathname === "/") return file("home.html");
  if (pathname === "/privacy" || pathname === "/support") return file(`${pathname.slice(1)}.html`);
  if (pathname === "/account/delete") return file("delete.html");
  if (/^\/l\/[0-9a-f]{32}$/.test(pathname)) return file("index.html");
  if (/^\/l\/assets\/[\w.-]+$/.test(pathname)) return file(pathname.split("/").pop());
  if (chunk) return res.writeHead(200).end(Buffer.from(vectors.chunks_hex[Number(chunk[1])], "hex"));
  if (pathname === `/v1/public/links/${linkId}`) {
    return res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({
      cipher: vectors.cipher, chunk_count: vectors.chunks_hex.length,
      size_bytes: plaintext.length, expires_at: "2030-01-01 00:00:00+00",
    }));
  }
  return res.writeHead(404).end();
});
server.listen(0, "127.0.0.1");
await once(server, "listening");
const base = `http://127.0.0.1:${server.address().port}`;
const linkPath = `${link.pathname}${link.hash}`;

// Each page picks its save path through `?picker`: a stand-in for the save dialog,
// which headless Chrome cannot show, or no picker, as in Firefox and Safari.
const chrome = await openChrome({
  onNewDocument: `window.problems = [];
  addEventListener("securitypolicyviolation", (event) => window.problems.push(event.violatedDirective));
  addEventListener("error", (event) => window.problems.push(event.message));
  if (location.search === "?picker") {
    window.saved = [];
    window.showSaveFilePicker = async (options) => {
      window.savedName = options.suggestedName;
      return { createWritable: async () => ({
        write: async (bytes) => { window.saved.push(...bytes); },
        close: async () => { window.savedDone = true; },
        abort: async () => {},
      }) };
    };
  } else { delete window.showSaveFilePicker; }`,
});
test.after(async () => {
  await chrome.close();
  server.close();
});

const viewports = [
  { name: "phone", width: 390, height: 844, mobile: true },
  { name: "desktop", width: 1440, height: 900, mobile: false },
];
const fits = `document.documentElement.scrollWidth <= innerWidth &&
  document.querySelector(".card").getBoundingClientRect().width <= innerWidth`;

for (const viewport of viewports) {
  test(`a link shows its file and size, ready to download (${viewport.name})`, async () => {
    await chrome.setViewport(viewport);
    await chrome.navigate("about:blank");
    await chrome.navigate(base + linkPath);
    await waitFor("the download button", () => chrome.evaluate(
      `location.pathname === "${link.pathname}" && document.getElementById("download")?.hidden === false`));
    assert.equal(await chrome.evaluate(`document.getElementById("name").textContent`), "fox & dog.txt");
    assert.match(await chrome.evaluate(`document.getElementById("meta").textContent`), /available until/);
    assert.equal(await chrome.evaluate(`document.querySelector(".card").classList.contains("is-error")`), false);
    assert.equal(await chrome.evaluate(fits), true);
  });

  test(`the dashboard starts at sign-in (${viewport.name})`, async () => {
    await chrome.setViewport(viewport);
    await chrome.navigate(`${base}/l/dashboard`);
    await waitFor("the dashboard", () => chrome.evaluate(
      `document.querySelector("h1")?.textContent === "Web account"
        && Boolean(document.getElementById("signin-form"))`));
    assert.equal(await chrome.evaluate(`document.getElementById("dashboard").hidden`), true);
    assert.equal(await chrome.evaluate(`document.getElementById("forget").hidden`), true);
    assert.equal(await chrome.evaluate(fits), true);
  });
}

test("a file saves without a save dialog, as in Firefox and Safari", async () => {
  await chrome.navigate("about:blank");
  await chrome.navigate(base + linkPath);
  await waitFor("the download button", () => chrome.evaluate(
    `document.getElementById("download")?.hidden === false`));
  await chrome.evaluate(`document.getElementById("download").click()`);
  const name = await waitFor("the saved file", async () =>
    (await readdir(chrome.downloads)).find((entry) => entry.endsWith(".txt")));
  await waitFor("the file's contents", async () =>
    plaintext.equals(await readFile(join(chrome.downloads, name))));
  assert.match(await chrome.evaluate(`document.getElementById("status").textContent`), /Done/);
});

test("a file streams to the place the save dialog picked", async () => {
  await chrome.navigate(`${base}${link.pathname}?picker${link.hash}`);
  await waitFor("the download button", () => chrome.evaluate(
    `document.getElementById("download")?.hidden === false`));
  await chrome.evaluate(`document.getElementById("download").click()`);
  await waitFor("the file to be written", () => chrome.evaluate(`window.savedDone === true`));
  assert.equal(await chrome.evaluate(`window.savedName`), "fox & dog.txt");
  assert.deepEqual(Buffer.from(await chrome.evaluate(`window.saved`)), plaintext);
});

test("a removed link says so", async () => {
  await chrome.navigate(`${base}/l/${"0".repeat(32)}${link.hash}`);
  await waitFor("the error", () => chrome.evaluate(
    `document.getElementById("name")?.textContent === "Link unavailable"`));
  assert.equal(await chrome.evaluate(`document.getElementById("download").hidden`), true);
});

test("React takes over every page as built, within the server's policy", async () => {
  for (const path of ["/", "/privacy", "/support", "/account/delete", "/l/dashboard", "/l/nearby", linkPath]) {
    await chrome.navigate("about:blank");
    await chrome.navigate(base + path);
    await waitFor(`React on ${path}`, () => chrome.evaluate(`document.documentElement.dataset.ready === "yes"`));
    // A page that differed from its HTML would be reported here and drawn again.
    assert.deepEqual(await chrome.evaluate(`window.problems`), [], path);
  }
});
