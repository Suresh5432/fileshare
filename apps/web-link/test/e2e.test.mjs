// Links end to end: the real server and PostgreSQL, the CLI, and real browsers.
//
//   scripts/build-web-link.sh && cargo build -p sharely -p sharely-server
//   TEST_DATABASE_URL=postgres://... node --test apps/web-link/test/e2e.test.mjs
//
// Skipped without TEST_DATABASE_URL. Uses google-chrome and firefox, or CHROME_BIN
// and FIREFOX_BIN, and WebKitGTK (see webkit.py).
import assert from "node:assert/strict";
import { execFile, spawn } from "node:child_process";
import { randomBytes, randomInt } from "node:crypto";
import { mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:net";
import { once } from "node:events";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import test from "node:test";
import { accountDevices, callWasm, newSeed, packChain } from "../src/lib/device.js";
import { hexToBytes, loadCrypto } from "../src/lib/sharely-link-core.js";
import { openChrome, openFirefox, openWebKit, waitFor } from "./browsers.mjs";
import { openMailbox } from "./mailbox.mjs";

const databaseUrl = process.env.TEST_DATABASE_URL;
const repo = fileURLToPath(new URL("../../../", import.meta.url));
const bin = join(process.env.CARGO_TARGET_DIR ?? join(repo, "target"), "debug");
const run = promisify(execFile);

const newUsername = () => `user-${randomBytes(6).toString("hex")}`;
const emailOf = (username) => `${username}@example.com`;
const PASSWORD = "correct horse battery";

/// Fill the fields with these ids and press the button with id `button`.
const fill = (browser, fields, button) => browser.evaluate(`(() => {
  for (const [id, value] of Object.entries(${JSON.stringify(fields)})) document.getElementById(id).value = value;
  document.getElementById("${button}").click();
})()`);
const has = (browser, selector) => browser.evaluate(
  `Boolean(document.querySelector('${selector}')?.getClientRects().length)`);
/// Press the button that reads `label`.
const press = (browser, label) => waitFor(label, () => browser.evaluate(`(() => {
  const button = [...document.querySelectorAll("button")].find((one) => one.textContent === "${label}");
  button?.click();
  return Boolean(button);
})()`));

let mailbox;
/// Type the newest code emailed to this address, once it is not `last`. Returns it.
async function enterCode(browser, form, button, to, rest = {}, last = null) {
  const code = await waitFor("the code", () => {
    const newest = mailbox.mails.findLast((mail) => mail.to === to)?.subject.slice(0, 6);
    return newest !== last && newest;
  });
  await waitFor("the code field", () => has(browser, `#${form}-code`));
  await fill(browser, { [`${form}-code`]: code, ...rest }, button);
  return code;
}

/// Make an account on the open account page.
async function createAccount(browser, username) {
  await press(browser, "Create account");
  await waitFor("the form", () => has(browser, "#create-form"));
  await fill(browser, { contact: emailOf(username), username, password: PASSWORD }, "create");
  await enterCode(browser, "create-form", "create", emailOf(username));
  await waitFor("the account", () => has(browser, "#dashboard"));
}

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
  mailbox = await openMailbox();
  const server = spawn(join(bin, "sharely-server"), [], {
    cwd: repo,
    stdio: "ignore",
    env: {
      ...process.env,
      DATABASE_URL: databaseUrl,
      LISTEN_ADDR: base.slice("http://".length),
      SHARELY_WEB_LINK_DIR: join(repo, "apps/web-link/dist"),
      SHARELY_RATE_LIMITS: "off",
      SHARELY_SMTP_URL: `smtp://127.0.0.1:${mailbox.port}`,
      SHARELY_MAIL_FROM: "Sharely <codes@example.com>",
      SHARELY_RECOVERY_KEY: "5a".repeat(32),
    },
  });
  t.after(async () => {
    server.kill("SIGTERM");
    mailbox.close();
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
        await press(browser, "Use an account from the app");
        await waitFor("the join form", () => shown("#join"));
        await fill(browser, { user }, "join");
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
        // The browser names itself.
        const [, web, print] = /name=(\S+ on \S+) fingerprint=(\S+)/.exec(approval) ?? assert.fail(approval);
        assert.equal(print, await text("#fingerprint"));
        await click("#finish");
        await status("Signed in.");

        // An account from an app can be given a password.
        if (name === "Chrome") {
          const username = newUsername();
          await fill(browser, { "login-contact": emailOf(username), "login-username": username, "login-password": PASSWORD }, "save-login");
          await enterCode(browser, "login-form", "save-login", emailOf(username));
          await waitFor("the username", () => shown("#login-name"));
        }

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
        const back = new RegExp(`share_id=([0-9a-f]{32}) from=${web} `).exec(waiting)[1];
        const output = join(work, `received from ${name}`);
        await cli("mailbox", "receive", back, "--output", output);
        assert.deepEqual(await readFile(join(output, `from ${name}.bin`)),
          Buffer.from(new Uint8Array(1024 * 1024 + 10).map((_, i) => i * 3)));

        // The friend knows this browser by its key; the browser does not know them yet.
        const { chain } = await (await fetch(`${base}/v1/accounts/${user}/chain`)).json();
        const itself = accountDevices(wasm, hexToBytes(user), packChain([]), packChain(chain))
          .find((device) => device.name === web);
        const key = Buffer.concat([itself.signing, itself.encryption]).toString("hex");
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
        assert.equal(await cli("mailbox", "inbox").then((left) => left.includes(`from=${web}`)), false,
          "a file for the friend does not go to the account's devices");

        await click(`li[data-contact="${friendUser}"] .menu-button`);
        await waitFor("the menu", () => shown(".menu.placed"));
        await click(".menu .danger");
        await waitFor("the contact to go", async () => !(await shown(`li[data-contact="${friendUser}"]`)));
      } finally {
        await browser.close();
      }
    });
  }

  await t.test("an account made in the browser outlives a lost phone, notes included", async () => {
    const device = (name) => async (...args) => (await run(join(bin, "sharely"),
      [...args, "--server", base, "--database", join(work, `${name}.sqlite`)],
      { env: { ...process.env, HOSTNAME: name } })).stdout.trim();
    const [phone, tablet, laptop] = ["phone", "tablet", "laptop"].map(device);
    const chrome = await openChrome();
    const click = (selector) => chrome.evaluate(`document.querySelector('${selector}').click()`);
    const text = (id) => chrome.evaluate(`document.getElementById("${id}").textContent`);
    const shown = (id) => chrome.evaluate(`Boolean(document.getElementById("${id}")?.getClientRects().length)`);
    const status = (expected) => waitFor(expected, async () => {
      const said = await text("status");
      if (await chrome.evaluate(`document.getElementById("status").classList.contains("error")`)) assert.fail(said);
      return said.includes(expected) && said;
    });
    try {
      await chrome.navigate(`${base}/l/dashboard`);
      await createAccount(chrome, newUsername());
      const user = /User ([0-9a-f]{64})/.exec(await text("account"))[1];
      const add = async (name, cli) => {
        const [, fingerprint, request] = /fingerprint=(.+)\n(sharely-join:\S+)/.exec(await cli("account", "join-request", "--user-id", user));
        await chrome.evaluate(`document.getElementById("approve-request").value = "${request}"`);
        await click("#check");
        await waitFor("the request to be checked", () => shown("approve-code"));
        // Approving waits for the start of the fingerprint the new device shows.
        const type = (code) => chrome.evaluate(`(() => {
          const field = document.getElementById("approve-code");
          field.value = "${code}";
          field.dispatchEvent(new Event("input", { bubbles: true }));
        })()`);
        const phase = () => chrome.evaluate(`document.querySelector(".fold").dataset.phase`);
        await type(fingerprint.startsWith("0") ? "1111-1111" : "0000-0000");
        await waitFor("the wrong code", async () => (await phase()) === "wrong");
        assert.equal(await shown("approve"), false);
        await type(fingerprint);
        await waitFor("the tick", async () => (await phase()) === "tick" && shown("approve"));
        assert.deepEqual([await text("approve-name"), await text("approve-fingerprint")], [name, fingerprint]);
        await click("#approve");
        const said = await status(`${name} was added.`);
        assert.ok(!said.includes("could not"), said);
        await cli("account", "join", "--user-id", user);
      };

      await add("phone", phone);
      const note = /[0-9a-f]{32}/.exec(await phone("docs", "new-note", "Shopping"))[0];
      await phone("docs", "write", note, "eggs");
      await phone("docs", "sync");

      // The phone is lost: remove it, then add a tablet. Only the browser is left to
      // pass on what the phone wrote.
      const id = await chrome.evaluate(`document.querySelector("#devices [data-device]").dataset.device`);
      await click("#devices button");
      await status("phone will be signed out");
      await click("#devices button");
      const removed = await status("phone was removed.");
      assert.ok(!removed.includes("could not"), removed);
      assert.equal(await chrome.evaluate(`document.querySelector('[data-device="${id}"]')`), null);
      await assert.rejects(phone("docs", "sync"));

      await add("tablet", tablet);
      await tablet("docs", "sync");
      assert.equal(await tablet("docs", "show", note), "eggs");

      // The tablet is not told about the laptop, and still sends it its next edit.
      await add("laptop", laptop);
      await tablet("docs", "write", note, "eggs and milk");
      await tablet("docs", "sync");
      await laptop("docs", "sync");
      assert.equal(await laptop("docs", "show", note), "eggs and milk");
    } finally {
      await chrome.close();
    }
  });

  await t.test("the dashboard upgrades and manages the plan on the provider's pages", async () => {
    // Stands in for a server with Stripe, whose own calls are tested against a mock
    // Stripe in crates/server/tests/payments.rs. The plan turns paid on the third
    // look after checkout, as when the webhook arrives late.
    const chrome = await openChrome({ onNewDocument: `{
      const real = window.fetch;
      const answer = (body, status = 200) =>
        new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
      const looks = () => Number(sessionStorage.looks ?? -1);
      window.fetch = async (path, options) => {
        if (path === "/billing/purchase-options") return answer({ stripe: true, play: null, storekit: null });
        if (path === "/billing/checkout-session") {
          sessionStorage.looks = 0;
          return answer({ url: "${base}/l/dashboard?billing=done" });
        }
        if (path === "/billing/portal-session") {
          return sessionStorage.byCard
            ? answer({ url: "${base}/l/dashboard" })
            : answer({ error: "no Stripe billing account" }, 404);
        }
        if (path === "/billing/entitlement" && looks() >= 0) {
          sessionStorage.looks = looks() + 1;
          return looks() < 3
            ? answer({ plan_id: "free", limits: {}, valid_until: null, valid_until_unix: null })
            : answer({ plan_id: "paid", limits: {}, valid_until: "", valid_until_unix: 1900000000 });
        }
        return real(path, options);
      };
    }` });
    const click = (id) => chrome.evaluate(`document.getElementById("${id}").click()`);
    const status = (expected) => waitFor(expected, () => chrome.evaluate(
      `document.getElementById("status").textContent.includes(${JSON.stringify(expected)})`));
    const shown = (id) => chrome.evaluate(`Boolean(document.getElementById("${id}")?.getClientRects().length)`);
    try {
      await chrome.navigate(`${base}/l/dashboard?billing=cancelled`);
      await status("The payment was cancelled.");
      assert.equal(await chrome.evaluate("location.search"), "");
      await createAccount(chrome, newUsername());
      assert.ok(await shown("upgrade") && !(await shown("manage")));

      await click("upgrade");
      await status("Your paid plan is active.");
      assert.match(await chrome.evaluate(`document.getElementById("plan").textContent`), /paid up to .*2030/);
      assert.ok(await shown("manage") && !(await shown("upgrade")));

      await click("manage");
      await status("not bought by card");
      await chrome.evaluate(`sessionStorage.byCard = "1"`);
      await click("manage");
      await status("Signed in.");
    } finally {
      await chrome.close();
    }
  });

  await t.test("the dashboard signs in, remembers its key, and makes and revokes links", async () => {
    const chrome = await openChrome();
    const text = (id) => chrome.evaluate(`document.getElementById("${id}").textContent`);
    const opened = () => waitFor("the dashboard page", () => chrome.evaluate(
      `document.readyState === "complete" && Boolean(document.getElementById("signin-form"))`));
    const username = newUsername();
    const signedIn = () => waitFor("sign-in", async () => {
      const status = await text("status");
      if (await chrome.evaluate(`document.getElementById("status").classList.contains("error")`)) assert.fail(status);
      return status === "Signed in.";
    });
    try {
      await chrome.navigate(`${base}/l/dashboard`);
      await opened();
      await createAccount(chrome, username);
      await signedIn();
      // This server has no payment provider, so it shows the plan and sells nothing.
      assert.equal(await text("plan"), "Free plan");
      assert.match(await text("usage"), /Share links: \d+ of 3/);
      assert.ok(await chrome.evaluate(`document.getElementById("upgrade").hidden && document.getElementById("manage").hidden`));
      const kept = await chrome.evaluate(`new Promise((resolve, reject) => {
        const opening = indexedDB.open("sharely-web", 1);
        opening.onerror = () => reject(opening.error);
        opening.onsuccess = () => {
          const keys = opening.result.transaction("keys").objectStore("keys");
          const [wrapping, device, vault] = ["wrapping", "device", "vault"].map((name) => keys.get(name));
          vault.onsuccess = async () => {
            opening.result.close();
            const open = ({ iv, sealed }) => crypto.subtle.decrypt({ name: "AES-GCM", iv }, wrapping.result, sealed);
            const [seed, key] = await Promise.all([open(device.result), open(vault.result)]);
            resolve({
              extractable: wrapping.result.extractable, stored: [Object.keys(device.result), Object.keys(vault.result)].join(),
              lengths: [seed.byteLength, key.byteLength],
              plain: device.result.sealed.join().includes(new Uint8Array(seed).join()),
            });
          };
        };
      })`);
      assert.deepEqual(kept, {
        extractable: false, stored: "iv,sealed,id,iv,sealed", lengths: [64, 32], plain: false,
      }, "the keys are stored encrypted");

      // After a reload the stored key signs in, with nothing pasted.
      await chrome.navigate("about:blank");
      await chrome.navigate(`${base}/l/dashboard`);
      await signedIn();

      // An upload can be paused, and cancelling it leaves no unfinished link behind.
      await chrome.evaluate(`(() => {
        const files = new DataTransfer();
        files.items.add(new File([new Uint8Array(3 * 1024 * 1024)], "cancelled.bin"));
        document.getElementById("file").files = files.files;
        new MutationObserver((_, observer) => {
          const pause = document.getElementById("transfer-pause");
          if (!pause) return;
          observer.disconnect();
          pause.click();
        }).observe(document.getElementById("dashboard"), { childList: true, subtree: true });
        document.getElementById("upload").click();
      })()`);
      await waitFor("the first part", async () => (await text("transfer-percent")) === "33%");
      await new Promise((resolve) => setTimeout(resolve, 500));
      assert.equal(await text("transfer-percent"), "33%", "a paused upload stays where it is");
      assert.equal(await text("transfer-pause"), "Resume");
      await chrome.evaluate(`document.getElementById("transfer-cancel").click()`);
      await waitFor("the upload to stop", async () => (await text("status")) === "Cancelled.");
      assert.match(await text("history-list"), /cancelled\.bin.*Cancelled/);

      // The arrow keys put contacts in another order, which outlives a refresh.
      const names = () => chrome.evaluate(
        `Array.from(document.querySelectorAll("#contacts .words"), (row) => row.textContent.trim()).join()`);
      for (const [index, name] of ["Ann", "Ben", "Cat"].entries()) {
        const code = Buffer.from(callWasm(wasm, "device_public_keys", newSeed())).toString("hex");
        await chrome.evaluate(`document.getElementById("contact-name").value = "${name}"`);
        await chrome.evaluate(`document.getElementById("contact-code").value = "${code}"`);
        await chrome.evaluate(`document.getElementById("add-contact").click()`);
        await waitFor(name, async () => (await names()).split(",")[index] === name
          && await chrome.evaluate(`!document.getElementById("add-contact").disabled`));
      }
      const press = (key) => chrome.evaluate(`(() => {
        const grip = Array.from(document.querySelectorAll("#contacts .grip")).at(-1);
        grip.focus();
        grip.dispatchEvent(new KeyboardEvent("keydown", { key: "${key}", bubbles: true }));
        return document.activeElement === grip;
      })()`);
      await press("ArrowDown");
      assert.equal(await names(), "Ann,Ben,Cat", "the last row cannot go further down");
      assert.equal(await press("ArrowUp"), true, "the moved row keeps the focus");
      assert.equal(await names(), "Ann,Cat,Ben");
      assert.equal(await chrome.evaluate(
        `Array.from(document.getElementById("send-to").options, ({ label }) => label).filter((label) => label !== "My other devices").join()`),
      "Ann,Cat,Ben");
      await chrome.evaluate(`document.getElementById("refresh").click()`);
      await waitFor("the refresh", () => chrome.evaluate(`!document.getElementById("refresh").disabled`));
      assert.equal(await names(), "Ann,Cat,Ben");

      // A favourite comes first among the people to send to, and stays one.
      const click = (selector) => chrome.evaluate(`document.querySelector('${selector}').click()`);
      const people = () => chrome.evaluate(
        `Array.from(document.getElementById("send-to").options, ({ label }) => label).filter((label) => label !== "My other devices").join()`);
      await click("#contacts li:last-child .heart");
      await waitFor("the favourite", async () => (await people()) === "Ben,Ann,Cat");
      await click("#refresh");
      await waitFor("the refresh", () => chrome.evaluate(`!document.getElementById("refresh").disabled`));
      assert.equal(await people(), "Ben,Ann,Cat");
      assert.equal(await names(), "Ann,Cat,Ben");

      // Searching narrows the contacts, and the menu acts on the one it belongs to.
      const search = (text) => chrome.evaluate(`(() => {
        const field = document.querySelector(".search input");
        field.value = "${text}";
        field.dispatchEvent(new Event("input", { bubbles: true }));
      })()`);
      await search("ca");
      await waitFor("the found contact", async () => (await names()) === "Cat");
      await click("#contacts .menu-button");
      await waitFor("the menu", () => chrome.evaluate(`Boolean(document.querySelector(".menu.placed"))`));
      await click(".menu button");
      assert.equal(await chrome.evaluate(`document.getElementById("send-to").selectedOptions[0].label`), "Cat");
      await search("");
      await waitFor("all contacts", async () => (await names()) === "Ann,Cat,Ben");

      // A link for one day and one download.
      await chrome.evaluate(`(() => {
        const days = document.getElementById("link-days");
        days.value = "1";
        days.dispatchEvent(new Event("input", { bubbles: true }));
        document.getElementById("link-once").click();
      })()`);
      assert.equal(await chrome.evaluate(`document.querySelector(".slider-bubble").textContent`), "1 day");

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
      // The link is also offered as a QR code that holds the whole of it, key included.
      assert.equal(await chrome.evaluate(`(() => {
        const qr = document.getElementById("created-qr");
        return !document.getElementById("created-tools").hidden && !qr.hidden && qr.width > 100;
      })()`), true);
      const about = await (await fetch(`${base}/v1/public/links/${new URL(created).pathname.split("/").pop()}`)).json();
      const left = new Date(about.expires_at.replace(" ", "T").replace(/([+-]\d\d)$/, "$1:00")) - Date.now();
      assert.ok(left > 23 * 3600_000 && left <= 24 * 3600_000 + 60_000, about.expires_at);
      await cli("link", "open", created, "--output", output);
      await assert.rejects(cli("link", "open", created, "--output", join(work, "again")), "one download only");
      const saved = await readFile(join(output, "from-browser.bin"));
      assert.deepEqual(saved, Buffer.from(new Uint8Array(1024 * 1024 + 10).map((_, i) => i * 7)));

      const id = new URL(created).pathname.split("/").pop();
      await waitFor("the link list", () => chrome.evaluate(
        `[...document.querySelectorAll("#links li")].some((li) => li.textContent.includes("${id}"))`));
      assert.ok(!(await text("links")).includes("pending"), "the cancelled upload was deleted");
      await chrome.evaluate(`[...document.querySelectorAll("#links li")]
        .find((li) => li.textContent.includes("${id}")).querySelector("button").click()`);
      await waitFor("the link to be revoked", () => chrome.evaluate(
        `![...document.querySelectorAll("#links li")].some((li) => li.textContent.includes("${id}"))`));

      // Letting go early changes nothing; holding on signs out.
      const device = /device ([0-9a-f]{32})/.exec(await text("account"))[1];
      const point = (type) => chrome.evaluate(`document.getElementById("forget").dispatchEvent(
        new PointerEvent("${type}", { bubbles: true, button: 0 }))`);
      await point("pointerdown");
      await new Promise((resolve) => setTimeout(resolve, 300));
      await point("pointerup");
      await new Promise((resolve) => setTimeout(resolve, 900));
      assert.equal(await chrome.evaluate(`document.getElementById("forget").hidden`), false);
      await point("pointerdown");
      await waitFor("the key to be forgotten", () => chrome.evaluate(
        `document.getElementById("forget").hidden && document.getElementById("dashboard").hidden`));
      assert.equal(await text("history-list"), "", "the names of moved files are forgotten too");
      await chrome.navigate("about:blank");
      await chrome.navigate(`${base}/l/dashboard`);
      await opened();
      await fill(chrome, { name: username, password: "wrong horse battery" }, "signin");
      await waitFor("the refusal", async () => (await text("status")) === "wrong name or password");
      await fill(chrome, { name: ` ${emailOf(username).toUpperCase()}`, password: PASSWORD }, "signin");
      await signedIn();
      assert.ok((await text("account")).endsWith(device), "the browser that signed out takes its place again");
    } finally {
      await chrome.close();
    }
  });

  await t.test("in Chrome, a file is shared without an account", async () => {
    const chrome = await openChrome();
    try {
      await chrome.navigate(`${base}/l/dashboard#send-view`);
      await waitFor("the share form", () => has(chrome, "#guest-share #upload"));
      assert.equal(await has(chrome, "#dashboard"), false);
      await chrome.evaluate(`(() => {
        const files = new DataTransfer();
        files.items.add(new File(["from a guest"], "guest.txt"));
        document.getElementById("file").files = files.files;
        document.getElementById("upload").click();
      })()`);
      await waitFor("the link", () => has(chrome, "#created"));
      const link = await chrome.evaluate(`document.getElementById("created").textContent`);
      const output = join(work, "guest");
      await run(join(bin, "sharely"), ["link", "open", link, "--output", output, "--server", base,
        "--database", join(work, "guest.sqlite")]);
      assert.equal(await readFile(join(output, "guest.txt"), "utf8"), "from a guest");
      const about = `${base}/v1/public/links/${new URL(link).pathname.split("/").pop()}`;
      assert.equal((await fetch(about)).status, 200);
      await chrome.evaluate(`document.getElementById("delete-link").click()`);
      await waitFor("the link to go", async () => (await fetch(about)).status === 404);
    } finally {
      await chrome.close();
    }
  });

  await t.test("in Chrome, a password opens the account elsewhere, and outlives the browser it was made in", async () => {
    const username = newUsername();
    const windows = [];
    const open = async () => {
      const chrome = await openChrome();
      windows.push(chrome);
      await chrome.navigate(`${base}/l/dashboard`);
      await waitFor("the sign-in form", () => has(chrome, "#signin-form"));
      return chrome;
    };
    const signIn = async (chrome, password, name = username) => {
      await fill(chrome, { name, password }, "signin");
      await waitFor("the account", () => has(chrome, "#dashboard"));
    };
    const says = (chrome, words) => waitFor(words, () => chrome.evaluate(
      `document.getElementById("status").textContent.includes(${JSON.stringify(words)})`));
    const names = async (chrome) => {
      await chrome.evaluate(`document.getElementById("refresh").click()`);
      await waitFor("the refresh", () => chrome.evaluate(`!document.getElementById("refresh").disabled`));
      return chrome.evaluate(`[...document.querySelectorAll("#devices .words")].map((one) => one.textContent.trim()).sort().join()`);
    };
    /// Press a "hold" button twice, as a keyboard does.
    const confirm = async (chrome, selector) => {
      for (let time = 0; time < 2; time += 1) {
        await chrome.evaluate(`document.querySelector('${selector}').click()`);
        await new Promise((resolve) => setTimeout(resolve, 100));
      }
    };
    try {
      const first = await open();
      await createAccount(first, username);
      const second = await open();
      await signIn(second, PASSWORD);
      assert.equal(await names(second), "Chrome on Linux,Chrome on Linux 2 (this browser)");

      // Signing out leaves the account.
      await confirm(second, "#forget");
      await says(second, "Signed out.");
      assert.equal(await names(first), "Chrome on Linux (this browser)");
      await signIn(second, PASSWORD);

      // The first browser is lost. Its key was behind the password, which still works.
      await confirm(second, "#devices button");
      await says(second, "Chrome on Linux was removed.");
      const third = await open();
      await signIn(third, PASSWORD);

      // The free plan has five places. A sixth browser can take one of them.
      for (const place of [3, 4, 5]) {
        const next = await open();
        await signIn(next, PASSWORD);
        if (place === 5) assert.equal((await names(next)).split(",").length, 5);
      }
      const late = await open();
      await fill(late, { name: username, password: PASSWORD }, "signin");
      await waitFor("the choice of devices", () => has(late, "#full button"));
      await confirm(late, "#full li button");
      await waitFor("the account", () => has(late, "#dashboard"));
      assert.equal((await names(late)).split(",").length, 5);

      // A forgotten password: an emailed code sets another.
      await confirm(late, "#forget");
      await says(late, "Signed out.");
      await press(late, "Forgot your password?");
      await waitFor("the form", () => has(late, "#reset-form"));
      const last = mailbox.mails.findLast((mail) => mail.to === emailOf(username)).subject.slice(0, 6);
      await fill(late, { name: username }, "reset");
      await enterCode(late, "reset-form", "reset", emailOf(username), { password: "another fine password" }, last);
      await waitFor("the account", () => has(late, "#dashboard"));
      await confirm(late, "#forget");
      await says(late, "Signed out.");
      await fill(late, { name: username, password: PASSWORD }, "signin");
      await says(late, "wrong name or password");
      await signIn(late, "another fine password");

      // It can also be changed from inside.
      await late.evaluate(`document.getElementById("change-password").click()`);
      await waitFor("the form", () => has(late, "#login-form"));
      await fill(late, { "login-password": "a third good password" }, "save-login");
      await says(late, "Your password was changed.");
      // To a new email address, which has to be confirmed, and then to a phone number.
      const moved = `new-${emailOf(username)}`;
      await waitFor("the buttons", () => has(late, "#change-contact"));
      await late.evaluate(`document.getElementById("change-contact").click()`);
      await waitFor("the form", () => has(late, "#contact-form"));
      await fill(late, { "login-contact": moved }, "save-contact");
      await enterCode(late, "contact-form", "save-contact", moved);
      await waitFor("the new address", () => late.evaluate(`document.getElementById("login-name").textContent.includes("${moved}")`));
      const phone = `+91 98${String(randomInt(1e8)).padStart(8, "0")}`;
      await waitFor("the buttons", () => has(late, "#change-contact"));
      await late.evaluate(`document.getElementById("change-contact").click()`);
      await waitFor("the form", () => has(late, "#contact-form"));
      await fill(late, { "login-contact": phone }, "save-contact");
      await waitFor("the number", () => late.evaluate(`document.getElementById("login-name").textContent.includes("+91")`));
      await confirm(late, "#forget");
      await says(late, "Signed out.");
      await signIn(late, "a third good password", phone.replace(" ", "-"));
    } finally {
      await Promise.all(windows.map((chrome) => chrome.close()));
    }
  });
});
