// Links end to end: the real server and PostgreSQL, the CLI, and real browsers.
//
//   scripts/build-web-link.sh && cargo build -p sharely -p sharely-server
//   TEST_DATABASE_URL=postgres://... node --test apps/web-link/test/e2e.test.mjs
//
// Skipped without TEST_DATABASE_URL. Uses google-chrome and firefox, or CHROME_BIN
// and FIREFOX_BIN, and WebKitGTK (see webkit.py).
import assert from "node:assert/strict";
import { execFile, spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:net";
import { once } from "node:events";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import test from "node:test";
import { accountDevices, packChain } from "../public/device.js";
import { hexToBytes, loadCrypto } from "../public/sharely-link-core.js";
import { openChrome, openFirefox, openWebKit, waitFor } from "./browsers.mjs";

const databaseUrl = process.env.TEST_DATABASE_URL;
const repo = fileURLToPath(new URL("../../../", import.meta.url));
const bin = join(process.env.CARGO_TARGET_DIR ?? join(repo, "target"), "debug");
const run = promisify(execFile);

async function freePort() {
  const probe = createServer().listen(0, "127.0.0.1");
  await once(probe, "listening");
  const { port } = probe.address();
  probe.close();
  return port;
}

test("links between the CLI, the server and browsers", { skip: !databaseUrl && "TEST_DATABASE_URL is not set" }, async (t) => {
  const work = await mkdtemp(join(tmpdir(), "sharely-e2e-"));
  const base = `http://127.0.0.1:${await freePort()}`;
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
  t.after(async () => {
    server.kill("SIGTERM");
    await rm(work, { recursive: true, force: true });
  });
  await waitFor("the server", async () => (await fetch(`${base}/l/dashboard`)).ok, 60);

  const database = join(work, "cli.sqlite");
  const cli = async (...args) =>
    (await run(join(bin, "sharely"), [...args, "--server", base, "--database", database])).stdout.trim();
  const user = /user_id=([0-9a-f]{64})/.exec(await cli("account", "create"))[1];
  // Three chunks, the last one short.
  const contents = randomBytes(2 * 1024 * 1024 + 4321);
  const source = join(work, "répertoire & co.bin");
  await writeFile(source, contents);
  const url = (await cli("link", "create", source)).split("\n").pop();
  assert.ok(url.startsWith(`${base}/l/`), url);

  // Someone with another account.
  const friendDatabase = join(work, "friend.sqlite");
  const friend = async (...args) => (await run(join(bin, "sharely"),
    [...args, ...(args[0] === "contact" ? [] : ["--server", base]), "--database", friendDatabase])).stdout.trim();
  const friendUser = /user_id=([0-9a-f]{64})/.exec(await friend("account", "create"))[1];
  const { w: wasm } = await loadCrypto(await readFile(join(repo, "apps/web-link/dist/sharely_link.wasm")));

  const browsers = {
    Chrome: () => openChrome({ onNewDocument: "delete window.showSaveFilePicker" }),
    Firefox: openFirefox,
    WebKit: openWebKit,
  };
  for (const [name, open] of Object.entries(browsers)) {
    await t.test(`${name} downloads and decrypts a link made by the CLI`, async () => {
      const browser = await open();
      try {
        await browser.navigate(url);
        await waitFor("the download button", () => browser.evaluate(
          `document.getElementById("download")?.hidden === false`));
        assert.equal(await browser.evaluate(`document.getElementById("name").textContent`), "répertoire & co.bin");
        await browser.evaluate(`document.getElementById("download").click()`);
        await waitFor("the saved file", async () => {
          for (const entry of await readdir(browser.downloads)) {
            if (contents.equals(await readFile(join(browser.downloads, entry)))) return true;
          }
          return false;
        }, 60);
        assert.match(await browser.evaluate(`document.getElementById("status").textContent`), /Done/);
      } finally {
        await browser.close();
      }
    });
  }

  for (const [name, open] of Object.entries(browsers)) {
    await t.test(`${name} joins the account and exchanges files with the CLI`, async () => {
      const browser = await open();
      const click = (selector) => browser.evaluate(`document.querySelector('${selector}').click()`);
      const text = (selector) => browser.evaluate(`document.querySelector('${selector}').textContent`);
      const shown = (selector) => browser.evaluate(
        `(() => { const found = document.querySelector('${selector}'); return Boolean(found?.getClientRects().length); })()`);
      const status = async (expected) => waitFor(expected, async () => (await text("#status")).includes(expected));
      try {
        await browser.navigate(`${base}/l/dashboard`);
        await waitFor("the join form", () => shown("#join"));
        await browser.evaluate(`document.getElementById("user").value = "${user}"`);
        await browser.evaluate(`document.getElementById("device-name").value = "${name} web"`);
        await click("#join");
        await waitFor("the join request", () => shown("#request"));
        await click("#finish");
        await status("Not approved yet");

        // The request survives a reload, and the approving device shows the same fingerprint.
        const joinText = await browser.evaluate(`document.getElementById("request").value`);
        await browser.navigate("about:blank");
        await browser.navigate(`${base}/l/dashboard`);
        await waitFor("the stored request", () => shown("#request"));
        const request = await browser.evaluate(`document.getElementById("request").value`);
        assert.equal(request, joinText);
        assert.equal(await browser.evaluate(`document.getElementById("request-qr").hidden
          || document.getElementById("request-qr").getContext("2d").getImageData(16, 16, 1, 1).data[0]`), 0, "the QR code is drawn");
        const approval = await cli("account", "approve", request, "--yes");
        assert.ok(approval.includes(`name=${name} web fingerprint=${await text("#fingerprint")}`), approval);
        await click("#finish");
        await status("Signed in.");

        const source = join(work, `for-${name}.bin`);
        const contents = randomBytes(1024 * 1024 + 77);
        await writeFile(source, contents);
        const sent = /share_id=([0-9a-f]{32})/.exec(
          await cli("mailbox", "send", source, "--chunk-size", "300000"))[1];
        await click("#refresh");
        const row = `li[data-share="${sent}"]`;
        await waitFor("the file in the inbox", () => shown(row));
        await click(`${row} .save`);
        await status("is in your downloads");
        await waitFor("the saved file", async () => {
          for (const entry of await readdir(browser.downloads)) {
            if (contents.equals(await readFile(join(browser.downloads, entry)))) return entry === `for-${name}.bin`;
          }
          return false;
        }, 60);
        await click(`${row} .done`);
        await waitFor("the inbox to clear", async () => !(await shown(row)));

        await browser.evaluate(`(() => {
          const files = new DataTransfer();
          files.items.add(new File([new Uint8Array(1024 * 1024 + 10).map((_, i) => i * 3)], "from ${name}.bin"));
          document.getElementById("file").files = files.files;
        })()`);
        await click("#send");
        await status(`Sent from ${name}.bin`);
        const waiting = await cli("mailbox", "inbox");
        const back = new RegExp(`share_id=([0-9a-f]{32}) from=${name} web `).exec(waiting)[1];
        const output = join(work, `received from ${name}`);
        await cli("mailbox", "receive", back, "--output", output);
        assert.deepEqual(await readFile(join(output, `from ${name}.bin`)),
          Buffer.from(new Uint8Array(1024 * 1024 + 10).map((_, i) => i * 3)));

        // The friend knows this browser by its key; the browser does not know them yet.
        const { chain } = await (await fetch(`${base}/v1/accounts/${user}/chain`)).json();
        const web = accountDevices(wasm, hexToBytes(user), packChain([]), packChain(chain))
          .find((device) => device.name === `${name} web`);
        const key = Buffer.concat([web.signing, web.encryption]).toString("hex");
        await friend("contact", "add", `${name} web`, key, "--verified");
        const letter = join(work, `from-a-friend-to-${name}.bin`);
        const words = randomBytes(5000);
        await writeFile(letter, words);
        const gift = /share_id=([0-9a-f]{32})/.exec(await friend("mailbox", "send", letter, "--to", `${name} web`))[1];
        const parcel = `li[data-share="${gift}"]`;
        await click("#refresh");
        await waitFor("the friend's file", () => shown(parcel));
        assert.match(await text(parcel), /not a contact/);
        assert.equal(await shown(`${parcel} .save`), false);

        const add = async (code, expected) => {
          await browser.evaluate(`document.getElementById("contact-name").value = "Friend"`);
          await browser.evaluate(`document.getElementById("contact-code").value = "${code}"`);
          await click("#add-contact");
          await status(expected);
        };
        await add("abc", "That is not an account ID");
        await add(user, "already one of your devices");
        await add(friendUser, "Friend was added.");
        await add(friendUser, "already one of your devices or contacts");
        assert.match(await text(parcel), /^From Friend /);
        await click(`${parcel} .save`);
        await status("is in your downloads");
        await waitFor("the friend's file to be saved", async () =>
          words.equals(await readFile(join(browser.downloads, `from-a-friend-to-${name}.bin`))));
        await click(`${parcel} .done`);
        await waitFor("the inbox to clear", async () => !(await shown(parcel)));

        await browser.evaluate(`document.getElementById("send-to").value = "${friendUser}"`);
        await click("#send");
        await status(`Sent from ${name}.bin to Friend.`);
        const reply = new RegExp(`share_id=([0-9a-f]{32}) from=${name} web `).exec(await friend("mailbox", "inbox"))[1];
        const replied = join(work, `reply from ${name}`);
        await friend("mailbox", "receive", reply, "--output", replied);
        assert.equal((await readFile(join(replied, `from ${name}.bin`))).length, 1024 * 1024 + 10);
        assert.equal(await cli("mailbox", "inbox").then((left) => left.includes(`from=${name} web`)), false,
          "a file for the friend does not go to the account's devices");

        await click(`li[data-contact="${friendUser}"] button`);
        await waitFor("the contact to go", async () => !(await shown(`li[data-contact="${friendUser}"]`)));
      } finally {
        await browser.close();
      }
    });
  }

  await t.test("the dashboard signs in, remembers its key, and makes and revokes links", async () => {
    // The CLI has no keystore, so its database holds the seed as it is.
    const { DatabaseSync } = await import("node:sqlite");
    const store = new DatabaseSync(database, { readOnly: true });
    const seed = Buffer.from(store.prepare("SELECT sealed_seed FROM identity").get().sealed_seed).toString("hex");
    store.close();

    const chrome = await openChrome();
    const text = (id) => chrome.evaluate(`document.getElementById("${id}").textContent`);
    const opened = () => waitFor("the dashboard page", () => chrome.evaluate(
      `document.readyState === "complete" && document.getElementById("signin")?.onclick != null`));
    const signedIn = () => waitFor("sign-in", async () => {
      const status = await text("status");
      if (await chrome.evaluate(`document.getElementById("status").classList.contains("error")`)) assert.fail(status);
      return status === "Signed in.";
    });
    try {
      await chrome.navigate(`${base}/l/dashboard`);
      await opened();
      await chrome.evaluate(`document.getElementById("seed").value = "${seed}"`);
      await chrome.evaluate(`document.getElementById("signin").click()`);
      await signedIn();
      assert.equal(await chrome.evaluate(`document.getElementById("seed").value`), "");
      const kept = await chrome.evaluate(`new Promise((resolve, reject) => {
        const opening = indexedDB.open("sharely-web", 1);
        opening.onerror = () => reject(opening.error);
        opening.onsuccess = () => {
          const keys = opening.result.transaction("keys").objectStore("keys");
          const wrapping = keys.get("wrapping"), device = keys.get("device");
          device.onsuccess = () => {
            const hex = Array.from(device.result.sealed, (b) => b.toString(16).padStart(2, "0")).join("");
            opening.result.close();
            resolve({ extractable: wrapping.result.extractable, hex });
          };
        };
      })`);
      assert.equal(kept.extractable, false);
      assert.ok(!kept.hex.includes(seed), "the seed is stored encrypted");

      // After a reload the stored key signs in, with nothing pasted.
      await chrome.navigate("about:blank");
      await chrome.navigate(`${base}/l/dashboard`);
      await opened();
      await waitFor("the stored device", () => chrome.evaluate(`document.getElementById("forget").hidden === false`));
      await chrome.evaluate(`document.getElementById("signin").click()`);
      await signedIn();

      // Two chunks from the browser, opened by the CLI.
      await chrome.evaluate(`(() => {
        const bytes = new Uint8Array(1024 * 1024 + 10).map((_, i) => i * 7);
        const files = new DataTransfer();
        files.items.add(new File([bytes], "from-browser.bin"));
        document.getElementById("file").files = files.files;
        document.getElementById("upload").click();
      })()`);
      const created = await waitFor("the new link", async () =>
        (await chrome.evaluate(`!document.getElementById("created").hidden`)) && text("created"));
      const output = join(work, "opened");
      await cli("link", "open", created, "--output", output);
      const saved = await readFile(join(output, "from-browser.bin"));
      assert.deepEqual(saved, Buffer.from(new Uint8Array(1024 * 1024 + 10).map((_, i) => i * 7)));

      const id = new URL(created).pathname.split("/").pop();
      await waitFor("the link list", () => chrome.evaluate(
        `[...document.querySelectorAll("#links li")].some((li) => li.textContent.includes("${id}"))`));
      await chrome.evaluate(`[...document.querySelectorAll("#links li")]
        .find((li) => li.textContent.includes("${id}")).querySelector("button").click()`);
      await waitFor("the link to be revoked", async () =>
        (await fetch(`${base}/v1/public/links/${id}`)).status === 404);

      await chrome.evaluate(`document.getElementById("forget").click()`);
      await waitFor("the key to be forgotten", () => chrome.evaluate(
        `document.getElementById("forget").hidden && document.getElementById("dashboard").hidden`));
      await chrome.navigate("about:blank");
      await chrome.navigate(`${base}/l/dashboard`);
      await opened();
      await chrome.evaluate(`document.getElementById("signin").click()`);
      await waitFor("the seed prompt", async () => (await text("status")) === "Enter a device seed.");
    } finally {
      await chrome.close();
    }
  });
});
