// Real Chromium tests over the DevTools Protocol; requires google-chrome on PATH.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { once } from "node:events";
import test from "node:test";

const publicRoot = new URL("../public/", import.meta.url);
const distRoot = new URL("../dist/", import.meta.url);
const assets = new Map();
for (const file of ["index.html", "link.js", "app.js", "link.css", "sharely-link-core.js", "sharely_link.wasm"]) {
  assets.set(file, await readFile(new URL(file === "sharely_link.wasm" ? file : file, file === "sharely_link.wasm" ? distRoot : publicRoot)));
}
const server = createServer((req, res) => {
  if (req.url.startsWith("/v1/public/links/")) {
    res.writeHead(404, { "content-type": "application/json" }).end("{}");
    return;
  }
  const file = req.url.startsWith("/l/") ? "index.html" : req.url.split("/").at(-1);
  const content = assets.get(file);
  if (!content) return res.writeHead(404).end();
  const types = { "index.html": "text/html", "link.js": "text/javascript", "app.js": "text/javascript", "link.css": "text/css", "sharely-link-core.js": "text/javascript", "sharely_link.wasm": "application/wasm" };
  res.writeHead(200, { "content-type": types[file] }).end(content);
});
server.listen(0, "127.0.0.1");
await once(server, "listening");
const base = `http://127.0.0.1:${server.address().port}`;
const chrome = spawn("google-chrome", ["--headless=new", "--no-sandbox", "--disable-gpu", "--disable-dev-shm-usage", "--remote-debugging-port=9222", "--user-data-dir=/tmp/sharely-cdp-test", "about:blank"], { stdio: "ignore" });
let wsUrl;
for (let i = 0; i < 100; i++) {
  try {
    const data = await fetch("http://127.0.0.1:9222/json/version");
    wsUrl = (await data.json()).webSocketDebuggerUrl;
    break;
  } catch { await new Promise((resolve) => setTimeout(resolve, 100)); }
}
if (!wsUrl) throw new Error("Chrome DevTools endpoint did not start");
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
const wsUrlForTarget = `ws://127.0.0.1:9222/devtools/page/${target.targetId}`;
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
  server.close();
});

for (const viewport of [{ name: "mobile", width: 390, height: 844, mobile: true }, { name: "desktop", width: 1440, height: 900, mobile: false }]) {
  test(`${viewport.name} Chromium shows responsive browser dashboard`, async () => {
    await cdp("Emulation.setDeviceMetricsOverride", { width: viewport.width, height: viewport.height, deviceScaleFactor: 1, mobile: viewport.mobile });
    const hash = "";
    await cdp("Page.navigate", { url: `${base}/l/${"a".repeat(32)}${hash}` });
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
