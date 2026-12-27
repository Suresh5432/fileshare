// The profile end to end, like people.test.mjs. Skipped without TEST_DATABASE_URL.
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import test from "node:test";
import { openChrome, waitFor } from "./browsers.mjs";
import { fill, pressInMenu, pressRecipient, shown, signUp, startServer } from "./server.mjs";

const skip = !process.env.TEST_DATABASE_URL && "TEST_DATABASE_URL is not set";
const text = (browser, selector) => browser.evaluate(`document.querySelector(${JSON.stringify(selector)})?.textContent ?? ""`);
const says = (browser, selector, wanted) => waitFor(`${wanted} in ${selector}`, async () => (await text(browser, selector)).includes(wanted), 40);
const click = (browser, selector) => waitFor(selector, () => browser.evaluate(`(() => {
  const button = document.querySelector(${JSON.stringify(selector)});
  if (!button || button.disabled) return false;
  button.click();
  return true;
})()`), 40);

test("a profile shows its picture to friends, and counts what is sent and received", { skip }, async (t) => {
  const base = await startServer(t);
  const [ann, ben] = await Promise.all([1, 2].map(() => openChrome({ onNewDocument: "delete window.showSaveFilePicker" })));
  t.after(() => Promise.all([ann, ben].map((browser) => browser.close())));
  const [annName, benName] = ["ann", "ben"].map((name) => `${name}-${randomBytes(5).toString("hex")}`);
  await Promise.all([signUp(ann, base, annName), signUp(ben, base, benName)]);

  // The home page does not ask someone signed in to sign in.
  await ann.navigate(`${base}/`);
  await says(ann, "#account-link", "My account");

  // The picture is kept, and shown in the account and to a friend.
  await ann.navigate(`${base}/l/profile`);
  await says(ann, "#profile-name", annName);
  await says(ann, "#profile-since", String(new Date().getFullYear()));
  // The settings are a part of the profile.
  assert.equal(await ann.evaluate(`document.querySelector(".tabs").textContent.includes("Settings")`), false);
  await click(ann, "#edit-profile");
  await waitFor("the settings, from the top", () => ann.evaluate(`scrollY === 0 && document.getElementById("pictures")?.getClientRects().length > 0`));
  await shown(ann, "usage");
  await waitFor("the pictures", () => ann.evaluate(`document.querySelectorAll(".picture-grid svg").length === 40`));
  await click(ann, `[aria-label="Fox"]`);
  await says(ann, "#status", "Your picture was changed.");
  await ann.navigate(`${base}/l/dashboard`);
  await shown(ann, "dashboard");
  await waitFor("the picture", () => ann.evaluate(`Boolean(document.querySelector("#profile-link svg"))`));
  await fill(ann, { person: benName }, "ask");
  await ben.evaluate(`document.dispatchEvent(new Event("visibilitychange"))`);
  await waitFor("Ann's picture", () => ben.evaluate(`document.dispatchEvent(new Event("visibilitychange")), Boolean(document.querySelector("#requests svg"))`), 40);
  await click(ben, "#requests .accept");

  await waitFor("Ben among the recipients", () => ann.evaluate(`(() => {
    document.dispatchEvent(new Event("visibilitychange"));
    if (!${pressRecipient(benName)}) return false;
    const files = new DataTransfer();
    files.items.add(new File([new Uint8Array(3_000_000)], "secret-name.bin"));
    document.getElementById("file").files = files.files;
    document.getElementById("send").click();
    return true;
  })()`), 40);
  await waitFor("the file to be sent", () => ann.evaluate(`document.body.textContent.includes("Sent secret-name.bin")`), 40);
  await waitFor("the file to arrive", () => ben.evaluate(`document.dispatchEvent(new Event("visibilitychange")), Boolean(document.querySelector("#inbox li"))`), 40);
  await waitFor("Save file", () => ben.evaluate(pressInMenu("#inbox li", "Save file")), 40);
  await waitFor("the file to be saved", () => ben.evaluate(`document.body.textContent.includes("secret-name.bin is in your downloads")`), 40);

  // Both keep the file with the other's name, also after a reload, and not in the clear.
  const listed = async () => {
    assert.match(await text(ann, "#sent-files li"), new RegExp(`secret-name\\.bin.*To ${benName}.*Today`));
    assert.match(await text(ben, "#received-files li"), new RegExp(`secret-name\\.bin.*From ${annName}.*Today`));
    assert.equal(await text(ann, "#received-files li"), "");
  };
  await says(ann, "#sent-files", "secret-name.bin");
  await says(ben, "#received-files", "secret-name.bin");
  await listed();
  await ann.navigate("about:blank");
  await ben.navigate("about:blank");
  await ann.navigate(`${base}/l/dashboard#send-view`);
  await ben.navigate(`${base}/l/dashboard#receive`);
  await says(ann, "#sent-files", "secret-name.bin");
  await says(ben, "#received-files", "secret-name.bin");
  await listed();
  // Home lists it too, though it moved before this page was opened.
  assert.match(await text(ann, "#history-list li"), new RegExp(`secret-name\\.bin.*Sent to ${benName}.*Complete`));
  assert.match(await text(ben, "#history-list li"), new RegExp(`secret-name\\.bin.*Received from ${annName}.*Complete`));
  assert.equal(await ann.evaluate(`Object.keys(localStorage).some((key) => key.startsWith("sharely-files-"))
    && !JSON.stringify(localStorage).includes("secret-name")`), true);
  await waitFor("Clear history", () => ann.evaluate(pressInMenu("#sent-files", "Clear history")), 40);
  await click(ann, "#sent-files .clear-files");
  await says(ann, "#sent-files", "Nothing sent yet.");
  await waitFor("the list to be gone", () => ann.evaluate(`!Object.keys(localStorage).some((key) => key.startsWith("sharely-files-"))`));

  await Promise.all([ann, ben].map((browser) => browser.navigate(`${base}/l/dashboard#home`)));
  // The old address leads to the same place.
  await Promise.all([ann, ben].map((browser) => browser.navigate(`${base}/l/profile`)));
  await says(ann, "#total-sent .total", "1 file");
  await says(ann, "#total-received .total", "0 files");
  await says(ben, "#total-received .total", "1 file");
  await says(ben, "#profile-history li", "Received");
  assert.match(await text(ann, "#profile-history li"), /^Sent · (2\.9|3\.0) MB/);
  assert.ok(!(await text(ann, '.views[data-screen="profile"]')).includes("secret-name"));

  await click(ann, "#profile-history .segmented button:last-of-type");
  await says(ann, "#profile-history", "Nothing here yet");
  await click(ann, "#profile-history .segmented button:first-of-type");
  await click(ann, "#clear-history");
  await says(ann, "#clear-history", "Press again");
  await click(ann, "#clear-history");
  await says(ann, "#total-sent .total", "0 files");
});
