// The built pages as the server reads them, before any script runs.
// Build first: scripts/build-web-link.sh.
import assert from "node:assert/strict";
import { readFile, readdir } from "node:fs/promises";
import test from "node:test";
import { offered, thisDevice } from "../src/lib/downloads.js";

const dist = new URL("../dist/", import.meta.url);
const files = await readdir(dist);
const pages = Object.fromEntries(await Promise.all(
  ["home", "dashboard", "nearby", "index", "privacy", "support", "delete"].map(async (name) =>
    // React separates neighbouring pieces of text with empty comments.
    [name, (await readFile(new URL(`${name}.html`, dist), "utf8")).replaceAll("<!-- -->", "")])));

test("every page has its text and loads only files the server serves", () => {
  for (const [name, html] of Object.entries(pages)) {
    assert.match(html, /<h1[^>]*>[^<]+/, name);
    const loaded = [...html.matchAll(/(?:src|href)="\/l\/assets\/([^"]+)"/g)].map(([, file]) => file);
    assert.ok(loaded.length >= 2, name);
    for (const file of loaded) {
      // The names the server accepts, and keeps for a year: their hash changes with them.
      assert.match(file, /^[\w-]+-[\w-]{8}\.(js|css|svg)$/);
      assert.ok(files.includes(file), `${name} loads ${file}`);
    }
  }
});

test("no page needs what the Content-Security-Policy blocks", () => {
  for (const [name, html] of Object.entries(pages)) {
    assert.doesNotMatch(html, /\sstyle="|<style|\son\w+="|<script(?![^>]*\ssrc=)/, name);
    assert.doesNotMatch(html, /(?:src|href)="(?:https?:|\/\/|data:)/, name);
  }
});

test("the home, privacy and support pages carry what the operator publishes", () => {
  for (const link of ["/l/dashboard", "/privacy", "/support", "/account/delete"]) {
    assert.ok(pages.home.includes(`href="${link}"`), link);
  }
  assert.ok(!pages.home.includes("/l/nearby"));
  for (const name of ["home", "privacy", "support"]) {
    assert.ok(pages[name].includes('href="mailto:{{SUPPORT_EMAIL}}"'), name);
    assert.ok(pages[name].includes('<meta name="support-email" content="{{SUPPORT_EMAIL}}">'), name);
  }
  assert.ok(pages.privacy.includes("up to {{BACKUP_DAYS}} days"));
  // The server fills in no others.
  for (const name of ["dashboard", "nearby", "index", "delete"]) assert.ok(!pages[name].includes("{{"), name);
});

test("the deletion page explains and asks, and the others say they need JavaScript", () => {
  assert.ok(pages.delete.includes("Delete your account"));
  assert.match(pages.delete, /<input(?=[^>]*name="contact")[^>]*\srequired/);
  for (const name of ["dashboard", "nearby", "index", "delete"]) assert.match(pages[name], /<noscript>/, name);
});

test("every device is named on the home page, and only plain file names are offered", () => {
  for (const device of ["android", "windows", "mac", "iphone", "linux"]) assert.ok(pages.home.includes(`data-device="${device}"`), device);
  assert.deepEqual(offered({
    android: { file: "sharely-0.2.0.apk", version: "0.2.0", bytes: 43 },
    windows: { file: "../secret" }, mac: { file: "//elsewhere.example/x" }, linux: null,
  }), { android: { url: "/download/sharely-0.2.0.apk", version: "0.2.0", bytes: 43 } });
});

test("a browser is told which download is for its own device", () => {
  const of = (userAgent, maxTouchPoints = 0) => thisDevice({ userAgent, maxTouchPoints });
  assert.equal(of("Mozilla/5.0 (Linux; Android 14; I2012) Chrome/140"), "android");
  assert.equal(of("Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X)"), "iphone");
  assert.equal(of("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)", 5), "iphone");
  assert.equal(of("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)"), "mac");
  assert.equal(of("Mozilla/5.0 (Windows NT 10.0; Win64; x64)"), "windows");
  assert.equal(of("Mozilla/5.0 (X11; Linux x86_64)"), "linux");
});
