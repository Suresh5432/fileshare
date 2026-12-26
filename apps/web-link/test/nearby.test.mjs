// Nearby sharing end to end: the real server and PostgreSQL, and real browsers.
//
//   scripts/build-web-link.sh && cargo build -p sharely-server
//   TEST_DATABASE_URL=postgres://... node --test apps/web-link/test/nearby.test.mjs
//
// Skipped without TEST_DATABASE_URL. The browsers are those of e2e.test.mjs.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { once } from "node:events";
import { readFile, readdir } from "node:fs/promises";
import { createServer } from "node:net";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { openChrome, openFirefox, openWebKit, waitFor } from "./browsers.mjs";

const databaseUrl = process.env.TEST_DATABASE_URL;
const repo = fileURLToPath(new URL("../../../", import.meta.url));
const bin = join(process.env.CARGO_TARGET_DIR ?? join(repo, "target"), "debug");
const PASSWORD = "correct horse battery";

/// Headless Chrome cannot show a save dialog. Counts how files travelled, too.
const PLAIN = `delete window.showSaveFilePicker; window.pieces = 0;
  if (window.RTCDataChannel) {
    const send = RTCDataChannel.prototype.send;
    RTCDataChannel.prototype.send = function (data) { if (typeof data !== "string") window.pieces += 1; return send.call(this, data); };
  }`;
const NO_WEBRTC = `${PLAIN} delete window.RTCPeerConnection;`;

const byte = "(i * 7 + (i >> 11)) & 255";
const contents = (size) => Buffer.from(Uint8Array.from({ length: size }, new Function("_", "i", `return ${byte}`)));
const digest = (bytes) => createHash("sha256").update(bytes).digest("hex");

const pick = (browser, name, size) => browser.evaluate(`(() => {
  const bytes = new Uint8Array(${size});
  for (let i = 0; i < bytes.length; i += 1) bytes[i] = ${byte};
  const chosen = new DataTransfer();
  chosen.items.add(new File([bytes], ${JSON.stringify(name)}));
  const input = document.getElementById("file");
  input.files = chosen.files;
  input.dispatchEvent(new Event("change", { bubbles: true }));
})()`);
const said = (browser, text) => waitFor(`"${text}"`, () => browser.evaluate(
  `document.getElementById("app").textContent.includes(${JSON.stringify(text)})`), 40);
const me = (browser) => waitFor("a name", () => browser.evaluate(
  `document.getElementById("nearby-me")?.textContent.replace("You are ", "")`));
/// Press the button `selector` in the row that mentions `text`.
const press = (browser, text, selector) => waitFor(`${selector} for ${text}`, () => browser.evaluate(`(() => {
  const row = [...document.querySelectorAll("#nearby li")].find((one) => one.textContent.includes(${JSON.stringify(text)}));
  const button = row?.querySelector(${JSON.stringify(selector)});
  button?.click();
  return Boolean(button);
})()`), 40);
const rows = (browser) => browser.evaluate(
  `[...document.querySelectorAll("#nearby-list li")].map((row) => row.querySelector(".words").textContent)`);
const choose = (browser, label) => browser.evaluate(
  `[...document.querySelectorAll("#nearby-how .segmented button")].find((one) => one.textContent === "${label}").click()`);

async function received(browser, name, size) {
  const path = join(browser.downloads, name);
  await waitFor(name, async () => (await readdir(browser.downloads)).includes(name)
    && (await readFile(path)).length === size, 40);
  assert.equal(digest(await readFile(path)), digest(contents(size)));
}

async function startServer(t) {
  const probe = createServer().listen(0, "127.0.0.1");
  await once(probe, "listening");
  const base = `http://127.0.0.1:${probe.address().port}`;
  probe.close();
  const server = spawn(join(bin, "sharely-server"), [], {
    cwd: repo,
    stdio: "ignore",
    env: {
      ...process.env,
      DATABASE_URL: databaseUrl,
      LISTEN_ADDR: base.slice("http://".length),
      SHARELY_WEB_LINK_DIR: join(repo, "apps/web-link/dist"),
      SHARELY_RATE_LIMITS: "off",
    },
  });
  t.after(() => server.kill("SIGTERM"));
  await waitFor("the server", async () => (await fetch(`${base}/l/nearby`)).ok, 60);
  return base;
}

test("browsers nearby", { skip: !databaseUrl && "TEST_DATABASE_URL is not set" }, async (t) => {
  const base = await startServer(t);
  const [a, b, blocked] = await Promise.all([
    openChrome({ onNewDocument: PLAIN }), openChrome({ onNewDocument: PLAIN }), openChrome({ onNewDocument: NO_WEBRTC }),
  ]);
  t.after(() => Promise.all([a, b, blocked].map((browser) => browser.close())));

  await t.test("a file goes straight from one browser to another", async () => {
    await Promise.all([a, b].map((browser) => browser.navigate(`${base}/l/nearby`)));
    const [mine, theirs] = await Promise.all([me(a), me(b)]);
    const size = 11 * 1024 * 1024 + 321;
    await waitFor("the file field", () => a.evaluate(`Boolean(document.getElementById("file"))`));
    await pick(a, "straight.bin", size);
    await press(a, theirs, ".send-nearby");
    await said(b, `from ${mine}`);
    await said(b, "not verified");
    await press(b, "straight.bin", ".accept");
    await received(b, "straight.bin", size);
    await said(a, "Sent straight.bin");
    assert.ok(await a.evaluate("window.pieces") > 100, "the file went over the direct connection");
  });

  await t.test("a declined or cancelled file is not sent", async () => {
    const [mine, theirs] = await Promise.all([me(a), me(b)]);
    await pick(a, "unwanted.bin", 1000);
    await press(a, theirs, ".send-nearby");
    await press(b, "unwanted.bin", ".decline");
    await said(a, "did not accept the file");
    await pick(a, "regretted.bin", 1000);
    await press(a, theirs, ".send-nearby");
    await said(b, `from ${mine}`);
    await press(a, theirs, ".ghost");
    await waitFor("the offer to go", () => b.evaluate(`!document.getElementById("offers")`));
    assert.deepEqual((await readdir(b.downloads)).filter((name) => /unwanted|regretted/.test(name)), []);
  });

  await t.test("in a room, a file goes by link when there is no direct way", async () => {
    await blocked.navigate(`${base}/l/nearby`);
    await me(blocked);
    await choose(blocked, "Room code");
    const code = await waitFor("a code", () => blocked.evaluate(`document.getElementById("room-code")?.textContent`));
    await a.navigate("about:blank");
    // As a phone opens it from the QR code.
    await a.navigate(`${base}/l/nearby#${code}`);
    const theirs = await me(a);
    const mine = await me(blocked);
    await waitFor("one another", async () => (await rows(blocked)).some((row) => row.includes(theirs)));
    // On the same network, but not in the room.
    assert.equal((await rows(a)).length, 1);
    const size = 2 * 1024 * 1024 + 99;
    await pick(a, "around.bin", size);
    await press(a, mine, ".send-nearby");
    await press(blocked, "around.bin", ".accept");
    await received(blocked, "around.bin", size);
    await said(a, "Sent around.bin");
  });

  await t.test("two browsers of one account find and verify each other", async () => {
    const username = `near-${randomBytes(6).toString("hex")}`;
    const fill = (browser, fields, button) => browser.evaluate(`(() => {
      for (const [id, value] of Object.entries(${JSON.stringify(fields)})) document.getElementById(id).value = value;
      document.getElementById("${button}").click();
    })()`);
    const shown = (browser, id) => waitFor(id, () => browser.evaluate(
      `Boolean(document.getElementById("${id}")?.getClientRects().length)`), 40);
    await a.navigate(`${base}/l/dashboard`);
    await shown(a, "signin-form");
    await a.evaluate(`[...document.querySelectorAll("button")].find((one) => one.textContent === "Create account").click()`);
    await shown(a, "create-form");
    await fill(a, { contact: `${username}@example.com`, username, password: PASSWORD }, "create");
    await shown(a, "dashboard");
    await b.navigate(`${base}/l/dashboard`);
    await shown(b, "signin-form");
    await fill(b, { name: username, password: PASSWORD }, "signin");
    await shown(b, "dashboard");

    await Promise.all([a, b].map((browser) => browser.navigate(`${base}/l/nearby`)));
    await Promise.all([me(a), me(b)]);
    await Promise.all([choose(a, "My people"), choose(b, "My people")]);
    await waitFor("one another", async () => (await rows(a)).length === 1 && (await rows(b)).length === 1);
    assert.match((await rows(a))[0], /Your device$/);
    await pick(a, "own.bin", 5000);
    await press(a, "Your device", ".send-nearby");
    await press(b, "own.bin", ".accept");
    await received(b, "own.bin", 5000);
    assert.ok(!(await b.evaluate(`document.body.textContent`)).includes("not verified"));
  });

  for (const [name, open] of [["Firefox", openFirefox], ["WebKit", openWebKit]]) {
    await t.test(`${name} and Chrome exchange files`, async () => {
      const other = await open();
      try {
        const room = `ABCD${name === "Firefox" ? "EF" : "GH"}`;
        await Promise.all([other, blocked].map((browser) => browser.navigate("about:blank")));
        await Promise.all([other, blocked, b].map((browser) => browser.navigate("about:blank")));
        await Promise.all([other, b].map((browser) => browser.navigate(`${base}/l/nearby#${room}`)));
        const [mine, theirs] = await Promise.all([me(other), me(b)]);
        const size = 3 * 1024 * 1024 + 7;
        for (const [from, to, target, file] of [[other, b, theirs, `from-${name}.bin`], [b, other, mine, `to-${name}.bin`]]) {
          await pick(from, file, size);
          await press(from, target, ".send-nearby");
          await press(to, file, ".accept");
          await received(to, file, size);
          await said(from, `Sent ${file}`);
        }
      } finally {
        await other.close();
      }
    });
  }
});
