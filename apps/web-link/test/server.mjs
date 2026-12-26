// A real server for the browser tests, without email, and accounts on it.
import { spawn } from "node:child_process";
import { once } from "node:events";
import { createServer } from "node:net";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { waitFor } from "./browsers.mjs";

const repo = fileURLToPath(new URL("../../../", import.meta.url));
const bin = join(process.env.CARGO_TARGET_DIR ?? join(repo, "target"), "debug");
export const PASSWORD = "correct horse battery";

/// Fill the fields with these ids and press the button with id `button`.
export const fill = (browser, fields, button) => browser.evaluate(`(() => {
  for (const [id, value] of Object.entries(${JSON.stringify(fields)})) document.getElementById(id).value = value;
  document.getElementById("${button}").click();
})()`);
export const shown = (browser, id) => waitFor(id, () => browser.evaluate(
  `Boolean(document.getElementById("${id}")?.getClientRects().length)`), 40);

/// Make an account in this browser, and stay on its page.
export async function signUp(browser, base, username) {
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
      SHARELY_RATE_LIMITS: "off",
    },
  });
  t.after(() => server.kill("SIGTERM"));
  await waitFor("the server", async () => (await fetch(`${base}/l/nearby`)).ok, 60);
  return base;
}
