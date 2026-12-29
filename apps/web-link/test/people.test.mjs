// People and groups end to end: the real server and PostgreSQL, and three browsers.
// Needs what nearby.test.mjs needs. Skipped without TEST_DATABASE_URL.
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { readFile, readdir, rm } from "node:fs/promises";
import { join } from "node:path";
import test from "node:test";
import { openChrome, waitFor } from "./browsers.mjs";
import { choosePicture, copyLink, fill, goesTo, holdUp, pressInMenu, pressRecipient, signUp, startServer } from "./server.mjs";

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
/// Choose `label` in the menu of the row with `text`.
const choose = (browser, list, text, label) => waitFor(`${label} for ${text}`, () => browser.evaluate(`(() => {
  const found = [...document.querySelectorAll('.menu.placed [role^="menuitem"]')].find((one) => one.textContent.startsWith(${JSON.stringify(label)}));
  if (found) { found.click(); return true; }
  if (!document.querySelector(".menu")) ${row(list, text)}?.querySelector(".menu-button:not(:disabled)")?.click();
  return false;
})()`), 40);
/// The same in the menu of the inbox itself.
const chooseInbox = (browser, label) => waitFor(label, () => browser.evaluate(pressInMenu("#waiting .panel-head", label)), 40);
/// Notes whether the welcome page is ever on the screen while a page loads.
const WELCOME = `{
  const look = () => {
    const welcome = document.querySelector(".auth-art");
    if (welcome?.getClientRects().length) window.sawWelcome = true;
    requestAnimationFrame(look);
  };
  look();
}`;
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
/// Switch saving the files of chats on or off, in the settings that every chat's menu has.
const saveFromChats = async (browser, chat, on) => {
  await openChat(browser, chat);
  await waitFor("Chat settings", () => browser.evaluate(pressInMenu("#chat", "Chat settings")), 40);
  await waitFor("the switch", () => browser.evaluate(`(() => {
    const box = document.getElementById("chat-files");
    if (box && box.checked !== ${on}) box.click();
    return box?.checked === ${on};
  })()`), 40);
  await browser.evaluate(`document.querySelector("#chat-settings .icon").click()`);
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
    if (!${pressRecipient(label)}) return false;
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
  // For Cat the server seems to know Google, which has Ann among her contacts.
  const google = `{
    const real = window.fetch;
    window.fetch = async (path, options) => {
      const answer = path === "/v1/auth/options" ? { google_client_id: "the-id" }
        : path === "/v1/people/google" ? (window.sent = options.body, { contacts: [{ name: "Annie", emails: [localStorage.getItem("test-ann")], phones: [] }] }) : null;
      return answer ? new Response(JSON.stringify(answer), { headers: { "content-type": "application/json" } }) : real(path, options);
    };
  }`;
  const browsers = await Promise.all([1, 2, 3].map((number) => openChrome({ onNewDocument: `delete window.showSaveFilePicker;${WELCOME}${number === 3 ? google : ""}` })));
  t.after(() => Promise.all(browsers.map((browser) => browser.close())));
  const [ann, ben, cat] = browsers;
  const names = ["ann", "ben", "cat"].map((name) => `${name}-${randomBytes(5).toString("hex")}`);
  const [annName, benName, catName] = names;
  await Promise.all(browsers.map((browser, index) => signUp(browser, base, names[index])));

  await t.test("a request has to be accepted, then files go both ways", async () => {
    // Ann finds Ben in a file of contacts, and can invite the other one.
    await ann.evaluate(`(() => {
      const files = new DataTransfer();
      files.items.add(new File(["BEGIN:VCARD\\nFN:Benny\\nEMAIL:${benName}@example.com\\nEND:VCARD\\nBEGIN:VCARD\\nFN:Zoe\\nTEL:+4915112345678\\nEND:VCARD\\n"], "contacts.vcf"));
      const input = document.getElementById("contacts-file");
      input.files = files.files;
      input.dispatchEvent(new Event("change", { bubbles: true }));
    })()`);
    await waitFor("who has an account", () => ann.evaluate(`document.getElementById("contacts-found")?.textContent.includes("Benny${benName}")`), 40);
    assert.match(await ann.evaluate(`document.querySelector("#contacts-others a").getAttribute("href")`), /^sms:\+4915112345678/);
    await ann.evaluate(`document.querySelector("#contacts-found button").click()`);
    await waitFor("the request", () => ann.evaluate(`document.getElementById("contacts-found").textContent.includes("Request sent")`), 40);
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
    await choose(ben, "inbox", "hello.txt", "Save file");
    await saved(ben, "hello.txt", "from ann");
    await send(ben, annName, "no-thanks.txt", "from ben");
    await choose(ann, "inbox", "no-thanks.txt", "Delete");
    await see(ann, "inbox", "no-thanks.txt", false);
    assert.ok(!(await readdir(ann.downloads)).includes("no-thanks.txt"));
  });

  await t.test("Google contacts show who is here", async () => {
    const pane = `!document.getElementById("connect-google").closest(".pane").hidden`;
    await waitFor("the button", () => cat.evaluate(`Boolean(document.getElementById("connect-google"))`), 40);
    await cat.evaluate(`sessionStorage.setItem("sharely-google", '{"state":"asked","verifier":"secret"}'), localStorage.setItem("test-ann", "${annName}@example.com")`);
    await cat.navigate(`${base}/l/dashboard?state=asked&code=from-google`);
    await waitFor("Ann", () => cat.evaluate(`document.getElementById("contacts-found")?.textContent.includes("Annie${annName}") && ${pane}`), 40);
    assert.equal(await cat.evaluate(`location.search + location.hash`), "#people");
    assert.deepEqual(JSON.parse(await cat.evaluate(`window.sent`)), { code: "from-google", verifier: "secret", redirect_uri: `${base}/l/dashboard` });
  });

  await t.test("a link is opened on the Receive screen, and copied again later", async () => {
    await ann.evaluate(`(() => {
      const files = new DataTransfer();
      files.items.add(new File(["by link"], "linked.txt"));
      document.getElementById("file").files = files.files;
      document.getElementById("upload").click();
    })()`);
    await waitFor("the QR code", () => ann.evaluate(`document.querySelector("#links .qr")?.width > 100`), 40);
    const link = await copyLink(ann, "#links li");
    const status = (text) => waitFor(text, () => ben.evaluate(`document.getElementById("status").textContent.includes(${JSON.stringify(text)})`), 40);
    await fill(ben, { "their-link": link.split("#")[0] }, "find-link");
    await status("missing its key");
    await fill(ben, { "their-link": `Here it is: ${link}` }, "find-link");
    await see(ben, "inbox", "linked.txt");
    assert.equal(await ben.evaluate(`document.querySelectorAll("#inbox [data-linked]").length`), 1);
    await chooseInbox(ben, "Save all");
    await saved(ben, "linked.txt", "by link");
    // A picture of the QR code does as well as the link; a cropped one has no light edge.
    const cropped = await ann.evaluate(`(() => {
      const code = document.querySelector("#links .qr");
      const edge = 16;
      const cut = Object.assign(document.createElement("canvas"), { width: code.width - 2 * edge, height: code.height - 2 * edge });
      cut.getContext("2d").drawImage(code, -edge, -edge);
      return cut.toDataURL();
    })()`);
    await rm(join(ben.downloads, "linked.txt"));
    const blank = await ann.evaluate(`Object.assign(document.createElement("canvas"), { width: 300, height: 300 }).toDataURL()`);
    await see(ben, "inbox", "in your downloads");
    await choosePicture(ben, "scan-link-picture", blank);
    await status("No QR code was found");
    await choosePicture(ben, "scan-link-picture", cropped);
    // It is downloaded without another press.
    await saved(ben, "linked.txt", "by link");
    // The name and the key outlive the page, in Ann's browser alone.
    await ann.navigate("about:blank");
    await ann.navigate(`${base}/l/dashboard#send-view`);
    await waitFor("the link with its name", () => ann.evaluate(`/linked\\.txt.*downloaded 2 times/.test(document.getElementById("links").textContent)`), 40);
    assert.equal(await copyLink(ann, "#links li"), link);
    await waitFor("the QR code", () => ann.evaluate(pressInMenu("#links li", "QR code")), 40);
    await waitFor("the menu to close", () => ann.evaluate(`!document.querySelector(".menu") && document.querySelector("#links .qr")?.width > 100`));
    await rm(join(ben.downloads, "linked.txt"));
    // The camera goes off with its screen. It reads the link too, and is off afterwards.
    await holdUp(ben, ann, "#links .qr");
    const isOff = `Boolean(window.camera) && window.camera.getTracks().every((track) => track.readyState === "ended") && !document.querySelector(".scanner video")`;
    await ben.evaluate(`document.getElementById("scan-code").click()`);
    await waitFor("the camera", () => ben.evaluate(`Boolean(window.camera) && document.querySelector(".scanner video")?.videoWidth > 0`), 40);
    await ben.evaluate(`location.hash = "home"`);
    await waitFor("the camera to go off", () => ben.evaluate(isOff));
    await ben.evaluate(`location.hash = "receive"`);
    await ben.evaluate(`document.getElementById("scan-link").click()`);
    await saved(ben, "linked.txt", "by link");
    assert.equal(await ben.evaluate(isOff), true);
    await waitFor("the link to be turned off", () => ann.evaluate(pressInMenu("#links li", "Turn off link")), 40);
    await waitFor("no link", () => ann.evaluate(`!document.querySelector("#links li")`), 40);
    await fill(ben, { "their-link": link }, "find-link");
    await status("was switched off");
    // It is still listed after a reload, until everything is deleted.
    await ben.navigate("about:blank");
    await ben.navigate(`${base}/l/dashboard#receive`);
    await see(ben, "inbox", "linked.txt");
    await chooseInbox(ben, "Delete all");
    await ben.evaluate(`document.getElementById("delete-all").click()`);
    await see(ben, "inbox", "linked.txt", false);
  });

  await t.test("files are saved without asking once that is switched on", async () => {
    // Even where the browser has a save dialog, a file that was accepted needs none.
    await ann.evaluate(`window.showSaveFilePicker = () => { throw new Error("asked"); }`);
    // What already waits still asks.
    await send(ben, annName, "earlier.txt", "wait");
    await see(ann, "inbox", "earlier.txt");
    await saveFromChats(ann, benName, true);
    await send(ben, annName, "by-itself.txt", "no click");
    await ann.evaluate(LOOK);
    await saved(ann, "by-itself.txt", "no click");
    await see(ann, "inbox", "in your downloads");
    assert.ok(!(await readdir(ann.downloads)).includes("earlier.txt"));
    await choose(ann, "inbox", "earlier.txt", "Delete");
    await see(ann, "inbox", "earlier.txt", false);
    await waitFor("the menu to close", () => ann.evaluate(`!document.querySelector(".menu")`));
    await choose(ann, "inbox", "by-itself.txt", "Delete");
    await see(ann, "inbox", "by-itself.txt", false);
    await waitFor("the menu to close", () => ann.evaluate(`!document.querySelector(".menu")`));
    await saveFromChats(ann, benName, false);
    // The inbox's own switch is about other files.
    await chooseInbox(ann, "Save files automatically");
    await send(ben, annName, "asks-again.txt", "wait");
    await see(ann, "inbox", "asks-again.txt");
    assert.ok(!(await readdir(ann.downloads)).includes("asks-again.txt"));
    await choose(ann, "inbox", "asks-again.txt", "Delete");
    await waitFor("the menu to close", () => ann.evaluate(`!document.querySelector(".menu")`));
    await chooseInbox(ann, "Save files automatically");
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
    // Cat has files from chats saved, Ann does not.
    await saveFromChats(cat, "Trip", true);
    await send(ben, "Trip", "plan.txt", "everyone");
    await see(ann, "inbox", `From ${benName}`);
    await choose(ann, "inbox", "plan.txt", "Save file");
    for (const browser of [ann, cat]) await saved(browser, "plan.txt", "everyone");
    await see(cat, "inbox", "in your downloads");
    await saveFromChats(cat, "Trip", false);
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
    await send(ann, "Trip", "later.txt", "without cat");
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
    // What was there before Ben's page is no news to it.
    await see(ben, "chats", annName);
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
    await ben.evaluate(`document.querySelector("#chat .menu-button").click()`);
    await waitFor("the chat's menu", () => ben.evaluate(`(() => {
      const item = [...document.querySelectorAll('[role="menuitem"]')].find((one) => one.textContent === "Chat settings");
      item?.click();
      return Boolean(item);
    })()`));
    await shows(false);
    await mark(ann, "Lunch at", "Sent");
    await shows(true);
    await ben.evaluate(`document.querySelector("#chat-settings .icon").click()`);
    await mark(ann, "Lunch at", "Seen");
    // Ben reacts, Ann edits and deletes, and each sees what the other did.
    const inMessage = (browser, text, label) => waitFor(`${label} on ${text}`, () => browser.evaluate(`(() => {
      const item = [...document.querySelectorAll('.menu.placed [role^="menuitem"]')].find((one) => one.textContent === ${JSON.stringify(label)});
      if (item) { item.click(); return true; }
      if (!document.querySelector(".menu")) [...document.querySelectorAll("#messages .message")].find((one) => one.textContent.includes(${JSON.stringify(text)}))?.querySelector(".menu-button")?.click();
      return false;
    })()`), 40);
    const holds = (browser, selector, text) => waitFor(`${text} in ${selector}`, () => browser.evaluate(
      `[...document.querySelectorAll(${JSON.stringify(selector)})].some((one) => one.textContent.includes(${JSON.stringify(text)}))`), 60);
    await write(ann, "Dinner at egiht");
    await said(ben, "Dinner at egiht");
    await inMessage(ben, "Dinner at", "❤️");
    await holds(ann, "#messages .reactions button", "❤️");
    await inMessage(ann, "Dinner at", "Edit");
    await waitFor("the words to edit", () => ann.evaluate(`document.getElementById("chat-text").value === "Dinner at egiht"`));
    await write(ann, "Dinner at eight");
    await said(ben, "Dinner at eight");
    await holds(ben, "#messages .message", "edited");
    await holds(ben, "#messages .reactions button", "❤️");
    // Emptied once the server has answered, which can be after Ben sees the change.
    await waitFor("the box to be empty", () => ann.evaluate(`document.getElementById("chat-text").value === ""`));
    await inMessage(ann, "Dinner at", "Delete");
    await waitFor("the question", () => ann.evaluate(`(() => { const yes = document.querySelector(".message-ask .danger"); yes?.click(); return Boolean(yes); })()`));
    await holds(ben, "#messages .message", "This message was deleted.");
    assert.equal(await ben.evaluate(`document.getElementById("messages").textContent.includes("Dinner")`), false);
    // Blocked, neither writes to the other, until it is undone.
    const choose = (browser, label) => waitFor(label, () => browser.evaluate(`(() => {
      const item = [...document.querySelectorAll('.menu.placed [role="menuitem"]')].find((one) => one.textContent === "${label}");
      if (item) { item.click(); return true; }
      if (!document.querySelector(".menu")) document.querySelector("#chat .chat-head .menu-button").click();
      return false;
    })()`), 40);
    const options = () => ben.evaluate(`document.getElementById("send-view").textContent`);
    assert.ok((await options()).includes(annName));
    await choose(ben, "Block");
    await waitFor("the block", () => ben.evaluate(`Boolean(document.getElementById("chat-blocked")) && !document.getElementById("chat-text")`), 40);
    assert.ok(!(await options()).includes(annName));
    await write(ann, "Are you there?");
    await holds(ann, "#messages .message-failed", "you cannot send messages to this person");
    await ann.evaluate(`(() => {
      const files = new DataTransfer();
      files.items.add(new File(["no"], "blocked.txt"));
      const input = document.getElementById("chat-file");
      input.files = files.files;
      input.dispatchEvent(new Event("change", { bubbles: true }));
    })()`);
    await waitFor("the file", () => ann.evaluate(`Boolean(document.getElementById("chat-picked"))`));
    await ann.evaluate(`document.getElementById("chat-send").click()`);
    await waitFor("the refusal", () => ann.evaluate(`document.getElementById("status").textContent.includes("you cannot send files to this person")`), 40);
    await ann.evaluate(`document.querySelector("#chat-picked button").click()`);
    await choose(ben, "Unblock");
    await waitFor("the field", () => ben.evaluate(`Boolean(document.getElementById("chat-text"))`), 40);
    await ann.evaluate(`document.querySelector("#messages .message-failed button").click()`);
    await said(ben, "Are you there?");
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
    // A sticker made from a picture, with words on it. Ben keeps it, and sends it back.
    await ann.evaluate(`document.getElementById("chat-pick").click()`);
    await waitFor("the picker", () => ann.evaluate(`Boolean(document.getElementById("chat-picker"))`));
    await ann.evaluate(`[...document.querySelectorAll("#chat-picker .segmented button")][1].click()`);
    await waitFor("the way to make one", () => ann.evaluate(`Boolean(document.getElementById("sticker-file"))`));
    await ann.evaluate(`(async () => {
      // Noise, which is the hardest to make small.
      const canvas = Object.assign(document.createElement("canvas"), { width: 900, height: 600 });
      const pen = canvas.getContext("2d");
      const pixels = pen.createImageData(900, 600);
      for (let at = 0; at < pixels.data.length; at += 65536) crypto.getRandomValues(pixels.data.subarray(at, at + 65536));
      pen.putImageData(pixels, 0, 0);
      const files = new DataTransfer();
      files.items.add(new File([await new Promise((done) => canvas.toBlob(done))], "cat.png", { type: "image/png" }));
      const input = document.getElementById("sticker-file");
      input.files = files.files;
      input.dispatchEvent(new Event("change", { bubbles: true }));
    })()`);
    await waitFor("the maker", () => ann.evaluate(`document.getElementById("add-sticker")?.disabled === false`));
    await fill(ann, { "sticker-words": "My cat" }, "add-sticker");
    const own = (browser) => waitFor("the own sticker", () => browser.evaluate(`document.querySelector(".own-sticker canvas")?.getAttribute("aria-label") === "Sticker: My cat"`));
    await own(ann);
    await ann.evaluate(`document.querySelector(".own-sticker button").click()`);
    const pictured = (browser, mine) => waitFor("the picture", () => browser.evaluate(`(() => {
      const last = [...document.querySelectorAll("#messages .message")].at(-1);
      const canvas = last.querySelector("canvas.own");
      return last.classList.contains("mine") === ${mine} && canvas?.height < 256 && canvas.getContext("2d").getImageData(canvas.width / 2, 20, 1, 1).data[3] > 0;
    })()`), 40);
    await pictured(ben, false);
    await see(ben, "chats", "Sticker: My cat");
    await ben.evaluate(`document.querySelector(".keep-sticker").click()`);
    await waitFor("it to be kept", () => ben.evaluate(`document.getElementById("status").textContent === "Added to your stickers."`));
    await ben.evaluate(`document.getElementById("chat-pick").click()`);
    await waitFor("the picker", () => ben.evaluate(`Boolean(document.getElementById("chat-picker"))`));
    await ben.evaluate(`[...document.querySelectorAll("#chat-picker .segmented button")][1].click()`);
    await own(ben);
    await ben.evaluate(`document.querySelector(".own-sticker button").click()`);
    await pictured(ann, false);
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

    // A public group, started alone, is found and joined by a friend of its admin, who alone writes.
    const club = `Club ${randomBytes(3).toString("hex")}`;
    await Promise.all([cat, ann].map((browser) => browser.evaluate(`location.hash = "people"`)));
    await cat.evaluate(`document.getElementById("new-group").click()`);
    await cat.evaluate(`document.getElementById("group-next").click()`);
    await waitFor("the settings", () => cat.evaluate(`document.getElementById("new-group-public")?.getClientRects().length > 0`));
    assert.equal(await cat.evaluate(`document.getElementById("create-group").disabled`), true, "nobody could join");
    await cat.evaluate(`document.getElementById("new-group-public").click(), document.getElementById("new-group-admin-only").click()`);
    await waitFor("the button", () => cat.evaluate(`!document.getElementById("create-group").disabled`));
    await fill(cat, { "group-name": club }, "create-group");
    await waitFor("the group's chat", () => cat.evaluate(`document.querySelector(".chat-head h2")?.textContent === "${club}"`), 40);
    await ann.evaluate(`document.getElementById("find-groups").click()`);
    await press(ann, "public-groups", club, ".accept");
    await waitFor("the group's chat", () => ann.evaluate(`document.querySelector(".chat-head h2")?.textContent === "${club}"`), 40);
    assert.equal(await ann.evaluate(`Boolean(document.getElementById("chat-text"))`), false, "only the admin writes");
    await write(cat, "Welcome to the club");
    await said(ann, "Welcome to the club");
    // The admin lets everyone write.
    await cat.evaluate(`document.getElementById("chat-info").click()`);
    await waitFor("the settings", () => cat.evaluate(`document.getElementById("group-admin-only")?.checked === true`));
    await cat.evaluate(`document.getElementById("group-admin-only").click()`);
    await waitFor("the change", () => cat.evaluate(`document.getElementById("group-admin-only")?.checked === false`), 40);
    await waitFor("the field", () => ann.evaluate(`${LOOK}, Boolean(document.getElementById("chat-text"))`), 40);
    await write(ann, "Hello, club");
    await see(cat, "chats", "Hello, club");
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
    assert.equal(await ann.evaluate(goesTo), "everyone nearby");
    const offer = (name, text) => ann.evaluate(`(() => {
      const files = new DataTransfer();
      files.items.add(new File([${JSON.stringify(text)}], ${JSON.stringify(name)}));
      document.getElementById("file").files = files.files;
      document.getElementById("file").dispatchEvent(new Event("change", { bubbles: true }));
      document.getElementById("send").click();
    })()`);
    await offer("for-all.txt", "hello all");
    await press(ben, "offers", "for-all.txt", ".accept");
    await press(cat, "offers", "for-all.txt", ".accept");
    await Promise.all([saved(ben, "for-all.txt", "hello all"), saved(cat, "for-all.txt", "hello all")]);
    await waitFor("both transfers to end", () => ann.evaluate(`${JSON.stringify([benName, catName])}.every((name) => document.querySelector('#send-radar [data-peer="' + name + '"]:not(.asking)'))`), 40);
    const pickFile = (name, text) => ann.evaluate(`(() => {
      const files = new DataTransfer();
      ${name ? `files.items.add(new File([${JSON.stringify(text)}], ${JSON.stringify(name)}));` : ""}
      const input = document.getElementById("file");
      input.files = files.files;
      input.dispatchEvent(new Event("change", { bubbles: true }));
    })()`);
    const pressPeer = (browser, screen, name) => browser.evaluate(`document.querySelector('#${screen}-radar [data-peer="${name}"]').click()`);
    // Pressing one on the radar asks to connect, in a popup there.
    const link = (browser, screen, name, state) => waitFor(`${name} to be ${state}`, () => browser.evaluate(
      `(document.querySelector('#${screen}-radar [data-peer="${name}"]')?.dataset.link ?? "none") === "${state}"`), 40);
    const answer = (browser, name, button) => waitFor(`the popup about ${name}`, () => browser.evaluate(`(() => {
      const popup = document.getElementById("connect-popup");
      if (!popup?.open || !popup.textContent.includes("${name}")) return false;
      popup.querySelector("${button}").click();
      return true;
    })()`), 40);
    const members = (browser, ...names) => waitFor(`${names} to be connected`, () => browser.evaluate(
      `location.hash === "#connection" && JSON.stringify([...document.querySelectorAll("[data-member]")].map((one) => one.dataset.member).sort()) === ${JSON.stringify(JSON.stringify([...names].sort()))}`), 40);
    const share = async (browser, name, text, to) => {
      await browser.evaluate(`(() => {
        const files = new DataTransfer();
        files.items.add(new File([${JSON.stringify(text)}], ${JSON.stringify(name)}));
        const input = document.getElementById("share-file");
        input.files = files.files;
        input.dispatchEvent(new Event("change", { bubbles: true }));
        [...document.querySelectorAll(".share-to button")].find((one) => one.textContent.includes(${JSON.stringify(to ?? "Everyone")}))?.click();
      })()`);
      await waitFor("the button", () => browser.evaluate(`(() => {
        const button = document.getElementById("share");
        if (button.disabled) return false;
        button.click();
        return true;
      })()`));
    };
    const tab = (browser) => browser.evaluate(`Boolean(document.querySelector('.tabs [href="#connection"]'))`);
    await pickFile(null);
    assert.equal(await tab(ann), false, "no page without a connection");
    await pressPeer(ann, "send", catName);
    await answer(cat, annName, ".decline");
    await link(ann, "send", catName, "none");
    await pressPeer(ann, "send", benName);
    await link(ann, "send", benName, "asked");
    // The notification about it accepts it too.
    await waitFor("the notification", () => ben.evaluate(`(() => {
      const card = [...document.querySelectorAll("#toasts .note-card")].find((one) => one.textContent.includes("wants to connect"));
      card?.querySelector(".note-open").click();
      return Boolean(card);
    })()`), 40);
    await Promise.all([members(ann, benName), members(ben, annName)]);
    // From then on files arrive without another press, both ways, and are listed.
    await share(ann, "for-ben.txt", "only you");
    await saved(ben, "for-ben.txt", "only you");
    await share(ben, "for-ann.txt", "and back");
    await saved(ann, "for-ann.txt", "and back");
    for (const [browser, sent, received] of [[ann, "for-ben.txt", "for-ann.txt"], [ben, "for-ann.txt", "for-ben.txt"]]) {
      await waitFor("the list of files", () => browser.evaluate(`(() => {
        const there = (name, direction) => ${`[...document.querySelectorAll("#shared-files .file-message")]`}.some((one) => one.textContent.includes(name) && one.dataset.direction === direction && one.dataset.status === "done");
        return there("${sent}", "sent") && there("${received}", "received");
      })()`), 40);
    }
    // A reload keeps the connection and its files, for one of them and for both at once.
    const reload = (browser) => browser.evaluate(`window.old = true, setTimeout(() => location.reload())`);
    const isBack = (browser, name) => waitFor("the page to be back", () => browser.evaluate(
      `!window.old && Boolean(document.querySelector('[data-member="${name}"]')) && document.querySelectorAll("#shared-files .file-message").length === 2`), 60);
    const sameId = await ann.evaluate(`document.getElementById("connection-code").textContent`);
    for (const who of [[ben], [ann, ben]]) {
      await Promise.all(who.map(reload));
      await Promise.all([isBack(ann, benName), isBack(ben, annName)]);
      await Promise.all([members(ann, benName), members(ben, annName)]);
      assert.equal(await ben.evaluate(`document.getElementById("connection-code").textContent`), sameId);
      for (const browser of who) assert.equal(await browser.evaluate(`Boolean(window.sawWelcome)`), false, "no welcome page on the way");
    }
    await share(ben, "after.txt", "still here");
    await saved(ann, "after.txt", "still here");
    // The page has the screen to itself, and one ID that everyone in it sees.
    assert.equal(await tab(ann), false, "no menu beside it");
    const idOf = (browser) => browser.evaluate(`document.getElementById("connection-code")?.textContent`);
    await waitFor("one ID", async () => /^\w{3} \w{3} \w{4}$/.test(await idOf(ann)) && (await idOf(ann)) === (await idOf(ben)), 40);
    const id = await idOf(ann);
    // A wrong end finds the room, but is not let in.
    const wrong = `${id.slice(0, -1)}${id.endsWith("A") ? "B" : "A"}`;
    await fill(cat, { "connection-id": wrong }, "join-button");
    await waitFor("the refusal", () => cat.evaluate(`document.getElementById("status").textContent.startsWith("No connection with this ID")`), 60);
    assert.equal(await cat.evaluate(`location.hash`), "#receive");
    await fill(cat, { "connection-id": id }, "join-button");
    await Promise.all([members(ann, benName, catName), members(ben, annName, catName), members(cat, annName, benName)]);
    assert.equal(await idOf(cat), id);
    await share(cat, "for-both.txt", "all of you");
    await Promise.all([ann, ben].map((browser) => saved(browser, "for-both.txt", "all of you")));
    // One message for both, on the right.
    await waitFor("both to have it", () => cat.evaluate(`(() => {
      const [one, ...more] = document.querySelectorAll("#shared-files .file-message.mine");
      return more.length === 0 && one.dataset.status === "done" && one.querySelectorAll(".file-parts li").length === 2;
    })()`), 40);
    await share(ann, "for-cat.txt", "just Cat", catName);
    await saved(cat, "for-cat.txt", "just Cat");
    assert.equal((await readdir(ben.downloads)).includes("for-cat.txt"), false);
    const leave = (browser) => waitFor("Leave", () => browser.evaluate(pressInMenu("#connection > header", "Leave")), 40);
    await leave(cat);
    await Promise.all([members(ann, benName), members(ben, annName)]);
    await waitFor("the page to go", () => cat.evaluate(`location.hash === "#receive"`));
    // Someone without an account scans the code, and sees the connection alone.
    const scanned = await openChrome({ onNewDocument: "delete window.showSaveFilePicker" });
    try {
      await scanned.navigate(`${base}/l/nearby#${id.replaceAll(" ", "")}`);
      await waitFor("the connection", () => scanned.evaluate(`document.querySelectorAll("[data-member]").length === 2 && !document.getElementById("nearby-people")`), 60);
      await share(scanned, "from-guest.txt", "no account");
      await Promise.all([ann, ben].map((browser) => saved(browser, "from-guest.txt", "no account")));
      await leave(scanned);
    } finally {
      await scanned.close();
    }
    await Promise.all([members(ann, benName), members(ben, annName)]);
    // Who left can come back, by an invitation on the radar too.
    await ann.evaluate(`document.getElementById("connection-back").click()`);
    assert.equal(await tab(ann), true, "a way back to it");
    await ann.evaluate(`location.hash = "send-view"`);
    await near(ann, "send", catName);
    await pressPeer(ann, "send", catName);
    await answer(cat, annName, ".accept");
    await Promise.all([members(ben, annName, catName), members(cat, annName, benName)]);
    assert.equal(await idOf(cat), id);
    for (const browser of [cat, ben]) await leave(browser);
    await waitFor("the end", async () => !(await tab(ann)) && !(await tab(ben)) && !(await tab(cat)), 40);
    // The ID ends with the connection, and everyone's own code works again.
    await ann.evaluate(`location.hash = "send-view"`);
    for (const browser of [ben, cat]) await browser.evaluate(`location.hash = "receive"`);
    await Promise.all([near(ann, "send", benName), near(ann, "send", catName)]);
    // Seen by friends only, Ann is gone for a stranger on the same network and there for Ben.
    const seenBy = (label) => ann.evaluate(`[...document.querySelectorAll("#send-radar .see-me button")].find((one) => one.textContent === "${label}").click()`);
    const stranger = await openChrome();
    try {
      await stranger.navigate(`${base}/l/nearby`);
      const listed = (there) => waitFor(`Ann ${there ? "to be" : "not to be"} listed`, () => stranger.evaluate(
        `Boolean(${row("nearby-list", annName)}) === ${there}`), 60);
      await listed(true);
      // A file on its way is not cut off by the change, which follows it.
      // Everyone on the radar is offered it, and has to answer before Ann goes.
      await waitFor("three people", () => ann.evaluate(`document.querySelectorAll("#send-radar [data-peer]").length === 3`), 60);
      await offer("before.txt", "still there");
      await see(ben, "offers", "before.txt");
      for (const other of [cat, stranger]) await press(other, "offers", "before.txt", ".decline");
      await seenBy("Friends");
      await waitFor("the change to wait", () => ann.evaluate(`document.getElementById("send-status").textContent.startsWith("This changes")`));
      await press(ben, "offers", "before.txt", ".accept");
      await saved(ben, "before.txt", "still there");
      await listed(false);
      await near(ben, "receive", annName);
      await near(ann, "send", benName);
      assert.equal(await ann.evaluate(`document.querySelector("#receive-radar .see-me [aria-pressed='true']").textContent`), "Friends");
      await seenBy("Everyone");
      await listed(true);
    } finally {
      await stranger.close();
    }
    await near(ann, "send", benName);
    // His receive code finds him too.
    await rm(join(ben.downloads, "before.txt"));
    await waitFor("Ben's QR code", () => ben.evaluate(`document.querySelector(".scan .qr")?.width > 100`), 40);
    await holdUp(ann, ben, ".scan .qr");
    await ann.evaluate(`document.getElementById("scan-code").click()`);
    // The file that is chosen goes to him without another press, for him to accept.
    await see(ben, "offers", "before.txt");
    await press(ben, "offers", "before.txt", ".accept");
    await saved(ben, "before.txt", "still there");
    await waitFor("that transfer to end", () => ann.evaluate(`Boolean(document.querySelector('#send-radar [data-peer="${benName}"]:not(.asking)'))`), 40);
    await ann.evaluate(`document.getElementById("forget-code").click()`);
    await ann.evaluate(`document.querySelector("#goes-to button").click()`);
    // Without a file yet, it goes once one is chosen.
    await pickFile(null);
    await choosePicture(ann, "scan-code-picture", await ben.evaluate(`document.querySelector(".scan .qr").toDataURL()`));
    await waitFor("Ben by a picture of his code", () => ann.evaluate(`document.getElementById("code-status").textContent.includes("sent at once")`), 40);
    await pickFile("after.txt", "chosen after");
    await press(ben, "offers", "after.txt", ".accept");
    await saved(ben, "after.txt", "chosen after");
    await ann.evaluate(`document.getElementById("forget-code").click()`);
    await waitFor("the end of the code", () => ann.evaluate(`!document.getElementById("forget-code")`));
    await ann.evaluate(`document.querySelector("#goes-to button").click()`);
    const bensCode = await ben.evaluate(`document.getElementById("my-code").textContent`);
    await fill(ann, { "their-code": bensCode.toLowerCase() }, "find-code");
    await waitFor("Ben by his code", () => ann.evaluate(`document.getElementById("code-status").textContent.includes("Found ${benName}")
      && ${goesTo} === "${benName} (nearby)"`), 40);
    // Once Ben is gone the file must not go to everyone instead.
    await ben.evaluate(`location.hash = "home"`);
    await waitFor("no choice", () => ann.evaluate(`${goesTo} === "nobody"`), 40);
  });
});
