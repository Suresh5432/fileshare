import { useEffect, useRef, useState } from "react";
import { useAction } from "../hooks/useAction.js";
import { openReader, readPicture } from "../lib/scan.js";

const PROBLEMS = {
  NotAllowedError: "Sharely may not use the camera. Allow it with the camera or lock symbol beside the address, then try again.",
  NotFoundError: "No camera was found on this device.",
  NotReadableError: "The camera is in use by another app. Close that app, then try again.",
};

/// The camera, until it sees a QR code that `read` makes something of, which goes to
/// `onFound`. `other` is said of any other code.
function Camera({ label, read, other, onFound }) {
  const video = useRef(null);
  const [said, setSaid] = useState({ text: "Hold the QR code in front of the camera." });
  // Seen from the front, as in a mirror, unless it is a phone's camera on the back.
  const [mirrored, setMirrored] = useState(false);
  const using = useRef(null);
  useEffect(() => { using.current = { read, other, onFound }; });
  useEffect(() => {
    let [stream, timer, over] = [null, null, false];
    const stop = () => {
      over = true;
      clearTimeout(timer);
      stream?.getTracks().forEach((track) => track.stop());
    };
    const start = async () => {
      const camera = { facingMode: "environment", width: { ideal: 1280 }, height: { ideal: 960 } };
      stream = await navigator.mediaDevices.getUserMedia({ video: camera });
      if (over) return stop();
      setMirrored(stream.getVideoTracks()[0].getSettings().facingMode !== "environment");
      video.current.srcObject = stream;
      const [look] = await Promise.all([openReader(), video.current.play()]);
      const next = () => {
        if (over) return;
        const text = look(video.current, video.current.videoWidth, video.current.videoHeight);
        const found = text && using.current.read(text);
        if (found) {
          stop();
          using.current.onFound(found);
          return;
        }
        if (text) setSaid({ text: using.current.other });
        timer = setTimeout(next, 200);
      };
      return next();
    };
    start().catch((error) => {
      if (over) return;
      stop();
      setSaid({ text: PROBLEMS[error?.name] ?? "The camera could not be opened.", failed: true });
    });
    return stop;
  }, []);
  return (
    <>
      {!said.failed && <video ref={video} className={mirrored ? "mirrored" : undefined} muted playsInline aria-label={label} />}
      <p className="note" role={said.failed ? "alert" : "status"}>{said.text}</p>
    </>
  );
}

/// Two ways to a QR code: a button that opens the camera, which the browser asks about
/// first, and one for a picture of a code, such as a screenshot.
export function ScanButton({ id, children, onFound, ...rest }) {
  const { read, other } = rest;
  const [choose, busy] = useAction(async (event) => {
    const input = event.target;
    const [file] = input.files;
    if (!file) return;
    try {
      const text = await readPicture(file);
      if (!text) throw new Error("No QR code was found in that picture. Try a sharper one, or crop it to the code.");
      const found = read(text);
      if (!found) throw new Error(other);
      setOpen(false);
      onFound(found);
    } finally {
      // So that the same picture can be chosen again.
      input.value = "";
    }
  });
  const [open, setOpen] = useState(false);
  // Read once the page runs: the built HTML knows no visitor. Browsers have no camera for
  // pages without HTTPS.
  const [can, setCan] = useState(false);
  useEffect(() => setCan(Boolean(navigator.mediaDevices?.getUserMedia)), []);
  // The camera never stays on behind another screen.
  useEffect(() => {
    if (!open) return undefined;
    const close = () => setOpen(false);
    addEventListener("hashchange", close);
    return () => removeEventListener("hashchange", close);
  }, [open]);
  return (
    <div className="scanner">
      {open && <Camera {...rest} onFound={(found) => {
        setOpen(false);
        onFound(found);
      }} />}
      <div className="scan-ways">
        {can && <button type="button" id={id} className="ghost" onClick={() => setOpen(!open)}>{open ? "Close the camera" : children}</button>}
        <label className="button ghost open-picture">
          {busy ? "Reading…" : "Use a picture"}
          <input id={`${id}-picture`} type="file" accept="image/*" disabled={busy} onChange={choose} />
        </label>
      </div>
    </div>
  );
}
