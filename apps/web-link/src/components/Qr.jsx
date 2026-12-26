import { useEffect, useRef } from "react";
import { getCrypto } from "../lib/api.js";
import { drawQr } from "../lib/qr.js";

/// `text` as a QR code. `drawQr` hides the canvas when the text is too long for one.
export function Qr({ text, label, ...rest }) {
  const canvas = useRef(null);
  useEffect(() => {
    if (!text) return undefined;
    let wanted = true;
    getCrypto().then(({ w }) => {
      if (wanted) drawQr(w, canvas.current, text);
    }).catch(() => {});
    return () => { wanted = false; };
  }, [text]);
  return <canvas ref={canvas} className="qr" role="img" aria-label={label} {...rest} />;
}
