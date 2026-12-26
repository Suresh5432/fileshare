// Drives real browsers without dependencies: Chrome over the DevTools Protocol,
// Firefox over WebDriver BiDi, WebKitGTK through its Python bindings, and Safari over
// WebDriver. All return the same small interface.
import { spawn } from "node:child_process";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { once } from "node:events";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";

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
  // Browsers keep large blobs in temporary files, and leave them if they are killed.
  const temporary = join(root, "tmp");
  for (const folder of [profile, downloads, temporary]) await mkdir(folder);
  return { root, profile, downloads, env: { ...process.env, TMPDIR: temporary } };
}

async function stop(child, connection, root) {
  connection.close();
  child.kill("SIGTERM");
  await Promise.race([once(child, "exit"), sleep(3000)]);
  await rm(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
}

export async function openChrome({ onNewDocument } = {}) {
  const { root, profile, downloads, env } = await workspace();
  // Cold CI runners can take well over 20 seconds to start Chrome. A crash or a
  // spawn error ends the wait early, and Chrome's own complaints are kept.
  const child = spawn(process.env.CHROME_BIN ?? "google-chrome", [
    "--headless=new", "--no-sandbox", "--disable-gpu", "--disable-dev-shm-usage",
    "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank",
  ], { env, stdio: ["ignore", "ignore", "pipe"] });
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
  const { root, profile, downloads, env } = await workspace();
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
  ], { env, stdio: ["ignore", "ignore", "pipe"] });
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

/// WebKitGTK, the engine Safari is built on, through `webkit.py`.
export async function openWebKit() {
  const { root, profile, downloads, env } = await workspace();
  const child = spawn(process.env.PYTHON_BIN ?? "python3", [
    fileURLToPath(new URL("webkit.py", import.meta.url)), profile, downloads,
  ], { env, stdio: ["pipe", "pipe", "pipe"] });
  let log = "";
  let failed;
  const waiting = [];
  const fail = (reason) => {
    failed = new Error(`WebKit stopped: ${reason}\n${log.trim()}`);
    for (const { reject } of waiting.splice(0)) reject(failed);
  };
  child.stderr.on("data", (data) => { log = (log + data).slice(-4000); });
  child.on("error", (error) => fail(error.message));
  child.once("close", (code, signal) => fail(signal ?? `exit code ${code}`));
  // One command runs at a time, so answers arrive in order.
  createInterface({ input: child.stdout }).on("line", (line) => waiting.shift()?.resolve(JSON.parse(line)));
  const reply = () => new Promise((resolve, reject) => {
    if (failed) reject(failed);
    else waiting.push({ resolve, reject });
  });
  const send = async (command) => {
    const answer = reply();
    child.stdin.write(`${JSON.stringify(command)}\n`);
    const message = await answer;
    if (message.error) throw new Error(message.error);
    return message;
  };
  try {
    await reply();
  } catch (error) {
    await rm(root, { recursive: true, force: true });
    throw error;
  }
  return {
    downloads,
    navigate: (url) => send({ url }),
    evaluate: async (expression) =>
      JSON.parse((await send({ body: `return JSON.stringify(await (${expression})) ?? "null"` })).value),
    close: () => stop(child, { close: () => child.stdin.end() }, root),
  };
}

/// Safari itself, on a Mac where `safaridriver --enable` was run. It cannot be given
/// a profile or a download folder, so files arrive in the user's Downloads.
export async function openSafari() {
  const port = Number(process.env.SAFARIDRIVER_PORT ?? 4447);
  const child = spawn("safaridriver", ["-p", String(port)], { stdio: "ignore" });
  let spawnError;
  child.on("error", (error) => { spawnError = error; });
  const command = async (method, path, body) => {
    const response = await fetch(`http://127.0.0.1:${port}${path}`, {
      method, body: body && JSON.stringify(body), headers: { "content-type": "application/json" },
    });
    const { value } = await response.json();
    if (!response.ok) throw new Error(`${path}: ${value?.message ?? response.status}`);
    return value;
  };
  let session;
  try {
    await waitFor("safaridriver", async () => {
      if (spawnError) return true;
      return command("GET", "/status");
    });
    if (spawnError) throw spawnError;
    const start = () => command("POST", "/session", { capabilities: { alwaysMatch: { browserName: "safari" } } });
    // On a machine that has just booted, Safari can take longer to open than the 30
    // seconds safaridriver gives it. By then it is open, so a second try finds it.
    const { sessionId } = await start().catch((error) => {
      if (!error.message.includes("timed out")) throw error;
      return start();
    });
    session = `/session/${sessionId}`;
  } catch (error) {
    child.kill("SIGTERM");
    throw error;
  }
  return {
    downloads: join(homedir(), "Downloads"),
    navigate: (url) => command("POST", `${session}/url`, { url }),
    async evaluate(expression) {
      const { value, error } = await command("POST", `${session}/execute/async`, {
        script: `const done = arguments[arguments.length - 1];
          (async () => JSON.stringify(await (${expression})) ?? "null")()
            .then((value) => done({ value }), (error) => done({ error: String(error) }));`,
        args: [],
      });
      if (error) throw new Error(error);
      return JSON.parse(value);
    },
    async close() {
      await command("DELETE", session).catch(() => {});
      child.kill("SIGTERM");
    },
  };
}

/// Whether an element can be seen, once the account's screen that holds it is open.
export async function visible(browser, selector) {
  const turned = await browser.evaluate(`(() => {
    const screen = document.querySelector(${JSON.stringify(selector)})?.closest(".views[hidden]");
    if (screen) location.hash = screen.dataset.screen;
    return Boolean(screen);
  })()`);
  if (turned) await new Promise((resolve) => setTimeout(resolve, 150));
  return browser.evaluate(`Boolean(document.querySelector(${JSON.stringify(selector)})?.getClientRects().length)`);
}
