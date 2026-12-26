import { useEffect, useRef, useState } from "react";
import { stickerText } from "../lib/stickers.js";
import { showPicture } from "../lib/own-stickers.js";

/// A sticker someone made: `{ picture, words }`.
export function OwnSticker({ sticker }) {
  const canvas = useRef(null);
  const [broken, setBroken] = useState(false);
  const { picture } = sticker;
  useEffect(() => {
    let over = false;
    showPicture(canvas.current, picture).catch(() => { if (!over) setBroken(true); });
    return () => { over = true; };
  }, [picture]);
  if (broken) return <em>This sticker cannot be shown.</em>;
  return <canvas ref={canvas} width="256" height="256" className="sticker own" role="img" aria-label={stickerText(sticker)} />;
}
