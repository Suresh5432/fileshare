// Stickers people make themselves, from a picture and a few words. The picture is made
// small enough to go inside the encrypted message.
import { MOST_PICTURE, MOST_WORDS } from "./stickers.js";
import { forget, keep, load } from "./kept.js";

const MOST = 40;
const SIDE = 256;

export const ownStickers = (session) => load(session, "stickers");
export const forgetStickers = (session) => forget(session, "stickers");
/// Put one in front. Returns the new list.
export async function addSticker(session, sticker) {
  const others = (await ownStickers(session)).filter(({ picture }) => picture !== sticker.picture);
  if (others.length >= MOST) throw new Error(`You have ${MOST} stickers of your own. Remove one first.`);
  const list = [sticker, ...others];
  if (!await keep(session, "stickers", list)) throw new Error("The sticker could not be kept: this browser has no room for it.");
  return list;
}
export async function removeSticker(session, picture) {
  const list = (await ownStickers(session)).filter((one) => one.picture !== picture);
  await keep(session, "stickers", list);
  return list;
}

/// Draw the picture with rounded corners and the words over its lower edge.
export function drawSticker(canvas, image, words, side = SIDE) {
  const scale = side / Math.max(image.width, image.height);
  const width = Math.max(1, Math.round(image.width * scale));
  const height = Math.max(1, Math.round(image.height * scale));
  canvas.width = width;
  canvas.height = height;
  const pen = canvas.getContext("2d");
  pen.imageSmoothingQuality = "high";
  pen.save();
  pen.beginPath();
  pen.roundRect(0, 0, width, height, Math.min(width, height) * 0.12);
  pen.clip();
  pen.drawImage(image, 0, 0, width, height);
  pen.restore();
  if (!words) return;
  const font = (size) => { pen.font = `800 ${size}px system-ui, sans-serif`; };
  let size = Math.min(side * 0.15, height * 0.4);
  font(size);
  const room = width * 0.88;
  size = Math.max(8, Math.min(size, size * room / pen.measureText(words).width));
  font(size);
  pen.textAlign = "center";
  pen.lineJoin = "round";
  pen.lineWidth = size * 0.28;
  pen.strokeStyle = "#fff";
  pen.fillStyle = "#1d1848";
  pen.strokeText(words, width / 2, height - size * 0.45, room);
  pen.fillText(words, width / 2, height - size * 0.45, room);
}

const encode = (canvas, type, quality) => new Promise((resolve) => { canvas.toBlob(resolve, type, quality); });

/// The same without transparency, which JPEG does not have.
function onWhite(canvas) {
  const flat = document.createElement("canvas");
  flat.width = canvas.width;
  flat.height = canvas.height;
  const pen = flat.getContext("2d");
  pen.fillStyle = "#fff";
  pen.fillRect(0, 0, flat.width, flat.height);
  pen.drawImage(canvas, 0, 0);
  return flat;
}

/// `{ picture, words }`, as good as fits in a message.
export async function makeSticker(image, typed) {
  const words = typed.trim().slice(0, MOST_WORDS);
  for (const side of [SIDE, 192, 128, 96]) {
    const canvas = document.createElement("canvas");
    drawSticker(canvas, image, words, side);
    for (const quality of [0.85, 0.7, 0.55, 0.4]) {
      let blob = await encode(canvas, "image/webp", quality);
      // Safari does not write WebP, and gives a PNG.
      if (blob?.type !== "image/webp") blob = await encode(onWhite(canvas), "image/jpeg", quality);
      if (blob && blob.size <= MOST_PICTURE) {
        const bytes = new Uint8Array(await blob.arrayBuffer());
        return { picture: btoa(String.fromCharCode(...bytes)), ...(words && { words }) };
      }
    }
  }
  throw new Error("That picture could not be made small enough.");
}

/// The picture in a file, to make a sticker of.
export async function openPicture(file) {
  try {
    return await createImageBitmap(file);
  } catch {
    throw new Error("That file is not a picture this browser can open. Try a JPG or PNG.");
  }
}

/// The picture of a sticker. Drawn on a canvas: the page's rules allow no pictures from
/// anywhere but Sharely.
export async function showPicture(canvas, picture) {
  const bytes = Uint8Array.from(atob(picture), (one) => one.charCodeAt(0));
  const image = await createImageBitmap(new Blob([bytes]));
  if (image.width > 2 * SIDE || image.height > 2 * SIDE) throw new Error("too large");
  canvas.width = image.width;
  canvas.height = image.height;
  canvas.getContext("2d").drawImage(image, 0, 0);
}
