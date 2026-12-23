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
  // Cold CI runners can take well over 20 seconds to start Chrome. A crash or a
  // spawn error ends the wait early, and Chrome's own complaints are kept.
  const child = spawn(process.env.CHROME_BIN ?? "google-chrome", [
    "--headless=new", "--no-sandbox", "--disable-gpu", "--disable-dev-shm-usage",
    "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank",
  ], { stdio: ["ignore", "ignore", "pipe"] });
  let log = "";
  let spawnError;
  let exited = null;
  child.stderr.on("data", (data) => { log = (log + data).slice(-4000); });
  child.on("error", (error) => { spawnError = error; });
  child.once("exit", (code, signal) => { exited = { code, signal }; });
  const details = () => [
    spawnError ? `spawn failed: ${spawnError.message}` : exited ? `Chrome exited with code ${exited.code}, signal ${exited.signal}` : "",
    log.trim(),
  ].filter(Boolean).join("\n");
  let endpoint;
  try {
    endpoint = await waitFor("Chrome", async () => {
      if (spawnError || exited) return "stopped";
      const [port, path] = (await readFile(join(profile, "DevToolsActivePort"), "utf8")).split("\n");
      return `ws://127.0.0.1:${port}${path}`;
    }, 60);
  } catch (error) {
    child.kill("SIGTERM");
    await rm(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
    throw new Error(`${error.message}\n${details()}`);
  }
  if (endpoint === "stopped") {
    await rm(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
    throw new Error(`Chrome did not start\n${details()}`);
  }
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
    screenshot: async () => Buffer.from((await page("Page.captureScreenshot")).data, "base64"),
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
