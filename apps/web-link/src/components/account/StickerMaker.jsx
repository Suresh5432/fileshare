import { useEffect, useRef, useState } from "react";
import { useAction } from "../../hooks/useAction.js";
import { drawSticker, makeSticker, openPicture } from "../../lib/own-stickers.js";
import { MOST_WORDS } from "../../lib/stickers.js";

/// Make a sticker from the picture in `file`. It sits inside the message's form, so it has
/// no form of its own.
export function StickerMaker({ file, onMade, onClose }) {
  const canvas = useRef(null);
  const [image, setImage] = useState(null);
  const field = useRef(null);
  const draw = (picture) => drawSticker(canvas.current, picture, field.current.value.trim());
  const [open] = useAction(async () => {
    try {
      const picture = await openPicture(file);
      setImage(picture);
      draw(picture);
    } catch (error) {
      onClose();
      throw error;
    }
  });
  const [add, busy] = useAction(async () => onMade(await makeSticker(image, field.current.value)));
  // Once for each file: the maker is another one for another file.
  const opened = useRef(false);
  useEffect(() => {
    if (opened.current) return;
    opened.current = true;
    open();
  }, [open]);
  return (
    <div className="sticker-maker" id="sticker-maker">
      <canvas ref={canvas} width="256" height="256" className="sticker own" role="img" aria-label="Your sticker" />
      <div className="form">
        <label htmlFor="sticker-words">Words on it, if you like</label>
        <input id="sticker-words" ref={field} maxLength={MOST_WORDS} autoComplete="off" onInput={() => { if (image) draw(image); }}
          onKeyDown={(event) => {
            if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
            event.preventDefault();
            if (image) add();
          }} />
        <div className="sticker-buttons">
          <button type="button" id="add-sticker" disabled={!image || busy} onClick={add}>Add sticker</button>
          <button type="button" className="ghost" onClick={onClose}>Cancel</button>
        </div>
      </div>
    </div>
  );
}
