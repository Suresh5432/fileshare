import { useEffect, useState } from "react";
import { loadDownloads, thisDevice } from "../lib/downloads.js";

const DEVICES = [
  { id: "android", name: "Android", about: "Android 8 or newer.", file: "Download for Android",
    first: "Open the downloaded file. Android asks once whether your browser may install apps." },
  { id: "windows", name: "Windows", about: "Windows 10 or 11.", file: "Download for Windows",
    first: "Windows does not know the maker of this app yet, and may say so. Choose More info, then Run anyway." },
  { id: "mac", name: "Mac", about: "macOS 11 or newer, Apple or Intel.", file: "Download for Mac",
    first: "Drag Sharely to Applications and open it. If macOS stops it, allow it in System Settings, under Privacy & Security." },
  { id: "iphone", name: "iPhone and iPad", about: "Works in Safari, nothing to install.", web: true,
    first: "To keep it at hand, press Share in Safari, then Add to Home Screen." },
  { id: "linux", name: "Linux", about: "Ubuntu 22.04, Debian 12 or newer. The AppImage runs on most others.", web: true,
    file: "Download for Ubuntu and Debian", others: { "linux-appimage": "AppImage for other Linux" },
    first: "Open the downloaded file to install it. An AppImage first needs permission to run, in its file properties." },
];

const megabytes = (bytes) => (bytes ? `${Math.max(1, Math.round(bytes / 1e6))} MB` : "");

/// Every device and how it gets Sharely, the visitor's own first.
export function Downloads() {
  const [apps, setApps] = useState(null);
  const [here, setHere] = useState(null);
  useEffect(() => {
    setHere(thisDevice());
    loadDownloads().then(setApps, () => setApps({}));
  }, []);
  const devices = [...DEVICES].sort((a, b) => (b.id === here) - (a.id === here));
  return (
    <section className="wrap section" id="download">
      <div className="panel section-head">
        <h2>Get Sharely on your devices</h2>
        <p className="lead">Free, for everything you own. Sign in with the same account and they find each other.</p>
      </div>
      <ul className="downloads">
        {devices.map(({ id, name, about, file, others = {}, first, web }) => {
          const app = apps?.[id];
          return (
            <li key={id} className="panel download" data-device={id}>
              <div>
                <h3>{name}{id === here && <span className="badge">This device</span>}</h3>
                <p>{about}</p>
              </div>
              {app && <a className="button" href={app.url} download>{file}</a>}
              {Object.entries(others).map(([kind, label]) => apps?.[kind] && (
                <a key={kind} className="button ghost" href={apps[kind].url} download>{label}</a>
              ))}
              {web && <a className="button ghost" href="/l/dashboard">Open in the browser</a>}
              {!web && !app && <p className="soon">{apps ? "Coming soon" : "Checking…"}</p>}
              {app && <p className="note">{[app.version && `Version ${app.version}`, megabytes(app.bytes)].filter(Boolean).join(" · ")}</p>}
              {first && (app || (web && !file)) && <p className="note">{first}</p>}
            </li>
          );
        })}
      </ul>
    </section>
  );
}
