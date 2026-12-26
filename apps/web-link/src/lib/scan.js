// Reading QR codes from the camera or a picture, in this page: they go nowhere.
import { callWasm } from "./device.js";
import { loadCrypto } from "./sharely-link-core.js";

/// The longest side a camera's picture is looked at in. Dense codes need the pixels.
const MOST = 960;
/// A picture is looked at in more sizes: a code can be a small part of a large photo, or
/// all of a small picture.
const SIZES = [960, 2000, 480];

/// Reads codes in a copy of the module of its own, so that no picture can disturb the
/// one that holds the account's keys. `read(image, wide, high)` is a code's text, or null.
/// `margin` is how much white to add around it, as a part of its size.
export async function openReader() {
  const { w: wasm } = await loadCrypto(await (await fetch("/l/assets/sharely_link.wasm")).arrayBuffer());
  const canvas = document.createElement("canvas");
  const paint = canvas.getContext("2d", { willReadFrequently: true });
  return (image, wide, high, { most = MOST, margin = 0 } = {}) => {
    if (!wide || !high) return null;
    const scale = Math.min(1, most / Math.max(wide, high));
    const [across, down] = [Math.max(1, Math.round(wide * scale)), Math.max(1, Math.round(high * scale))];
    const edge = Math.round(Math.max(across, down) * margin);
    const [width, height] = [across + 2 * edge, down + 2 * edge];
    if (canvas.width !== width || canvas.height !== height) Object.assign(canvas, { width, height });
    // White behind it, as a picture can be see-through.
    paint.fillStyle = "#fff";
    paint.fillRect(0, 0, width, height);
    paint.drawImage(image, edge, edge, across, down);
    const { data } = paint.getImageData(0, 0, width, height);
    const light = new Uint8Array(width * height);
    for (let at = 0; at < light.length; at += 1) {
      light[at] = (data[at * 4] * 77 + data[at * 4 + 1] * 150 + data[at * 4 + 2] * 29) >> 8;
    }
    try {
      const text = callWasm(wasm, "read_qr_code", light, width);
      return text && new TextDecoder().decode(text);
    } catch {
      // A picture it cannot make out.
      return null;
    }
  };
}

/// The text of the QR code in a picture someone chose, or null.
export async function readPicture(file) {
  let image;
  try {
    image = await createImageBitmap(file);
  } catch {
    throw new Error("That picture could not be opened. Choose a PNG or JPEG.");
  }
  try {
    const { width, height } = image;
    const read = await openReader();
    // A cropped code has no light edge left, which it needs to be found.
    for (const most of SIZES) {
      const text = read(image, width, height, { most, margin: 0.08 });
      if (text) return text;
    }
    return null;
  } finally {
    image.close();
  }
}
