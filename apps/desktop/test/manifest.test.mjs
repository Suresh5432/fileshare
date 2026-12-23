import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

const script = fileURLToPath(new URL("../../../scripts/desktop-update-manifest.mjs", import.meta.url));
const run = (...args) => promisify(execFile)(process.execPath, [script, ...args]);

test("the update manifest names a signed package for each system", async (t) => {
  const folder = await mkdtemp(join(tmpdir(), "sharely-manifest-"));
  t.after(() => rm(folder, { recursive: true, force: true }));
  const base = "https://example.org/desktop/";
  await writeFile(join(folder, "Sharely.app.tar.gz"), "mac");
  await writeFile(join(folder, "Sharely.app.tar.gz.sig"), "mac signature\n");
  await writeFile(join(folder, "Sharely_0.2.0_x64-setup.exe"), "windows");
  await assert.rejects(run("0.2.0", folder, base), /sig/, "unsigned");
  await writeFile(join(folder, "Sharely_0.2.0_x64-setup.exe.sig"), "windows signature");
  const manifest = JSON.parse((await run("0.2.0", folder, base)).stdout);
  assert.equal(manifest.version, "0.2.0");
  assert.deepEqual(manifest.platforms["darwin-x86_64"], manifest.platforms["darwin-aarch64"]);
  assert.deepEqual(manifest.platforms["windows-x86_64"], {
    signature: "windows signature",
    url: "https://example.org/desktop/Sharely_0.2.0_x64-setup.exe",
  });
  await assert.rejects(run("0.2.0", folder, "http://example.org"), /usage/);
});
