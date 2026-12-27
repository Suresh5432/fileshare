// Signing in with a password, friends, chats, groups and profiles in the desktop app.
// Run as `screens.test.mjs` is.
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import test from "node:test";
import { waitFor } from "../../web-link/test/browsers.mjs";
import { computer, databaseUrl, start } from "./computer.mjs";

const PASSWORD = "correct horse battery";

test("friends and groups on three computers", { skip: !databaseUrl && "TEST_DATABASE_URL is not set" }, async (t) => {
  const { base, work } = await start(t);
  const [mac, pc, laptop] = await Promise.all(["Mac", "PC", "Laptop"].map((name) => computer(t, work, name)));
  const run = randomBytes(4).toString("hex");
  const [mia, leo] = [`mia-${run}`, `leo-${run}`];
  /// Type a message into the open chat and send it.
  const write = async (who, words) => {
    await waitFor("the message box", () => who.js(`(() => { const box = document.querySelector(".composer textarea");
      if (!box) return false; box.value = ${JSON.stringify(words)}; box.dispatchEvent(new Event("input")); return true; })()`));
    await who.click("Send");
  };
  const menuOf = (who, words) => waitFor(`the menu of ${words}`, () => who.js(`(() => {
    const found = [...document.querySelectorAll(".message")].find((one) => one.innerText.includes(${JSON.stringify(words)}));
    found?.querySelector(".more")?.click(); return Boolean(found); })()`));
  /// Open the chat with this name.
  const choose = async (who, name) => {
    await who.js(`[...document.querySelectorAll(".chat")].find((one) => one.innerText.includes(${JSON.stringify(name)})).click()`);
    await waitFor(`the chat ${name}`, () => who.js(`document.querySelector(".room h2")?.innerText === ${JSON.stringify(name)}`));
  };
  /// Tick a box in the open form.
  const tick = (who, label) => waitFor(`the box ${label}`, () => who.js(`(() => {
    const found = [...document.querySelectorAll("dialog[open] label")].find((one) => one.innerText.trim() === ${JSON.stringify(label)});
    found?.querySelector("input").click(); return Boolean(found); })()`));
  /// Whether Chrome drew every picture on the screen.
  const drawn = (who) => who.js(`[...document.images].every((one) => one.complete && one.naturalWidth > 0)`);

  await t.test("accounts are made with a password", async () => {
    await Promise.all([mac, pc, laptop].map(async (each) => {
      await each.type("Server address", base);
      await each.click("Save server");
      await each.sees("Sign in");
    }));
    await mac.shot("signin.png");
    await Promise.all([[mac, mia], [pc, leo]].map(async ([who, name]) => {
      await who.click("Create an account");
      await who.type("Email address", `${name}@example.com`);
      await who.type("Username", name);
      await who.type("New password", "too easy");
      await who.click("Create account");
      await who.sees("at least 10 characters");
      await who.type("New password", PASSWORD);
      await who.click("Create account");
      await who.sees("Account created.");
      await who.sees(`${name}@example.com`);
    }));
  });

  await t.test("a username is enough to become friends", async () => {
    await mac.go("People");
    await mac.type("Username or email address", leo);
    await mac.click("Add friend");
    await mac.sees("Request sent.");
    await pc.sees("Friend request", 40);
    await pc.go("People");
    await pc.sees("Wants to be your friend");
    await pc.shot("friend-request.png");
    await pc.click("Accept");
    await pc.sees(`${mia} is your friend now.`);
    await mac.go("Nearby");
    await mac.go("People");
    await mac.shot("friends.png");
    await mac.click("Chat", leo);
    await mac.sees(`Say hello to ${leo}.`);
  });

  await t.test("they write, react, edit and send stickers", async () => {
    await write(mac, "Hello <b>Leo</b>");
    await mac.sees("Hello <b>Leo</b>");
    await pc.sees("Hello <b>Leo</b>", 30);
    assert.equal(await pc.js(`document.querySelector('nav [data-screen="chats"]').dataset.count`), "1");
    await pc.click("Open", "Hello");
    await pc.sees("Online", 30);
    await waitFor("both ticks", () => mac.js(`Boolean(document.querySelector(".ticks.seen"))`), 30);
    await menuOf(pc, "Hello");
    await pc.click("React with ❤️");
    await mac.sees("❤️", 30);
    // What is being typed stays while messages come.
    await pc.js(`(() => { const box = document.querySelector(".composer textarea"); box.value = "Half a"; box.dispatchEvent(new Event("input")); })()`);
    await menuOf(mac, "Hello");
    await mac.click("Edit");
    await mac.js(`document.getElementById("ask-input").value = "Hello again"`);
    await mac.click("Save");
    await pc.sees("Hello again", 30);
    await pc.sees("Edited");
    assert.equal(await pc.js(`document.querySelector(".composer textarea").value`), "Half a");
    await mac.click("Stickers and emoji");
    await waitFor("the stickers", () => mac.js(`document.querySelectorAll(".stickers img").length === 20`));
    await waitFor("the pictures", () => drawn(mac));
    await mac.shot("stickers.png");
    await mac.js(`document.querySelector('.stickers [title="Haha"]').click()`);
    await waitFor("the sticker", () => pc.js(`Boolean(document.querySelector('.message img[alt="Sticker: Haha"]'))`), 30);
  });

  await t.test("a sticker is made of a picture", async () => {
    await mac.click("Stickers and emoji");
    await mac.click("Make a sticker");
    await mac.type("Words on it (optional)", "Mine");
    await mac.js(`(async () => {
      const canvas = Object.assign(document.createElement("canvas"), { width: 900, height: 700 });
      const pen = canvas.getContext("2d");
      for (let at = 0; at < 900; at += 9) { pen.fillStyle = "hsl(" + at + " 80% 60%)"; pen.fillRect(at, 0, 9, 700); }
      const blob = await new Promise((resolve) => canvas.toBlob(resolve));
      const files = new DataTransfer();
      files.items.add(new File([blob], "stripes.png", { type: "image/png" }));
      document.querySelector("dialog[open] input[type=file]").files = files.files;
    })()`);
    await mac.click("Make");
    await waitFor("the own sticker", () => mac.js(`(() => { const own = document.querySelector('.stickers [title="Mine"]'); own?.click(); return Boolean(own); })()`));
    await waitFor("it at the friend", () => pc.js(`Boolean(document.querySelector('.message img[alt="Sticker: Mine"]')?.naturalWidth)`), 30);
  });

  await t.test("a file sent in a chat is saved by itself", async () => {
    const contents = randomBytes(300_000);
    const file = join(work, "beach.jpg");
    await writeFile(file, contents);
    await mac.system("file", file);
    await mac.click("Send a file");
    await mac.sees("beach.jpg");
    await pc.sees("Show in folder", 40);
    await pc.click("Show in folder");
    const [path] = await waitFor("the file", async () => (await pc.system("revealed")).length && pc.system("revealed"));
    assert.deepEqual(await readFile(path), contents);
    await pc.shot("chat.png");
    await mac.shot("chat-sender.png");
  });

  await t.test("a group with settings, and leaving it", async () => {
    await mac.click("New group");
    await mac.type("Group name", "Weekend");
    await tick(mac, `Invite ${leo}`);
    await tick(mac, "Only I can write in it");
    await mac.click("Create");
    await mac.sees("Nobody else has joined yet");
    await pc.go("People");
    await pc.sees("Invites you to this group", 40);
    await pc.click("Join", "Weekend");
    await pc.sees("You joined Weekend.");
    await write(mac, "Where shall we go?");
    await pc.click("Chat", "Weekend");
    await pc.sees("Where shall we go?", 30);
    await pc.sees("Only the admin can write in this group.");
    await mac.click("Chat menu");
    await mac.click("Group members");
    await mac.sees("Group settings");
    await mac.shot("group.png");
    await mac.click("Group settings");
    await tick(mac, "Only I can write in it");
    await mac.click("Save");
    await waitFor("the message box", async () => { await pc.go("People"); await pc.go("Chats"); return pc.js(`Boolean(document.querySelector(".composer"))`); });
    await write(pc, "To the sea!");
    await mac.sees("To the sea!", 30);
    await pc.click("Chat menu");
    await pc.click("Leave group");
    await pc.click("Leave");
    await waitFor("the group to go", async () => !await pc.js(`document.querySelector(".chat-list").innerText.includes("Weekend")`));
  });

  await t.test("a profile has a picture and totals", async () => {
    await mac.go("Account");
    await mac.sees("file sent");
    await mac.click("Change picture");
    await waitFor("the pictures", () => mac.js(`document.querySelectorAll(".avatars img").length === 40`));
    await mac.shot("avatars.png");
    await mac.click("Fox");
    await mac.sees("Your picture is changed.");
    await waitFor("the picture", () => mac.js(`Boolean(document.querySelector(".profile .avatar img")?.naturalWidth)`));
    await mac.shot("profile.png");
    await pc.go("People");
    await waitFor("it at the friend", () => pc.js(`Boolean(document.querySelector(".item .avatar img")?.naturalWidth)`));
  });

  await t.test("the password opens the account on another computer, and signs it out", async () => {
    await laptop.type("Email address or username", mia);
    await laptop.type("Password", "wrong password");
    await laptop.click("Sign in");
    await waitFor("the refusal", () => laptop.js(`document.getElementById("message").className === "error"`));
    await laptop.type("Password", PASSWORD);
    await laptop.click("Sign in");
    await laptop.sees("You are signed in.");
    await laptop.go("Chats");
    await laptop.sees(leo);
    await laptop.go("Account");
    await laptop.click("Sign out");
    await laptop.type("Your password", PASSWORD);
    await laptop.click("Sign out");
    await laptop.sees("You are signed out.");
    // The Mac holds the key that the password opens. It steps aside, and comes back.
    await mac.go("Account");
    await mac.click("Sign out");
    await mac.type("Your password", PASSWORD);
    await mac.click("Sign out");
    await mac.sees("You are signed out.");
    await mac.go("Chats");
    await mac.sees("To chat with friends, sign in or create an account under Account.");
    await mac.go("Account");
    await mac.type("Email address or username", mia);
    await mac.type("Password", PASSWORD);
    await mac.click("Sign in");
    await mac.sees("You are signed in.");
  });

  await t.test("a blocked friend cannot write", async () => {
    await mac.go("Chats");
    await choose(mac, leo);
    await mac.click("Chat menu");
    await mac.click("Block");
    await mac.click("Block");
    await mac.sees("You blocked them.");
    await pc.go("Chats");
    await choose(pc, mia);
    await write(pc, "Are you there?");
    await waitFor("the refusal", () => pc.js(`document.getElementById("message").className === "error"`));
    assert.equal(await pc.js(`document.querySelector(".composer textarea").value`), "Are you there?");
  });
});
