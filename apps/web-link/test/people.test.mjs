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
/// Open a chat from the list, by its name.
const openChat = (browser, name) => waitFor(`the chat ${name}`, () => browser.evaluate(`(() => {
  ${LOOK};
  if (document.querySelector(".chat-head h2")?.textContent === ${JSON.stringify(name)}) return true;
  if (!location.hash.startsWith("#people")) location.hash = "people";
  ${row("chats", name)}?.querySelector("a").click();
  return false;
})()`), 40);
/// The same, and what is known about it.
const openInfo = async (browser, name) => {
  await openChat(browser, name);
  await browser.evaluate(`document.getElementById("chat-about") || document.getElementById("chat-info").click(), 0`);
  await waitFor("the info", () => browser.evaluate(`Boolean(document.getElementById("chat-about"))`));
};
/// Press a button that asks to be pressed again.
const twice = async (browser, find) => {
  await browser.evaluate(`${find}.click()`);
  await waitFor("the question", () => browser.evaluate(`${find}?.textContent === "Press again"`));
  await browser.evaluate(`${find}.click()`);
};
/// Start a group with every friend.
const startGroup = async (browser, name, friends) => {
  await browser.evaluate(`document.getElementById("new-group").click()`);
  await waitFor("the friends to choose from", () => browser.evaluate(`${LOOK}, document.querySelectorAll("#group-people .choice").length === ${friends}`), 40);
  await browser.evaluate(`document.querySelectorAll("#group-people .choice").forEach((one) => one.click())`);
  await waitFor("the next step", () => browser.evaluate(`Boolean(document.getElementById("group-next"))`));
  await browser.evaluate(`document.getElementById("group-next").click()`);
  await fill(browser, { "group-name": name }, "create-group");
  await waitFor("the new group's chat", () => browser.evaluate(`location.hash.startsWith("#people/group:") && document.querySelector(".chat-head h2")?.textContent === ${JSON.stringify(name)}`), 40);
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
    assert.equal(await ann.evaluate(`${row("chats", benName)} === undefined`), true);
    await press(ben, "requests", annName, ".accept");
    await see(ben, "chats", annName);
    await see(ann, "chats", benName);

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
    await see(ann, "chats", catName);
    await startGroup(ann, "Trip", 2);
    await press(ben, "requests", "Trip", ".accept");
    await press(cat, "requests", "Trip", ".accept");
    const about = () => `document.getElementById("chat-about")?.textContent`;
    await openInfo(ann, "Trip");
    await waitFor("both to have joined", () => ann.evaluate(`${LOOK}, !${about()}.includes("has not joined yet")`), 40);

    // Ben and Cat know each other only from the group.
    await openInfo(ben, "Trip");
    await waitFor("Cat in Ben's group", () => ben.evaluate(`${LOOK}, ${about()}.includes("${catName}") && !${about()}.includes("has not joined yet")`), 40);
    assert.equal(await ben.evaluate(`${row("chats", catName)} === undefined`), true);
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
    await openInfo(ann, "Trip");
    await twice(ann, `${member(catName)}?.querySelector(".remove-member")`);
    await waitFor("Cat to be out", () => ann.evaluate(`!${member(catName)}`), 40);
    await see(cat, "chats", "Trip", false);
    const inInfo = (selector) => waitFor(selector, () => ann.evaluate(`(() => {
      const button = document.querySelector("#chat-about ${selector}");
      button?.click();
      return Boolean(button);
    })()`));
    await inInfo(".add-members");
    await inInfo(".choice");
    await press(cat, "requests", "Trip", ".accept");
    await openInfo(cat, "Trip");
    await twice(cat, `document.querySelector("#chat-about .leave-group")`);
    await see(cat, "chats", "Trip", false);
    await waitFor("Cat to be gone", () => ann.evaluate(`${LOOK}, !${member(catName)}`), 40);
    await send(ann, "Trip (group)", "later.txt", "without cat");
    await see(ben, "inbox", "later.txt");
    await cat.evaluate(`document.getElementById("refresh").click()`);
    await waitFor("the check", () => cat.evaluate(`!document.getElementById("refresh").disabled`));
    assert.equal(await cat.evaluate(`${row("inbox", "later.txt")} === undefined`), true);
    await openInfo(ann, "Trip");
    await twice(ann, `document.querySelector("#chat-about .delete-group")`);
    await see(ben, "chats", "Trip", false);
    await openInfo(ann, benName);
    await twice(ann, `document.querySelector("#chat-about .remove")`);
    await see(ann, "chats", benName, false);
    await see(ben, "chats", annName, false);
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
    await openChat(ann, benName);
    await write(ann, "Lunch at <b>noon</b>?");
    await said(ann, "Lunch at <b>noon</b>?");
    // Ben hears of it, in the list of chats and under the bell.
    await waitFor("one unread", () => ben.evaluate(`${row("chats", annName)}?.querySelector(".count")?.textContent === "1"`), 40);
    await see(ben, "chats", "Lunch at <b>noon</b>?");
    await ben.evaluate(`document.getElementById("notifications-button").click()`);
    await see(ben, "notification-list", "Lunch at");
    assert.equal(await ben.evaluate(`document.getElementById("notification-list").textContent.includes("Signed in")`), false);
    // Its card leads to the chat.
    await ben.evaluate(`location.hash = "home"`);
    await ben.evaluate(`document.querySelector("#notification-list .note-open").click()`);
    await waitFor("the chat it is about", () => ben.evaluate(`location.hash.startsWith("#people/") && !document.getElementById("notifications")`));
    await said(ben, "Lunch at <b>noon</b>?");
    await waitFor("nothing unread", () => ben.evaluate(`!document.querySelector("#chats .count, .tabs .count")`), 40);
    await write(ben, "Yes! 🎉");
    await said(ann, "Yes! 🎉");
    // One tick once it is sent, two once the other person has seen it, unless they hide that.
    const mark = (browser, text, label) => waitFor(`${text}: ${label}`, () => browser.evaluate(`[...document.querySelectorAll("#messages .message")]
      .some((one) => one.textContent.includes(${JSON.stringify(text)}) && one.querySelector('.message-at [aria-label="${label}"]'))`), 60);
    await mark(ann, "Lunch at", "Seen");
    const shows = (on) => waitFor(`seen ${on}`, () => ben.evaluate(`(() => {
      const box = document.getElementById("show-seen");
      if (!box.disabled && box.checked !== ${on}) box.click();
      return !box.disabled && box.checked === ${on};
    })()`), 40);
    await shows(false);
    await mark(ann, "Lunch at", "Sent");
    await shows(true);
    await mark(ann, "Lunch at", "Seen");
    // Emoji go where the cursor is; a sticker is sent as it is pressed.
    const pick = (browser, tab, button) => browser.evaluate(`(async () => {
      const next = () => new Promise((done) => setTimeout(done, 100));
      if (!document.getElementById("chat-picker")) document.getElementById("chat-pick").click();
      await next();
      [...document.querySelectorAll("#chat-picker .segmented button")].find((one) => one.textContent === "${tab}").click();
      await next();
      [...document.querySelectorAll("#chat-picker .picker-list button")].find((one) => ${button}).click();
      await next();
    })()`);
    await ann.evaluate(`(() => {
      const field = document.getElementById("chat-text");
      field.value = "Pizza!";
      field.setSelectionRange(5, 5);
    })()`);
    await pick(ann, "Emoji", `one.textContent === "🍕"`);
    assert.equal(await ann.evaluate(`document.getElementById("chat-text").value`), "Pizza🍕!");
    await ann.evaluate(`document.getElementById("chat-send").click()`);
    await said(ben, "Pizza🍕!");
    await pick(ann, "Stickers", `one.dataset.sticker === "haha"`);
    assert.equal(await ann.evaluate(`Boolean(document.getElementById("chat-picker"))`), false);
    for (const browser of [ann, ben]) {
      await waitFor("the sticker", () => browser.evaluate(`document.querySelector("#messages .sticker")?.getAttribute("aria-label").startsWith("Sticker: Haha")`), 40);
    }
    await see(ben, "chats", "Sticker: Haha");
    // The picker does not cover what was said last.
    await ann.evaluate(`document.getElementById("chat-pick").click()`);
    await waitFor("the newest message in view", () => ann.evaluate(`(() => {
      const box = document.getElementById("messages");
      return Boolean(document.getElementById("chat-picker")) && box.scrollHeight - box.scrollTop - box.clientHeight < 2;
    })()`));
    await ann.evaluate(`document.getElementById("chat-pick").click()`);
    // Both have the chat open, so they are connected, and need no server to go on.
    const way = (browser, direct) => waitFor(`direct: ${direct}`, () => browser.evaluate(`document.getElementById("chat-state").dataset.direct === "${direct}"`), 60);
    const state = (browser, words) => waitFor(words, () => browser.evaluate(`document.getElementById("chat-state").textContent.startsWith("${words}")`), 60);
    await Promise.all([way(ann, true), way(ben, true)]);
    await Promise.all([state(ann, "Online"), state(ben, "Online")]);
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
    // The system's notifications are on once the browser allows them, while the page is
    // not in front.
    await ben.evaluate(`(() => {
      document.getElementById("chat-close").click();
      Notification.requestPermission = async () => "granted";
      Object.defineProperty(Notification, "permission", { get: () => "granted" });
      ServiceWorkerRegistration.prototype.showNotification = async (title, { body, data }) => { window.told = title + ": " + body; window.leads = data.to; };
      document.hasFocus = () => false;
    })()`);
    await way(ann, false);
    // Away once the page is not on the screen, as in another tab.
    const hide = (hidden) => ben.evaluate(`(() => {
      Object.defineProperty(document, "hidden", { configurable: true, get: () => ${hidden} });
      document.dispatchEvent(new Event("visibilitychange"));
    })()`);
    await state(ann, "Online");
    await hide(true);
    await state(ann, "Last online today at ");
    await hide(false);
    await state(ann, "Online");
    await write(ann, "Did you see this?");
    await waitFor("the notification", () => ben.evaluate(`window.told === ${JSON.stringify(`${annName}: Did you see this?`)}`), 60);
    assert.equal(await ben.evaluate(`window.leads`), `people/${await ben.evaluate(`${row("chats", annName)}.dataset.chat`)}`);
    // Messages can be switched off in the settings, and are then only under the bell.
    const messages = (on) => waitFor(`messages ${on ? "on" : "off"}`, () => ben.evaluate(`(() => {
      const box = document.getElementById("notify-messages");
      if (box.checked !== ${on}) box.click();
      return box.checked === ${on} && (localStorage.getItem("sharely-notify-messages") ?? "yes") === "${on ? "yes" : "no"}";
    })()`));
    await messages(false);
    await write(ann, "A quiet one");
    await see(ben, "chats", "A quiet one");
    await waitFor("it under the bell", () => ben.evaluate(`document.getElementById("status").textContent.includes("A quiet one")`));
    assert.deepEqual(await ben.evaluate(`[window.told.includes("quiet"), document.getElementById("toasts").textContent.includes("quiet")]`), [false, false]);
    await messages(true);
    // Pressing it, which the service worker reports, opens the chat.
    await ben.evaluate(`navigator.serviceWorker.dispatchEvent(new MessageEvent("message", { data: { to: window.leads } }))`);
    await waitFor("the chat", () => ben.evaluate(`document.querySelector(".chat-head h2")?.textContent === "${annName}"`));
    // What was read stays under the bell, also after a reload, until it is cleared.
    const bell = () => ben.evaluate(`document.getElementById("notifications-button").click()`);
    const reload = async () => {
      await ben.navigate("about:blank");
      await ben.navigate(`${base}/l/dashboard#people`);
      await see(ben, "chats", annName);
      await bell();
    };
    await reload();
    await see(ben, "notification-list", "A quiet one");
    await bell();
    await bell();
    await waitFor("it to be read", () => ben.evaluate(`${row("notification-list", "A quiet one")}?.classList.contains("read")`));
    assert.equal(await ben.evaluate(`JSON.stringify(localStorage).includes("A quiet one")`), false, "kept encrypted");
    await reload();
    await see(ben, "notification-list", "A quiet one");
    await ben.evaluate(`document.getElementById("clear-notifications").click()`);
    await waitFor("them to be gone", () => ben.evaluate(`document.querySelectorAll("#notification-list li").length === 0`));
    await reload();
    assert.equal(await ben.evaluate(`document.getElementById("notifications").textContent.includes("A quiet one")`), false);
    // What cannot be sent stays in the chat, to be tried again.
    await offline(cat);
    await openChat(cat, annName);
    await write(cat, "Anyone there?");
    await waitFor("the failure", () => cat.evaluate(`document.querySelector(".message-failed")?.textContent.startsWith("Not sent.")`), 40);
    await cat.evaluate(`window.fetch = window.online, document.querySelector(".message-failed button").click()`);
    await waitFor("it to be sent", () => cat.evaluate(`!document.querySelector(".message-failed") && Boolean(document.querySelector('.message [aria-label="Sent"]'))`), 60);
    // The conversation is there after a reload.
    await ann.navigate("about:blank");
    await ann.navigate(`${base}/l/dashboard#people`);
    await openChat(ann, benName);
    await said(ann, "Yes! 🎉");
    await said(ann, "menu.txt");
    // A group's chat reaches everyone in it, also those who are not friends.
    await startGroup(ann, "Choir", 2);
    await press(ben, "requests", "Choir", ".accept");
    await press(cat, "requests", "Choir", ".accept");
    await openInfo(ann, "Choir");
    await waitFor("both to have joined", () => ann.evaluate(`${LOOK}, !document.getElementById("chat-about").textContent.includes("has not joined yet")`), 40);
    await openChat(ben, "Choir");
    await openChat(cat, "Choir");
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
