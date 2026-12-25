// The desktop app's screens in Chrome, with the real app logic and server behind them.
//
//   cargo build -p sharely-server && cargo build -p sharely-desktop --example serve
//   TEST_DATABASE_URL=postgres://... node --test apps/desktop/test/screens.test.mjs
//
// Skipped without TEST_DATABASE_URL.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { once } from "node:events";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { openChrome, waitFor } from "../../web-link/test/browsers.mjs";

const databaseUrl = process.env.TEST_DATABASE_URL;
const repo = fileURLToPath(new URL("../../../", import.meta.url));
const bin = join(process.env.CARGO_TARGET_DIR ?? join(repo, "target"), "debug");
const text = JSON.stringify;

async function freePort() {
  const probe = createServer().listen(0, "127.0.0.1");
  await once(probe, "listening");
  const { port } = probe.address();
  probe.close();
  return port;
}

/// One computer: the app, and a browser showing its window.
async function computer(t, work, name) {
  const app = spawn(join(bin, "examples", "serve"), [join(work, name), name], { stdio: ["ignore", "pipe", "inherit"] });
  t.after(() => app.kill("SIGTERM"));
  const [line] = await Promise.race([
    once(app.stdout, "data"),
    once(app, "exit").then(() => { throw new Error(`${name} did not start`); }),
  ]);
  const browser = await openChrome();
  t.after(() => browser.close());
  await browser.setViewport({ width: 960, height: 760, mobile: false });
  const address = String(line).trim();
  await browser.navigate(address);
  const js = browser.evaluate;
  const self = {
    js,
    name,
    async sees(what, seconds) {
      try {
        await waitFor(what, () => js(`document.body.innerText.includes(${text(what)})`), seconds);
      } catch {
        throw new Error(`${name} does not see "${what}" but:\n${await js("document.body.innerText")}`);
      }
    },
    /// Click a button by its label, in the item or card with `within` if given.
    async click(label, within = "") {
      await waitFor(`${name}: button ${label}`, () => js(`(() => {
        const place = document.querySelector("dialog[open]") ?? document.querySelector(".page");
        const found = [...place.querySelectorAll("button")].find((each) =>
          each.innerText === ${text(label)} && !each.disabled &&
          (!${text(within)} || each.closest(".item, .card")?.innerText.includes(${text(within)})));
        found?.click();
        return Boolean(found);
      })()`));
    },
    async type(label, value) {
      await waitFor(`${name}: field ${label}`, () => js(`(() => {
        const field = [...document.querySelectorAll("label")].find((each) => each.innerText.trim() === ${text(label)});
        const control = field?.querySelector("input, select, textarea");
        if (!control) return false;
        control.value = ${text(value)};
        control.dispatchEvent(new Event("input", { bubbles: true }));
        return true;
      })()`));
    },
    async go(screen) {
      await js(`[...document.querySelectorAll("nav button")].find((each) => each.innerText === ${text(screen)}).click()`);
      await waitFor(screen, () => js(`document.querySelector("main h1")?.innerText === ${text(screen)}`));
    },
    text: (selector) => waitFor(selector, () => js(`document.querySelector(${text(selector)})?.innerText`)),
    drop: (...paths) => fetch(`${address}/dropped`, {
      method: "POST", headers: { "content-type": "application/json" }, body: text(paths),
    }),
    system: (key, value) => js(value === undefined ? `window.system.${key}` : `void (window.system.${key} = ${text(value)})`),
    async shot(file) { if (process.env.SHARELY_SHOTS) await writeFile(join(process.env.SHARELY_SHOTS, file), await browser.screenshot()); },
  };
  return self;
}

test("two computers, from first start to shared files", { skip: !databaseUrl && "TEST_DATABASE_URL is not set" }, async (t) => {
  const work = await mkdtemp(join(process.env.SHARELY_BROWSER_TMP ?? tmpdir(), "sharely-desktop-"));
  t.after(() => rm(work, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }));
  const base = `http://127.0.0.1:${await freePort()}`;
  const server = spawn(join(bin, "sharely-server"), [], {
    cwd: repo,
    stdio: "ignore",
    env: { ...process.env, DATABASE_URL: databaseUrl, LISTEN_ADDR: base.slice("http://".length), SHARELY_RATE_LIMITS: "off" },
  });
  t.after(() => server.kill("SIGTERM"));
  await waitFor("the server", async () => (await fetch(`${base}/healthz`)).status > 0, 60);
  const [mac, pc] = await Promise.all([computer(t, work, "Mac"), computer(t, work, "PC")]);
  const contents = randomBytes(1_300_000);
  const file = join(work, "holiday photo.jpg");
  await writeFile(file, contents);

  await t.test("an account is made on one and joined from the other", async () => {
    for (const each of [mac, pc]) {
      await each.sees("Sharely needs a server");
      await each.type("Server address", "http://example.org");
      await each.click("Save server");
      await each.sees("only for localhost");
      await each.type("Server address", base);
      await each.click("Save server");
      await each.sees("Create a new account with this device");
    }
    await mac.shot("start.png");
    await mac.click("Create account");
    await mac.sees("Account created.");
    await pc.type("Account ID", await mac.text("#account-id"));
    await pc.click("Make join request");
    await pc.sees("approve it there");
    await mac.type("Join request", await pc.text("#request"));
    await mac.click("Check request");
    await mac.sees("Add “PC”?");
    await pc.sees(await mac.text("#fingerprint"));
    await mac.click("Fingerprints match, approve");
    await mac.sees("Approved.");
    await pc.click("I approved it, join");
    await pc.sees("This device joined the account.");
    await pc.sees("Mailbox:");
    await pc.shot("account.png");
  });

  await t.test("a file goes through the inbox", async () => {
    await mac.go("Inbox");
    await mac.system("file", file);
    await mac.click("Choose a file");
    await mac.sees("holiday photo.jpg");
    await mac.click("Send");
    await mac.sees("Sent holiday photo.jpg to 1 device.");
    await pc.go("Inbox");
    await pc.sees("From Mac");
    await pc.click("Receive", "From Mac");
    await pc.sees("Received holiday photo.jpg.");
    await pc.sees("Nothing is waiting.");
    await pc.shot("inbox.png");
    await pc.click("Show in folder");
    const [path] = await waitFor("the revealed file", async () => (await pc.system("revealed")).length && pc.system("revealed"));
    assert.deepEqual(await readFile(path), contents);
    await pc.go("History");
    await pc.sees("Received holiday photo.jpg");
  });

  await t.test("a file goes straight to the other computer over the internet", async () => {
    await pc.go("People");
    await mac.go("Inbox");
    await mac.system("file", file);
    await mac.click("Choose a file");
    await mac.sees("holiday photo.jpg");
    await mac.click("Ask to send");
    await mac.sees("Waiting for My PC to accept");
    await pc.sees("Your device Mac wants to send you a file.", 30);
    await pc.go("Inbox");
    await pc.shot("request.png");
    await pc.click("Accept");
    await mac.sees("Sent holiday photo.jpg to My PC.", 30);
    await pc.sees("Received holiday photo.jpg.");
  });

  await t.test("a link is made, copied and opened", async () => {
    await mac.go("Links");
    await mac.click("Choose a file");
    await mac.click("Make link");
    await mac.sees("Link made and copied.");
    assert.equal(await mac.text("#link"), await mac.system("clipboard"));
    await pc.go("Links");
    await pc.type("Link", await mac.system("clipboard"));
    await pc.click("Download");
    await pc.sees("Received holiday photo.jpg.");
    await mac.click("Delete");
    await mac.sees("It stops working for everyone");
    await mac.click("Cancel");
    await mac.sees("1.3 MB file");
    await mac.click("Delete");
    await mac.click("Delete");
    await mac.sees("No active links.");
  });

  await t.test("both can write in a note at once", async () => {
    await mac.go("Notes");
    await pc.go("Notes");
    await mac.type("Title", "Shopping");
    await mac.click("Create note");
    await mac.sees("Saved as you type.");
    const write = (each, value) => each.js(`(() => { const editor = document.querySelector("textarea");
      editor.value = ${text(value)}; editor.dispatchEvent(new Event("input", { bubbles: true })); })()`);
    const reads = (each, value) => waitFor(`${each.name} to read ${value}`, async () =>
      await each.js(`document.querySelector("textarea")?.value`) === value);
    await write(mac, "milk\neggs");
    await pc.click("Open", "Shopping");
    await reads(pc, "milk\neggs");
    await Promise.all([write(mac, "oat milk\neggs"), write(pc, "milk\neggs\ntea")]);
    await Promise.all([reads(mac, "oat milk\neggs\ntea"), reads(pc, "oat milk\neggs\ntea")]);
    await mac.shot("note.png");
    await mac.go("History");
  });

  await t.test("a folder shows its files on both", async () => {
    await mac.go("Folders");
    await mac.type("Name", "Trip");
    await mac.click("Create folder");
    await mac.click("Add a file");
    await mac.sees("Added holiday photo.jpg.");
    await pc.go("Folders");
    await pc.click("Open", "Trip");
    await pc.sees("holiday photo.jpg");
    await pc.click("Save a copy");
    await pc.sees("Saved holiday photo.jpg.");
  });

  await t.test("a folder on disk follows it, and dropped files go in", async () => {
    const onDisk = join(work, "Trip on PC");
    await mkdir(onDisk);
    await pc.system("folder", onDisk);
    await pc.click("Choose a folder…");
    await pc.sees("This folder is kept on this computer now.");
    assert.deepEqual(await readFile(join(onDisk, "holiday photo.jpg")), contents);
    await pc.shot("folder.png");
    const [plan, list] = [join(work, "plan.txt"), join(work, "list.txt")];
    await writeFile(plan, "north");
    await writeFile(list, "tent");
    await mac.drop(plan, list);
    await mac.sees("Added 2 files.");
    await waitFor("the dropped file on the PC", async () =>
      await readFile(join(onDisk, "plan.txt"), "utf8").catch(() => "") === "north", 60);
    await pc.sees("list.txt");
    await pc.click("Stop syncing here");
    await pc.sees("Stopped. The files on this computer stay.");
  });

  await t.test("a dropped file is chosen, and arrives by itself", async () => {
    await mac.go("History");
    await mac.drop(join(work, "plan.txt"));
    await mac.sees("plan.txt is chosen.");
    await mac.go("Inbox");
    await mac.click("Send");
    await mac.sees("Sent plan.txt to 1 device.");
    await pc.go("Settings");
    const toggle = `[...document.querySelectorAll("label")].find((each) => each.innerText.includes("Receive by itself")).querySelector("input")`;
    await pc.js(`${toggle}.click()`);
    await pc.sees("Received plan.txt.", 30);
    assert.equal(await pc.js(`${toggle}.checked`), true);
    await pc.shot("settings.png");
    await pc.go("Inbox");
    await pc.sees("Nothing is waiting.");
    await pc.sees("Show in folder");
    await pc.go("Settings");
    await pc.js(`${toggle}.click()`);
  });

  await t.test("crash reports are off until the user turns them on", async () => {
    await pc.go("Settings");
    const toggle = `[...document.querySelectorAll("label")].find((each) => each.innerText.includes("Send crash reports")).querySelector("input")`;
    assert.equal(await pc.js(`${toggle}.checked`), false);
    await pc.js(`${toggle}.click()`);
    await pc.go("History");
    await pc.go("Settings");
    assert.equal(await pc.js(`${toggle}.checked`), true);
    await pc.js(`${toggle}.click()`);
  });

  await t.test("copied text reaches the other computer", async () => {
    for (const each of [mac, pc]) {
      await each.go("Clipboard");
      await each.js(`document.querySelector("main input").click()`);
      await each.sees("Send what I copied");
    }
    await mac.system("clipboard", "copied <b>text</b>");
    await mac.click("Send what I copied");
    await pc.sees("Copied text from your other device.", 30);
    assert.equal(await pc.system("clipboard"), "copied <b>text</b>");
  });

  await t.test("waiting for a nearby sender can be cancelled, with the app still usable", async () => {
    await mac.go("Nearby");
    await mac.click("Receive a file");
    await mac.sees("Waiting for a sender…");
    await mac.go("People");
    await mac.type("Name", "<img src=x>");
    await mac.type("Their account ID or device key", "nonsense");
    await mac.click("Add contact");
    await mac.sees("That is not an account ID or a device key.");
    await mac.shot("people.png");
    await mac.click("Cancel");
    await waitFor("the transfer to end", async () => !await mac.js(`document.querySelector("#transfers").innerText`));
  });

  await t.test("what the system blocks is explained", async () => {
    await mac.system("access", { system: "windows", firewall: "blocked" });
    await mac.go("Nearby");
    await mac.sees("Windows Firewall blocks Sharely");
    await mac.shot("firewall.png");
    await mac.click("Allow Sharely");
    await mac.sees("Windows lets nearby devices in now.");
    assert.equal(await mac.js(`document.body.innerText.includes("Windows may block")`), false);
    await mac.system("access", { system: "macos", firewall: null });
    await mac.go("Nearby");
    await mac.click("Find devices");
    await mac.sees("No devices found.", 30);
    await mac.click("Open System Settings");
    await waitFor("the settings", async () => (await mac.system("opened")).includes("network settings"));
  });

  await t.test("the app can start with the computer", async () => {
    const toggle = `[...document.querySelectorAll("label")].find((each) => each.innerText.includes("when I sign in")).querySelector("input")`;
    await mac.go("Settings");
    assert.equal(await mac.js(`${toggle}.checked`), false);
    await mac.js(`${toggle}.click()`);
    await waitFor("the setting", () => mac.system("atLogin"));
    await mac.go("Nearby");
    await mac.go("Settings");
    assert.equal(await mac.js(`${toggle}.checked`), true);
  });

  await t.test("a newer version is found and installed", async () => {
    await mac.go("Settings");
    await mac.click("Check for updates");
    await mac.sees("This is the newest version.");
    await mac.system("newer", "0.2.0");
    await mac.click("Check for updates");
    await mac.click("Update to 0.2.0");
    await waitFor("the update", async () => await mac.system("installed") === "0.2.0");
  });

  await t.test("a removed computer is told so", async () => {
    await mac.go("Account");
    await mac.click("Remove", "PC");
    await mac.click("Remove");
    await mac.sees("Removed PC.");
    await pc.go("Account");
    await pc.sees("Another device of the account removed this one.");
    await mac.go("Settings");
    await mac.sees("Received files are saved in:");
  });
});
