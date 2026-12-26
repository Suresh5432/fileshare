import { useEffect, useState } from "react";
import { Check } from "../components/Icons.jsx";
import { describeLink, downloadLink, failureText } from "../lib/download.js";
import { LinkError, formatBytes, parseLink } from "../lib/sharely-link-core.js";

const CHECKING = { phase: "checking", name: "Shared file", detail: "Checking the link…" };

function available({ size_bytes: size, expires_at: until }) {
  const expires = new Date(until);
  return `${formatBytes(size)} · available until ${Number.isNaN(expires.getTime()) ? until : expires.toLocaleDateString()}`;
}

/// What the page's address leads to: a file to download, or why there is none.
async function openLink() {
  let link;
  try {
    link = parseLink(location.pathname, location.hash);
  } catch (error) {
    return { phase: "broken", detail: "", error: error instanceof LinkError ? error.message : "This link is not valid." };
  }
  document.title = `${link.name} · Sharely`;
  const meta = await describeLink(link);
  if (!meta) {
    return {
      phase: "gone", name: "Link unavailable", detail: "",
      error: "This link has expired, was removed, or has reached its download limit.",
    };
  }
  return { phase: "ready", name: link.name, detail: available(meta), link, meta };
}

export default function LinkDownload() {
  const [page, setPage] = useState(CHECKING);
  const [status, setStatus] = useState({ text: "", error: false });
  // Chunks decrypted so far, of all: `null` until the download starts.
  const [progress, setProgress] = useState(null);
  const [state, setState] = useState("idle");

  useEffect(() => {
    openLink()
      .catch(() => ({ phase: "broken", error: "Something went wrong loading this link. Please try again." }))
      .then(({ error, ...found }) => {
        setPage((page) => ({ ...page, ...found }));
        if (error) setStatus({ text: error, error: true });
      });
  }, []);

  const download = async () => {
    setState("busy");
    setStatus({ text: "Preparing…", error: false });
    try {
      await downloadLink({
        link: page.link,
        meta: page.meta,
        onProgress: (done, total) => {
          setProgress(done / total);
          setStatus({ text: `Decrypting… ${done} of ${total}`, error: false });
        },
      });
      setStatus({ text: "Done. The file was decrypted on this device.", error: false });
      setState("done");
    } catch (error) {
      setState("idle");
      if (error?.name === "AbortError") setStatus({ text: "", error: false });
      else setStatus({ text: failureText(error), error: true });
    }
  };

  return (
    <main className={`card${status.error ? " is-error" : ""}${state === "done" ? " is-done" : ""}`} aria-live="polite">
      <p className="brand"><a href="/">Sharely</a></p>
      <div id="state-icon" className="state-icon" aria-hidden="true">{status.error ? "!" : "↗"}<Check /></div>
      <h1 id="name">{page.name}</h1>
      <p id="meta" className="meta">{page.detail}</p>

      <button id="download" type="button" hidden={page.phase !== "ready"} disabled={state !== "idle"} onClick={download}>Download</button>

      <div id="progress" className="progress" hidden={progress === null}>
        <div id="bar" className="bar" style={progress === null ? undefined : { width: `${Math.round(progress * 100)}%` }} />
      </div>
      <p id="status" className={`status${status.error ? " error" : ""}`}>{status.text}</p>

      <p id="note" className="note" hidden={page.phase === "gone"}>
        The file is decrypted here in your browser. The key is in the part of the link
        after <code>#</code>, which your browser never sends to the server.
      </p>
    </main>
  );
}
