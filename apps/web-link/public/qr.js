// QR codes for the dashboard, from the same encoder as the apps.
import { callWasm } from "./device.js";

/// Light margin around a code, in modules, as scanners expect.
const QUIET_ZONE = 4;
const MODULE_PIXELS = 4;

/// Draw `text` on a canvas, dark on white whatever the theme, so it scans. The canvas
/// is hidden if the text is too long for a code.
export function drawQr(wasm, canvas, text) {
  const modules = callWasm(wasm, "qr_code", new TextEncoder().encode(text));
  canvas.hidden = !modules;
  if (!modules) return;
  const size = Math.sqrt(modules.length);
  canvas.width = canvas.height = (size + 2 * QUIET_ZONE) * MODULE_PIXELS;
  const paint = canvas.getContext("2d");
  paint.fillStyle = "#fff";
  paint.fillRect(0, 0, canvas.width, canvas.height);
  paint.fillStyle = "#000";
  modules.forEach((dark, index) => {
    if (!dark) return;
    const x = (index % size + QUIET_ZONE) * MODULE_PIXELS;
    const y = (Math.floor(index / size) + QUIET_ZONE) * MODULE_PIXELS;
    paint.fillRect(x, y, MODULE_PIXELS, MODULE_PIXELS);
  });
}
