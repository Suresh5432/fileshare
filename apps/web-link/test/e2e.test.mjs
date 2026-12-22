// Links end to end: the real server and PostgreSQL, the CLI, and real browsers.
//
//   scripts/build-web-link.sh && cargo build -p sharely -p sharely-server
//   TEST_DATABASE_URL=postgres://... node --test apps/web-link/test/e2e.test.mjs
//
// Skipped without TEST_DATABASE_URL. Uses google-chrome and firefox, or CHROME_BIN
// and FIREFOX_BIN.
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
import { openChrome, openFirefox, waitFor } from "./browsers.mjs";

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
  await cli("account", "create");
  // Three chunks, the last one short.
  const contents = randomBytes(2 * 1024 * 1024 + 4321);
  const source = join(work, "répertoire & co.bin");
  await writeFile(source, contents);
  const url = (await cli("link", "create", source)).split("\n").pop();
  assert.ok(url.startsWith(`${base}/l/`), url);

  const browsers = {
    Chrome: () => openChrome({ onNewDocument: "delete window.showSaveFilePicker" }),
    Firefox: openFirefox,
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
