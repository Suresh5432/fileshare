// A real server for the browser tests, without email, and accounts on it.
import { spawn } from "node:child_process";
import { once } from "node:events";
import { createServer } from "node:net";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { visible, waitFor } from "./browsers.mjs";

const repo = fileURLToPath(new URL("../../../", import.meta.url));
const bin = join(process.env.CARGO_TARGET_DIR ?? join(repo, "target"), "debug");
export const PASSWORD = "correct horse battery";

/// Fill the fields with these ids and press the button with id `button`.
export const fill = (browser, fields, button) => browser.evaluate(`(() => {
  for (const [id, value] of Object.entries(${JSON.stringify(fields)})) document.getElementById(id).value = value;
  document.getElementById("${button}").click();
})()`);
export const shown = (browser, id) => waitFor(id, () => visible(browser, `#${id}`), 40);

/// Make an account in this browser, and stay on its page.
/// Files from chats wait for a click unless `files`, which is not the usual.
export async function signUp(browser, base, username, { files = false } = {}) {
  await browser.navigate(`${base}/privacy`);
  await waitFor("the storage", () => browser.evaluate(`location.pathname === "/privacy" && (localStorage.setItem("sharely-chat-prefs", '{"files":${files}}'), true)`));
  await browser.navigate(`${base}/l/dashboard`);
  await shown(browser, "signin-form");
  await browser.evaluate(`[...document.querySelectorAll("button")].find((one) => one.textContent === "Create account").click()`);
  await shown(browser, "create-form");
  await fill(browser, { contact: `${username}@example.com`, username, password: PASSWORD }, "create");
  await shown(browser, "dashboard");
}

/// Start a server that stops with the test, and return its address.
export async function startServer(t) {
  const probe = createServer().listen(0, "127.0.0.1");
  await once(probe, "listening");
  const base = `http://127.0.0.1:${probe.address().port}`;
  probe.close();
  const server = spawn(join(bin, "sharely-server"), [], {
    cwd: repo,
    stdio: "ignore",
    env: {
      ...process.env,
      DATABASE_URL: process.env.TEST_DATABASE_URL,
      LISTEN_ADDR: base.slice("http://".length),
      SHARELY_WEB_LINK_DIR: join(repo, "apps/web-link/dist"),
      // Publishes the home page too.
      SHARELY_SUPPORT_EMAIL: "support@example.com",
      SHARELY_RATE_LIMITS: "off",
    },
  });
  t.after(() => server.kill("SIGTERM"));
  await waitFor("the server", async () => (await fetch(`${base}/l/nearby`)).ok, 60);
  return base;
}

/// In the page: press whoever the list on Send calls `label`. True once they are chosen.
export const pressRecipient = (label) => `(() => {
  const one = [...document.querySelectorAll("#send-to button")].find((button) => button.children[1].textContent === ${JSON.stringify(label)});
  if (one?.getAttribute("aria-pressed") === "true") return true;
  one?.click();
  return false;
})()`;
/// In the page: who gets the next file.
export const goesTo = `(document.querySelector("#goes-to strong")?.textContent ?? "nobody")`;

/// In the page: open the menu of the row `row` and press `label` in it. True once pressed.
export const pressInMenu = (row, label) => `(() => {
  const item = [...document.querySelectorAll('.menu.placed [role^="menuitem"]')].find((one) => (one.querySelector(".menu-switch") ?? one).textContent === ${JSON.stringify(label)});
  if (item) { item.click(); return true; }
  if (!document.querySelector(".menu")) document.querySelector(${JSON.stringify(row)})?.querySelector(".menu-button").click();
  return false;
})()`;

/// In the page: keep what is copied from now on in `window.copied`.
export const watchCopies = `navigator.clipboard.writeText = async (text) => { window.copied = text; }, window.copied = null`;
/// Copy the link of the row `row` from its menu, and return it.
export async function copyLink(browser, row) {
  await browser.evaluate(watchCopies);
  await waitFor("Copy link", () => browser.evaluate(pressInMenu(row, "Copy link")), 40);
  await waitFor("the menu to close", () => browser.evaluate(`!document.querySelector(".menu")`));
  return waitFor("the copied link", () => browser.evaluate(`window.copied`));
}
/// Hold the picture `from` shows at `selector` in front of `browser`'s camera.
export async function holdUp(browser, from, selector) {
  const picture = await from.evaluate(`document.querySelector(${JSON.stringify(selector)}).toDataURL()`);
  await browser.evaluate(`(async () => {
    const bytes = Uint8Array.from(atob(${JSON.stringify(picture.split(",")[1])}), (one) => one.charCodeAt(0));
    const image = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
    navigator.mediaDevices.getUserMedia = async () => {
      const scene = Object.assign(document.createElement("canvas"), { width: 1280, height: 960 });
      const paint = scene.getContext("2d");
      const draw = () => {
        paint.fillStyle = "#8a8f98";
        paint.fillRect(0, 0, 1280, 960);
        paint.setTransform(1, 0.08, -0.06, 1, 340, 120);
        paint.drawImage(image, 0, 0, 640, 640);
        paint.resetTransform();
      };
      draw();
      window.drawing = setInterval(draw, 100);
      window.camera = scene.captureStream(10);
      return window.camera;
    };
  })()`);
}

/// Choose a picture, a data address, in the file field `id`.
export const choosePicture = (browser, id, picture) => browser.evaluate(`(() => {
  const bytes = Uint8Array.from(atob(${JSON.stringify(picture.split(",")[1])}), (one) => one.charCodeAt(0));
  const files = new DataTransfer();
  files.items.add(new File([bytes], "code.png", { type: "image/png" }));
  const input = document.getElementById(${JSON.stringify(id)});
  input.files = files.files;
  input.dispatchEvent(new Event("change", { bubbles: true }));
})()`);
