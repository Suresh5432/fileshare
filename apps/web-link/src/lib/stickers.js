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
/// Whether it can be the id of a sticker, of this Sharely or a newer one.
export const isSticker = (id) => typeof id === "string" && /^[a-z][a-z0-9-]{0,30}$/.test(id);
/// A sticker in a line of text.
export const stickerText = (id) => `Sticker: ${stickerOf(id)?.words ?? "a new one"}`;
