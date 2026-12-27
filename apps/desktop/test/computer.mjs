// A computer with the desktop app on it, for the tests: the real app logic behind the screens
// in Chrome, and a server for it.
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { openChrome, waitFor } from "../../web-link/test/browsers.mjs";

export const databaseUrl = process.env.TEST_DATABASE_URL;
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
export async function computer(t, work, name) {
  const app = spawn(join(bin, "examples", "serve"), [join(work, name), name], { stdio: ["ignore", "pipe", "inherit"] });
  t.after(() => app.kill("SIGTERM"));
  const [line] = await Promise.race([
    once(app.stdout, "data"),
    once(app, "exit").then(() => { throw new Error(`${name} did not start`); }),
  ]);
  const browser = await openChrome();
  t.after(async () => {
    if (process.env.SHARELY_SHOTS) await writeFile(join(process.env.SHARELY_SHOTS, `last-${name}.png`), await browser.screenshot()).catch(() => {});
    await browser.close();
  });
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
          [each.innerText, each.ariaLabel].includes(${text(label)}) && !each.disabled &&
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

/// A server, and a folder for what the computers keep: `{ base, work }`.
export async function start(t) {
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
  return { base, work };
}
