// People and groups end to end: the real server and PostgreSQL, and three browsers.
// Needs what nearby.test.mjs needs. Skipped without TEST_DATABASE_URL.
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { readFile, readdir } from "node:fs/promises";
import { join } from "node:path";
import test from "node:test";
import { openChrome, waitFor } from "./browsers.mjs";
import { fill, signUp, startServer } from "./server.mjs";

const skip = !process.env.TEST_DATABASE_URL && "TEST_DATABASE_URL is not set";
const row = (list, text) => `[...document.querySelectorAll("#${list} li")].find((one) => one.textContent.includes(${JSON.stringify(text)}))`;
/// The page looks for news every 15 seconds, and when it comes into view: this is quicker.
const LOOK = `document.dispatchEvent(new Event("visibilitychange"))`;
const see = (browser, list, text, there = true, look = LOOK) => waitFor(`${text} ${there ? "in" : "gone from"} ${list}`, () =>
  browser.evaluate(`${look}, Boolean(${row(list, text)}) === ${there}`), 40);
const press = (browser, list, text, button) => waitFor(`${button} for ${text}`, () => browser.evaluate(`(() => {
  ${LOOK};
  const button = ${row(list, text)}?.querySelector(${JSON.stringify(button)});
  if (!button || button.disabled) return false;
  button.click();
  return true;
})()`), 40);
const choose = async (browser, list, text, label) => {
  await press(browser, list, text, ".menu-button");
  await waitFor(label, () => browser.evaluate(`(() => {
    const item = [...document.querySelectorAll(".menu.placed button")].find((one) => one.textContent === ${JSON.stringify(label)});
    item?.click();
    return Boolean(item);
  })()`));
};
/// Send a small file to whoever the list of recipients calls `label`.
async function send(browser, label, name, text) {
  await waitFor(`${label} among the recipients`, () => browser.evaluate(`(() => {
    const select = document.getElementById("send-to");
    const option = [...select.options].find((one) => one.textContent === ${JSON.stringify(label)});
    if (!option) return false;
    select.value = option.value;
    const files = new DataTransfer();
    files.items.add(new File([${JSON.stringify(text)}], ${JSON.stringify(name)}));
    document.getElementById("file").files = files.files;
    document.getElementById("send").click();
    return true;
  })()`), 40);
  await waitFor(`${name} to be sent`, () => browser.evaluate(
    `document.body.textContent.includes(${JSON.stringify(`Sent ${name} to `)})`), 40);
}
const saved = (browser, name, text) => waitFor(name, async () =>
  (await readdir(browser.downloads)).includes(name) && (await readFile(join(browser.downloads, name), "utf8")) === text, 40);

test("people and groups", { skip }, async (t) => {
  const base = await startServer(t);
  const browsers = await Promise.all([1, 2, 3].map(() => openChrome({ onNewDocument: "delete window.showSaveFilePicker" })));
  t.after(() => Promise.all(browsers.map((browser) => browser.close())));
  const [ann, ben, cat] = browsers;
  const names = ["ann", "ben", "cat"].map((name) => `${name}-${randomBytes(5).toString("hex")}`);
  const [annName, benName, catName] = names;
  await Promise.all(browsers.map((browser, index) => signUp(browser, base, names[index])));

  await t.test("a request has to be accepted, then files go both ways", async () => {
    await fill(ann, { person: benName }, "ask");
    await see(ann, "requests", "has not accepted yet");
    // Ben's page notices by itself.
    await see(ben, "requests", `${annName}wants to be your friend`, true, "0");
    assert.equal(await ann.evaluate(`${row("contacts", benName)} === undefined`), true);
    await press(ben, "requests", annName, ".accept");
    await see(ben, "contacts", annName);
    await see(ann, "contacts", benName);

    await send(ann, benName, "hello.txt", "from ann");
    await see(ben, "inbox", "hello.txt");
    await see(ben, "inbox", `From ${annName}`);
    await press(ben, "inbox", "hello.txt", ".save");
    await saved(ben, "hello.txt", "from ann");
    await send(ben, annName, "no-thanks.txt", "from ben");
    await press(ann, "inbox", "no-thanks.txt", ".decline");
    await see(ann, "inbox", "no-thanks.txt", false);
    assert.ok(!(await readdir(ann.downloads)).includes("no-thanks.txt"));
  });

  await t.test("files are saved without asking once that is switched on", async () => {
    // Even where the browser has a save dialog, a file that was accepted needs none.
    await ann.evaluate(`window.showSaveFilePicker = () => { throw new Error("asked"); }, document.getElementById("autosave").click()`);
    await send(ben, annName, "by-itself.txt", "no click");
    await ann.evaluate(LOOK);
    await saved(ann, "by-itself.txt", "no click");
    await see(ann, "inbox", "in your downloads");
    await press(ann, "inbox", "by-itself.txt", ".done");
    await see(ann, "inbox", "by-itself.txt", false);
    await ann.evaluate(`document.getElementById("autosave").click()`);
    await send(ben, annName, "asks-again.txt", "wait");
    await see(ann, "inbox", "asks-again.txt");
    assert.ok(!(await readdir(ann.downloads)).includes("asks-again.txt"));
    await press(ann, "inbox", "asks-again.txt", ".decline");
  });

  await t.test("a group's file reaches everyone who joined", async () => {
    await fill(ann, { person: `${catName}@example.com` }, "ask");
    await press(cat, "requests", annName, ".accept");
    await see(ann, "contacts", catName);
    await waitFor("both to be offered", () => ann.evaluate(`${LOOK}, document.querySelectorAll("#group-form .choice").length === 2`));
    await ann.evaluate(`document.querySelectorAll("#group-form .choice").forEach((chip) => chip.click())`);
    await fill(ann, { "group-name": "Trip" }, "create-group");
    await press(ben, "groups", "Trip", ".accept");
    await press(cat, "groups", "Trip", ".accept");
    await waitFor("both to have joined", () => ann.evaluate(`${LOOK}, Boolean(${row("groups", "Trip")}) && !${row("groups", "Trip")}.textContent.includes("has not joined yet")`), 40);

    // Ben and Cat know each other only from the group.
    await waitFor("Cat in Ben's group", () => ben.evaluate(`${LOOK}, ${row("groups", "Trip")}?.textContent.includes("${catName}") && !${row("groups", "Trip")}.textContent.includes("has not joined yet")`), 40);
    assert.equal(await ben.evaluate(`${row("contacts", catName)} === undefined`), true);
    await send(ben, "Trip (group)", "plan.txt", "everyone");
    for (const browser of [ann, cat]) {
      await see(browser, "inbox", `From ${benName}`);
      await press(browser, "inbox", "plan.txt", ".save");
      await saved(browser, "plan.txt", "everyone");
    }
  });

  await t.test("who leaves a group, or is removed, is out", async () => {
    // The owner takes Cat out and adds them again, with buttons in the group itself.
    const member = (name) => `document.querySelector('[data-member="${name}"]')`;
    await ann.evaluate(`${member(catName)}.querySelector("button").click()`);
    await waitFor("the question", () => ann.evaluate(`${member(catName)}.querySelector("button").textContent === "Press again"`));
    await ann.evaluate(`${member(catName)}.querySelector("button").click()`);
    await waitFor("Cat to be out", () => ann.evaluate(`!${member(catName)}`), 40);
    await see(cat, "groups", "Trip", false);
    await press(ann, "groups", "Trip", ".add-members");
    await press(ann, "groups", "Trip", ".choice");
    await press(cat, "groups", "Trip", ".accept");
    await waitFor("Cat to be back", () => cat.evaluate(`Boolean(${row("groups", "Trip")}?.querySelector(".send-group"))`), 40);

    await choose(cat, "groups", "Trip", "Leave the group");
    await see(cat, "groups", "Trip", false);
    await waitFor("Cat to be gone", () => ann.evaluate(`${LOOK}, !${member(catName)}`), 40);
    await send(ann, "Trip (group)", "later.txt", "without cat");
    await see(ben, "inbox", "later.txt");
    await cat.evaluate(`document.getElementById("refresh").click()`);
    await waitFor("the check", () => cat.evaluate(`!document.getElementById("refresh").disabled`));
    assert.equal(await cat.evaluate(`${row("inbox", "later.txt")} === undefined`), true);
    await choose(ann, "groups", "Trip", "Delete the group");
    await see(ben, "groups", "Trip", false);
    await press(ann, "contacts", benName, ".remove");
    await waitFor("the question", () => ann.evaluate(`${row("contacts", benName)}.querySelector(".remove").textContent === "Press again"`));
    await press(ann, "contacts", benName, ".remove");
    await see(ann, "contacts", benName, false);
    await see(ben, "contacts", annName, false);
  });

  await t.test("people who met nearby become friends with a press each", async () => {
    // Ann and Ben are no friends any more.
    await Promise.all([ann, ben].map((browser) => browser.navigate(`${base}/l/nearby`)));
    const here = (browser, name, text) => waitFor(`${name}: ${text}`, () => browser.evaluate(
      `Boolean(${row("nearby-list", name)}?.textContent.includes(${JSON.stringify(text)}))`), 40);
    await here(ann, benName, "Not your friend yet · Chrome on Linux");
    await here(ben, annName, "Not your friend yet");
    await ann.evaluate(`(() => {
      const files = new DataTransfer();
      files.items.add(new File(["met"], "met.txt"));
      const input = document.getElementById("file");
      input.files = files.files;
      input.dispatchEvent(new Event("change", { bubbles: true }));
    })()`);
    await press(ann, "nearby-list", benName, ".send-nearby");
    await press(ben, "offers", "met.txt", ".accept");
    await saved(ben, "met.txt", "met");
    // Both are asked, and the one who presses second accepts.
    await see(ben, "met", annName);
    await press(ann, "met", benName, ".befriend");
    await see(ann, "met", "Friend request sent");
    await see(ben, "met", "wants to be your friend");
    await press(ben, "met", annName, ".befriend");
    await here(ben, annName, "Friend · Chrome on Linux");
    await here(ann, benName, "Friend · Chrome on Linux");
    await waitFor("nothing left to ask", () => ann.evaluate(`!document.getElementById("met")`));
  });

  await t.test("friends chat, and files go along", async () => {
    await Promise.all([ann, ben, cat].map((browser) => browser.navigate("about:blank")));
    await Promise.all([ann, ben, cat].map((browser) => browser.navigate(`${base}/l/dashboard#people`)));
    const said = (browser, text) => waitFor(`${text} in the chat`, () => browser.evaluate(
      `document.getElementById("messages")?.textContent.includes(${JSON.stringify(text)})`), 40);
    const write = (browser, text) => browser.evaluate(`(() => {
      const field = document.getElementById("chat-text");
      field.value = ${JSON.stringify(text)};
      field.dispatchEvent(new Event("input", { bubbles: true }));
      field.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
    })()`);
    await press(ann, "contacts", benName, ".chat-with");
    await waitFor("the chat", () => ann.evaluate(`Boolean(document.getElementById("chat-text"))`));
    await write(ann, "Lunch at <b>noon</b>?");
    await said(ann, "Lunch at <b>noon</b>?");
    // Ben hears of it, on the friend's row and under the bell.
    await waitFor("one unread", () => ben.evaluate(`${row("contacts", annName)}?.querySelector(".count")?.textContent === "1"`), 40);
    await ben.evaluate(`document.getElementById("notifications-button").click()`);
    await see(ben, "notification-list", `${annName}: Lunch at`);
    assert.equal(await ben.evaluate(`document.getElementById("notification-list").textContent.includes("Signed in")`), false);
    await press(ben, "contacts", annName, ".chat-with");
    await said(ben, "Lunch at <b>noon</b>?");
    await waitFor("nothing unread", () => ben.evaluate(`!document.querySelector("#contacts .count, .tabs .count")`), 40);
    await write(ben, "Yes! 🎉");
    await said(ann, "Yes! 🎉");
    // Both have the chat open, so they are connected, and need no server to go on.
    const way = (browser, words) => waitFor(words, () => browser.evaluate(`document.getElementById("chat-way").textContent.includes("${words}")`), 60);
    await Promise.all([way(ann, "Connected directly"), way(ben, "Connected directly")]);
    const offline = (browser) => browser.evaluate(`window.online = window.fetch, window.fetch = () => Promise.reject(new TypeError("offline")), 0`);
    await Promise.all([offline(ann), offline(ben)]);
    await write(ann, "No internet here");
    await said(ben, "No internet here");
    await write(ben, "Still works");
    await said(ann, "Still works");
    await Promise.all([ann, ben].map((browser) => browser.evaluate(`window.fetch = window.online, 0`)));
    const stored = (browser) => waitFor("the messages to be stored", () => browser.evaluate(
      `Object.keys(localStorage).every((name) => !name.startsWith("sharely-outbox"))`), 60);
    await Promise.all([stored(ann), stored(ben)]);
    const times = (browser, text) => browser.evaluate(`document.getElementById("messages").textContent.split(${JSON.stringify(text)}).length - 1`);
    await waitFor("one copy each", async () => await times(ann, "No internet here") === 1 && await times(ben, "No internet here") === 1);
    // A file from inside the chat, accepted there.
    await ann.evaluate(`(() => {
      const files = new DataTransfer();
      files.items.add(new File(["the menu"], "menu.txt"));
      const input = document.getElementById("chat-file");
      input.files = files.files;
      input.dispatchEvent(new Event("change", { bubbles: true }));
    })()`);
    await waitFor("the file to be sent", () => ann.evaluate(`(() => {
      const button = document.getElementById("chat-send");
      if (document.getElementById("messages").textContent.includes("menu.txt")) return true;
      if (!button.disabled) button.click();
      return false;
    })()`), 40);
    await waitFor("the file in Ben's chat", () => ben.evaluate(`(() => {
      const button = document.querySelector("#messages .save");
      button?.click();
      return Boolean(button);
    })()`), 40);
    await saved(ben, "menu.txt", "the menu");
    // The system's notifications, once they are switched on and the page is not in front.
    await ben.evaluate(`(() => {
      document.getElementById("chat-close").click();
      Notification.requestPermission = async () => "granted";
      Object.defineProperty(Notification, "permission", { get: () => "granted" });
      ServiceWorkerRegistration.prototype.showNotification = async (title, { body }) => { window.told = title + ": " + body; };
      document.hasFocus = () => false;
      if (!document.getElementById("notifications")) document.getElementById("notifications-button").click();
    })()`);
    await waitFor("the switch", () => ben.evaluate(`(() => {
      const box = document.getElementById("system-notifications");
      if (box && !box.checked) box.click();
      return localStorage.getItem("sharely-notify") === "yes";
    })()`));
    await way(ann, "Over the internet");
    await write(ann, "Did you see this?");
    await waitFor("the notification", () => ben.evaluate(`window.told === ${JSON.stringify(`Sharely: ${annName}: Did you see this?`)}`), 60);
    // The conversation is there after a reload.
    await ann.navigate("about:blank");
    await ann.navigate(`${base}/l/dashboard#people`);
    await press(ann, "contacts", benName, ".chat-with");
    await said(ann, "Yes! 🎉");
    await said(ann, "menu.txt");
    // A group's chat reaches everyone in it, also those who are not friends.
    await ann.evaluate(`document.querySelectorAll("#group-form .choice").forEach((chip) => chip.click())`);
    await fill(ann, { "group-name": "Choir" }, "create-group");
    await press(ben, "groups", "Choir", ".accept");
    await press(cat, "groups", "Choir", ".accept");
    await waitFor("both to have joined", () => ann.evaluate(`${LOOK}, ${row("groups", "Choir")}?.textContent.includes("has not joined yet") === false`), 40);
    await press(ben, "groups", "Choir", ".chat-with");
    await press(cat, "groups", "Choir", ".chat-with");
    await waitFor("Ben's group chat", () => ben.evaluate(`document.querySelector(".chat-head h2")?.textContent === "Choir"`));
    await write(ben, "Rehearsal at six");
    await said(cat, "Rehearsal at six");
    assert.ok((await cat.evaluate(`document.getElementById("messages").textContent`)).includes(benName));
  });

  await t.test("people near each other see one another on Send and Receive, and everyone is offered a file", async () => {
    await Promise.all([ann, ben, cat].map((browser) => browser.navigate("about:blank")));
    await ann.navigate(`${base}/l/dashboard#receive`);
    await waitFor("the code", () => ann.evaluate(`document.getElementById("receive-qr")?.width > 100 && !document.getElementById("receive-qr").hidden`), 40);
    await waitFor("Nearby to be on", () => ann.evaluate(`document.getElementById("receive-status").textContent.includes("see you as ${annName}")`), 40);
    const visible = (id) => ann.evaluate(`Boolean(document.getElementById("${id}")?.getClientRects().length)`);
    assert.deepEqual([await visible("file"), await visible("links")], [false, false], "nothing about sending");
    // Someone without an account scans the code.
    const code = await ann.evaluate(`document.querySelector(".scan").dataset.room`);
    const guest = await openChrome({ onNewDocument: "delete window.showSaveFilePicker" });
    try {
      await guest.navigate(`${base}/l/nearby#${code}`);
      const listed = (there) => waitFor(`Ann ${there ? "to be" : "not to be"} listed`, () => guest.evaluate(
        `Boolean(${row("nearby-list", annName)}) === ${there}`), 40);
      await listed(true);
      await guest.evaluate(`(() => {
        const files = new DataTransfer();
        files.items.add(new File(["scanned"], "scanned.txt"));
        const input = document.getElementById("file");
        input.files = files.files;
        input.dispatchEvent(new Event("change", { bubbles: true }));
      })()`);
      await press(guest, "nearby-list", annName, ".send-nearby");
      await see(ann, "offers", "scanned.txt");
      // An offer outlives a look at another screen.
      await ann.evaluate(`location.hash = "home"`);
      await new Promise((resolve) => setTimeout(resolve, 1500));
      await press(ann, "offers", "scanned.txt", ".accept");
      await saved(ann, "scanned.txt", "scanned");
      await listed(false);
      await ann.evaluate(`location.hash = "receive"`);
      await listed(true);
      await ann.evaluate(`document.getElementById("receive-nearby").click()`);
      await listed(false);
      await ann.evaluate(`document.getElementById("receive-nearby").click()`);
    } finally {
      await guest.close();
    }

    // Ben and Cat are on the radar beside Ann's, and one Send reaches both.
    await Promise.all([ben.navigate(`${base}/l/dashboard#receive`), cat.navigate(`${base}/l/dashboard#receive`)]);
    await ann.evaluate(`location.hash = "send-view"`);
    const near = (browser, screen, name) => waitFor(`${name} on the radar`, () => browser.evaluate(
      `Boolean(document.querySelector('#${screen}-radar [data-peer="${name}"]'))`), 40);
    await near(ann, "send", benName);
    await near(ann, "send", catName);
    await near(ben, "receive", annName);
    assert.equal(await ann.evaluate(`document.getElementById("send-to").selectedOptions[0].label`), "Everyone nearby");
    const offer = (name, text) => ann.evaluate(`(() => {
      const files = new DataTransfer();
      files.items.add(new File([${JSON.stringify(text)}], ${JSON.stringify(name)}));
      document.getElementById("file").files = files.files;
      document.getElementById("send").click();
    })()`);
    await offer("for-all.txt", "hello all");
    await press(ben, "offers", "for-all.txt", ".accept");
    await press(cat, "offers", "for-all.txt", ".accept");
    await Promise.all([saved(ben, "for-all.txt", "hello all"), saved(cat, "for-all.txt", "hello all")]);
    await waitFor("both transfers to end", () => ann.evaluate(`${JSON.stringify([benName, catName])}.every((name) => document.querySelector('#send-radar [data-peer="' + name + '"]:not(.asking)'))`), 40);
    // Pressing one on the radar sends to them alone.
    await ann.evaluate(`document.querySelector('#send-radar [data-peer="${benName}"]').click()`);
    await waitFor("Ben to be chosen", () => ann.evaluate(`document.getElementById("send-to").selectedOptions[0].label === "${benName} (nearby)"`));
    await offer("for-ben.txt", "only you");
    await see(ben, "offers", "for-ben.txt");
    assert.equal(await cat.evaluate(`Boolean(${row("offers", "for-ben.txt")})`), false);
    await press(ben, "offers", "for-ben.txt", ".accept");
    await saved(ben, "for-ben.txt", "only you");
    // Once Ben is gone the file must not go to everyone instead.
    await ben.evaluate(`location.hash = "home"`);
    await waitFor("no choice", () => ann.evaluate(`document.getElementById("send-to").selectedOptions[0].label === "Choose who gets it"`), 40);
  });
});
