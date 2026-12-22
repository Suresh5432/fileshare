// Real Chromium tests over the DevTools Protocol; requires google-chrome on PATH.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { once } from "node:events";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

const css = await readFile(new URL("../public/link.css", import.meta.url), "utf8");
const fixture = `<!doctype html><meta name="viewport" content="width=device-width,initial-scale=1"><style>${css}</style>
<main class="card" id="app"><p class="brand">Sharely</p><h1>Web account</h1>
<p class="meta">Sign in with a device seed or create a new browser device.</p>
<label>Server URL<input id="server" value="https://sharely.example"></label>
<label>Device seed (hex, 128 characters)<input id="seed"></label>
<button id="create">Create browser device</button><button id="signin">Sign in</button>
<section id="dashboard" hidden></section></main>`;
const server = createServer((req, res) => {
  if (!req.url.startsWith("/l/")) return res.writeHead(404).end();
  res.writeHead(200, { "content-type": "text/html" }).end(fixture);
});
server.listen(0, "127.0.0.1");
await once(server, "listening");
const base = `http://127.0.0.1:${server.address().port}`;
const profile = await mkdtemp(join(tmpdir(), "sharely-cdp-test-"));
const chrome = spawn("google-chrome", ["--headless=new", "--no-sandbox", "--disable-gpu", "--disable-dev-shm-usage", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
// Keep Chrome's own complaints, so a failed start says why.
let chromeErrors = "";
chrome.stderr.on("data", (chunk) => { chromeErrors = (chromeErrors + chunk).slice(-4000); });
let exited = null;
chrome.once("exit", (code, signal) => { exited = { code, signal }; });
let wsUrl;
let port;
// A cold CI runner can take well over 10 seconds to start Chrome; a crash ends the wait early.
for (let i = 0; i < 600 && !exited; i++) {
  try {
    const [portLine] = (await readFile(join(profile, "DevToolsActivePort"), "utf8")).split("\n");
    port = Number(portLine);
    const data = await fetch(`http://127.0.0.1:${port}/json/version`);
    wsUrl = (await data.json()).webSocketDebuggerUrl;
    break;
  } catch { await new Promise((resolve) => setTimeout(resolve, 100)); }
}
if (!wsUrl) {
  chrome.kill("SIGTERM");
  await rm(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
  const how = exited ? `Chrome exited (code ${exited.code}, signal ${exited.signal})` : "Chrome did not open its DevTools port within 60 seconds";
  throw new Error(`Chrome DevTools endpoint did not start: ${how}\n${chromeErrors}`);
}
const browserWs = new WebSocket(wsUrl);
await new Promise((resolve, reject) => { browserWs.onopen = resolve; browserWs.onerror = reject; });
const createId = 1;
const targetReply = new Promise((resolve) => {
  browserWs.onmessage = (event) => {
    const message = JSON.parse(event.data);
    if (message.id === createId) resolve(message.result);
  };
});
browserWs.send(JSON.stringify({ id: createId, method: "Target.createTarget", params: { url: "about:blank" } }));
const target = await targetReply;
const wsUrlForTarget = `ws://127.0.0.1:${port}/devtools/page/${target.targetId}`;
const ws = new WebSocket(wsUrlForTarget);
await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; });
let seq = 0;
const pending = new Map();
ws.onmessage = (event) => {
  const message = JSON.parse(event.data);
  if (message.id && pending.has(message.id)) { pending.get(message.id)(message); pending.delete(message.id); }
};
async function cdp(method, params = {}) {
  const id = ++seq;
  const result = new Promise((resolve) => pending.set(id, resolve));
  ws.send(JSON.stringify({ id, method, params }));
  const message = await result;
  if (message.error) throw new Error(message.error.message);
  return message.result;
}
await cdp("Page.enable");
await cdp("Runtime.enable");
await cdp("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });

test.after(async () => {
  ws.close();
  chrome.kill("SIGTERM");
  await Promise.race([once(chrome, "exit"), new Promise((resolve) => setTimeout(resolve, 1500))]);
  server.close();
  await rm(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
});

for (const viewport of [{ name: "mobile", width: 390, height: 844, mobile: true }, { name: "desktop", width: 1440, height: 900, mobile: false }]) {
  test(`${viewport.name} Chromium shows responsive browser dashboard`, async () => {
    await cdp("Emulation.setDeviceMetricsOverride", { width: viewport.width, height: viewport.height, deviceScaleFactor: 1, mobile: viewport.mobile });
    await cdp("Page.navigate", { url: `${base}/l/dashboard` });
    const expression = `(() => ({ heading: document.querySelector('h1').textContent, server: document.querySelector('#server').getBoundingClientRect().width, seed: document.querySelector('#seed').getBoundingClientRect().width, dashboardHidden: document.querySelector('#dashboard').hidden, width: document.querySelector('.card').getBoundingClientRect().width, viewport: innerWidth, overflow: document.documentElement.scrollWidth > innerWidth }))()`;
    let state;
    for (let attempt = 0; attempt < 50; attempt++) {
      const evaluated = await cdp("Runtime.evaluate", { expression, returnByValue: true });
      state = evaluated.result.value;
      if (state?.heading === "Web account") break;
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
    assert.equal(state.heading, "Web account");
    assert.ok(state.server > 0);
    assert.ok(state.seed > 0);
    assert.equal(state.dashboardHidden, true);
    assert.ok(state.width <= state.viewport);
    assert.equal(state.overflow, false);
  });
}
