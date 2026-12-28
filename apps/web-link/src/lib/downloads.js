// The apps offered for download. The operator puts the files in `/download/`, with
// `apps.json` beside them saying what is there (scripts/publish-downloads.sh):
//   { "android": { "file": "sharely-0.2.0.apk", "version": "0.2.0", "bytes": 43000000 }, … }
const FOLDER = "/download/";

/// The kind of device this browser runs on.
export function thisDevice({ userAgent = "", maxTouchPoints = 0 } = globalThis.navigator ?? {}) {
  if (/android/i.test(userAgent)) return "android";
  // An iPad says it is a Mac, but no Mac has a touch screen.
  if (/iphone|ipad|ipod/i.test(userAgent) || (/macintosh/i.test(userAgent) && maxTouchPoints > 1)) return "iphone";
  if (/windows/i.test(userAgent)) return "windows";
  if (/macintosh/i.test(userAgent)) return "mac";
  return /linux|x11/i.test(userAgent) ? "linux" : null;
}

/// What `apps.json` offers, by device. Only plain file names are taken from it.
export function offered(list) {
  const apps = {};
  for (const [device, app] of Object.entries(list ?? {})) {
    if (!/^[\w][\w.-]*$/.test(app?.file ?? "")) continue;
    apps[device] = { url: FOLDER + app.file, version: String(app.version ?? ""), bytes: Number(app.bytes) || 0 };
  }
  return apps;
}

/// Nothing is offered where the operator published nothing.
export async function loadDownloads() {
  const answer = await fetch(`${FOLDER}apps.json`, { cache: "no-cache" });
  return answer.ok ? offered(await answer.json()) : {};
}
