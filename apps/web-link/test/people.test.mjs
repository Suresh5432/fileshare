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
    await see(ben, "requests", `${annName}wants to share files with you`, true, "0");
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

  await t.test("a group's file reaches everyone who joined", async () => {
    await fill(ann, { person: `${catName}@example.com` }, "ask");
    await press(cat, "requests", annName, ".accept");
    await see(ann, "contacts", catName);
    await waitFor("both to be offered", () => ann.evaluate(`${LOOK}, document.querySelectorAll("#group-form .choice").length === 2`));
    await ann.evaluate(`document.querySelectorAll("#group-form .choice").forEach((chip) => chip.click())`);
    await fill(ann, { "group-name": "Trip" }, "create-group");
    await press(ben, "groups", "Trip", ".accept");
    await press(cat, "groups", "Trip", ".accept");
    await waitFor("both to have joined", () => ann.evaluate(`${LOOK}, Boolean(${row("groups", "Trip")}) && !${row("groups", "Trip")}.textContent.includes("invited:")`), 40);

    // Ben and Cat know each other only from the group.
    await waitFor("Cat in Ben's group", () => ben.evaluate(`${LOOK}, ${row("groups", "Trip")}?.textContent.includes("${catName}") && !${row("groups", "Trip")}.textContent.includes("invited:")`), 40);
    assert.equal(await ben.evaluate(`${row("contacts", catName)} === undefined`), true);
    await send(ben, "Trip (group)", "plan.txt", "everyone");
    for (const browser of [ann, cat]) {
      await see(browser, "inbox", `From ${benName}`);
      await press(browser, "inbox", "plan.txt", ".save");
      await saved(browser, "plan.txt", "everyone");
    }
  });

  await t.test("who leaves a group, or is removed, is out", async () => {
    await choose(cat, "groups", "Trip", "Leave the group");
    await see(cat, "groups", "Trip", false);
    await waitFor("Cat to be gone", () => ann.evaluate(`${LOOK}, !${row("groups", "Trip")}.textContent.includes("${catName}")`), 40);
    await send(ann, "Trip (group)", "later.txt", "without cat");
    await see(ben, "inbox", "later.txt");
    await cat.evaluate(`document.getElementById("refresh").click()`);
    await waitFor("the check", () => cat.evaluate(`!document.getElementById("refresh").disabled`));
    assert.equal(await cat.evaluate(`${row("inbox", "later.txt")} === undefined`), true);
    await choose(ann, "groups", "Trip", "Delete the group");
    await see(ben, "groups", "Trip", false);
    await choose(ann, "contacts", benName, "Remove");
    await see(ann, "contacts", benName, false);
    await see(ben, "contacts", annName, false);
  });
});
