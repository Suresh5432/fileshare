// The built pages as the server reads them, before any script runs.
// Build first: scripts/build-web-link.sh.
import assert from "node:assert/strict";
import { readFile, readdir } from "node:fs/promises";
import test from "node:test";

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
