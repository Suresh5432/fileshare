// Write what the desktop app reads to find a new version (Tauri's updater format).
//
//   node scripts/desktop-update-manifest.mjs <version> <folder> <base URL>
//
// <folder> holds the update packages and their .sig files. They are to be served below
// <base URL>, next to the printed JSON.
import { readdir, readFile } from "node:fs/promises";
import { join } from "node:path";

const [version, folder, base] = process.argv.slice(2);
if (!/^\d+\.\d+\.\d+$/.test(version ?? "") || !folder || !base?.startsWith("https://")) {
  console.error("usage: desktop-update-manifest.mjs <x.y.z> <folder> <https base URL>");
  process.exit(2);
}

const names = await readdir(folder);
async function platform(ending) {
  const found = names.filter((name) => name.endsWith(ending));
  if (found.length !== 1) throw new Error(`expected one *${ending} in ${folder}, found ${found.length}`);
  const signature = (await readFile(join(folder, `${found[0]}.sig`), "utf8")).trim();
  if (!signature) throw new Error(`${found[0]}.sig is empty`);
  return { signature, url: `${base.replace(/\/$/, "")}/${encodeURIComponent(found[0])}` };
}

// One build of the Mac app is for both kinds of processor.
const mac = await platform(".app.tar.gz");
const windows = await platform("-setup.exe");
// An app installed from the package updates from one, and an AppImage from an AppImage.
const appimage = await platform(".AppImage");
const deb = await platform(".deb");
console.log(JSON.stringify({
  version,
  pub_date: new Date().toISOString(),
  platforms: {
    "darwin-aarch64": mac, "darwin-x86_64": mac, "windows-x86_64": windows,
    "linux-x86_64": appimage, "linux-x86_64-appimage": appimage, "linux-x86_64-deb": deb,
  },
}, null, 2));
