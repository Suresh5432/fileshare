// Sharely's own stickers. A message names one by its id, so an id stays what it is; the
// pictures are in `components/Sticker.jsx`. No DOM here.

/// `[id, what it says, what it shows]`.
export const STICKERS = [
  ["hello", "Hello!", "Pip waves"],
  ["ok", "OK!", "Pip gives a thumbs up"],
  ["haha", "Haha", "Pip laughs until the tears come"],
  ["love", "Love it", "Pip has hearts for eyes"],
  ["thanks", "Thank you", "Pip holds a big heart"],
  ["yay", "Yay!", "Pip has a party"],
  ["sent", "Sent!", "Pip rides a paper plane"],
  ["got-it", "Got it!", "Pip holds a parcel"],
  ["secret", "Top secret", "Pip hides behind a padlock"],
  ["almost", "99%…", "Pip waits for the last percent"],
  ["too-big", "Too big!", "Pip is squashed by a folder"],
  ["final", "final_v7_FINAL", "Pip is lost in a pile of files"],
  ["no-wifi", "No Wi-Fi? Ha!", "Pip laughs at a missing signal"],
  ["coffee", "Coffee first", "Pip needs a coffee"],
  ["cool", "Easy.", "Pip wears sunglasses"],
  ["oops", "Oops", "Pip sent it to the wrong chat"],
  ["nooo", "Nooo", "Pip cries a puddle"],
  ["grr", "Grrr", "Pip steams with anger"],
  ["monday", "Monday…", "Pip melts"],
  ["zzz", "Good night", "Pip sleeps"],
];
const BY_ID = new Map(STICKERS.map(([id, words, shows]) => [id, { words, shows }]));

/// `{ words, shows }`, or undefined for one that only a newer Sharely has.
export const stickerOf = (id) => BY_ID.get(id);
/// The most bytes of a picture someone made a sticker of, and the most letters on it.
export const MOST_PICTURE = 11_000;
export const MOST_WORDS = 24;

/// A sticker as a message names it, or null: an id, or `{ picture, words }` for one that
/// someone made. The picture is base64 of a WebP or JPEG, nothing that could be a script.
export function readSticker(sticker) {
  if (isSticker(sticker)) return sticker;
  const { picture, words } = sticker ?? {};
  if (typeof picture !== "string" || picture.length > Math.ceil(MOST_PICTURE / 3) * 4) return null;
  if (!/^(UklGR|\/9j\/)[A-Za-z0-9+/]+={0,2}$/.test(picture) || picture.length % 4 !== 0) return null;
  return { picture, ...(typeof words === "string" && words && { words: words.slice(0, MOST_WORDS) }) };
}
/// Whether it can be the id of a sticker, of this Sharely or a newer one.
export const isSticker = (id) => typeof id === "string" && /^[a-z][a-z0-9-]{0,30}$/.test(id);
/// A sticker in a line of text.
export function stickerText(sticker) {
  if (typeof sticker === "object") return sticker.words ? `Sticker: ${sticker.words}` : "Sticker";
  return `Sticker: ${stickerOf(sticker)?.words ?? "a new one"}`;
}
