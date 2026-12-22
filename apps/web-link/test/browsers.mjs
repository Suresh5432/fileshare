// Drives real browsers without dependencies: Chrome over the DevTools Protocol,
// Firefox over WebDriver BiDi. Both return the same small interface.
import { spawn } from "node:child_process";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { once } from "node:events";
import { tmpdir } from "node:os";
import { join } from "node:path";

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/// Poll until `probe` returns something truthy.
export async function waitFor(what, probe, seconds = 20) {
  const deadline = Date.now() + seconds * 1000;
  let last;
  while (Date.now() < deadline) {
    try {
      const value = await probe();
      if (value) return value;
    } catch (error) {
      last = error;
    }
    await sleep(100);
  }
  throw new Error(`timed out waiting for ${what}${last ? `: ${last.message}` : ""}`);
}

async function connect(url) {
  const socket = new WebSocket(url);
  await new Promise((resolve, reject) => {
    socket.onopen = resolve;
    socket.onerror = () => reject(new Error(`cannot connect to ${url}`));
  });
  let next = 0;
  const pending = new Map();
  socket.onmessage = (event) => {
    const message = JSON.parse(event.data);
    pending.get(message.id)?.(message);
    pending.delete(message.id);
  };
  return {
    async send(method, params = {}, extra = {}) {
      const id = ++next;
      const reply = new Promise((resolve) => pending.set(id, resolve));
      socket.send(JSON.stringify({ id, method, params, ...extra }));
      const message = await reply;
      if (message.error) throw new Error(`${method}: ${message.message ?? message.error.message ?? message.error}`);
      return message.result;
    },
    close: () => socket.close(),
  };
}

async function workspace() {
  const root = await mkdtemp(join(process.env.SHARELY_BROWSER_TMP ?? tmpdir(), "sharely-browser-"));
  const profile = join(root, "profile");
  const downloads = join(root, "downloads");
  await mkdir(profile);
  await mkdir(downloads);
  return { root, profile, downloads };
}

async function stop(child, connection, root) {
  connection.close();
  child.kill("SIGTERM");
  await Promise.race([once(child, "exit"), sleep(3000)]);
  await rm(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
}

export async function openChrome({ onNewDocument } = {}) {
  const { root, profile, downloads } = await workspace();
  const child = spawn(process.env.CHROME_BIN ?? "google-chrome", [
    "--headless=new", "--no-sandbox", "--disable-gpu", "--disable-dev-shm-usage",
    "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank",
  ], { stdio: "ignore" });
  let spawnError;
  child.on("error", (error) => { spawnError = error; });
  const endpoint = await waitFor("Chrome", async () => {
    if (spawnError) return "failed";
    const [port, path] = (await readFile(join(profile, "DevToolsActivePort"), "utf8")).split("\n");
    return `ws://127.0.0.1:${port}${path}`;
  });
  if (spawnError) throw spawnError;
  const connection = await connect(endpoint);
  const { targetId } = await connection.send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await connection.send("Target.attachToTarget", { targetId, flatten: true });
  const page = (method, params) => connection.send(method, params, { sessionId });
  await page("Page.enable");
  if (onNewDocument) await page("Page.addScriptToEvaluateOnNewDocument", { source: onNewDocument });
  await connection.send("Browser.setDownloadBehavior", { behavior: "allow", downloadPath: downloads });
  return {
    downloads,
    navigate: (url) => page("Page.navigate", { url }),
    async evaluate(expression) {
      const { result, exceptionDetails } = await page("Runtime.evaluate", {
        expression, returnByValue: true, awaitPromise: true, userGesture: true,
      });
      if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
      return result.value;
    },
    setViewport: ({ width, height, mobile }) =>
      page("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile }),
    close: () => stop(child, connection, root),
  };
}

export async function openFirefox() {
  const { root, profile, downloads } = await workspace();
  await writeFile(join(profile, "user.js"), Object.entries({
    "browser.download.folderList": 2,
    "browser.download.dir": downloads,
    "browser.download.useDownloadDir": true,
    "browser.download.always_ask_before_handling_new_types": false,
    "browser.shell.checkDefaultBrowser": false,
    "datareporting.policy.dataSubmissionEnabled": false,
  }).map(([name, value]) => `user_pref(${JSON.stringify(name)}, ${JSON.stringify(value)});\n`).join(""));
  const child = spawn(process.env.FIREFOX_BIN ?? "firefox", [
    "--headless", "--no-remote", "--remote-debugging-port=0", "--profile", profile, "about:blank",
  ], { stdio: ["ignore", "ignore", "pipe"] });
  let log = "";
  let spawnError;
  child.on("error", (error) => { spawnError = error; });
  child.stderr.on("data", (data) => { log += data; });
  const base = await waitFor("Firefox", async () => {
    if (spawnError) return "failed";
    return /WebDriver BiDi listening on (ws:\/\/\S+)/.exec(log)?.[1];
  }, 60);
  if (spawnError) throw spawnError;
  const connection = await connect(`${base}/session`);
  await connection.send("session.new", { capabilities: {} });
  const { contexts: [{ context }] } = await connection.send("browsingContext.getTree", {});
  return {
    downloads,
    navigate: (url) => connection.send("browsingContext.navigate", { context, url, wait: "complete" }),
    async evaluate(expression) {
      // Results travel as JSON, so both browsers hand back plain values.
      const reply = await connection.send("script.evaluate", {
        expression: `(async () => JSON.stringify(await (${expression})) ?? "null")()`,
        target: { context }, awaitPromise: true, userActivation: true,
      });
      if (reply.type === "exception") throw new Error(reply.exceptionDetails.text);
      return JSON.parse(reply.result.value);
    },
    close: () => stop(child, connection, root),
  };
}
