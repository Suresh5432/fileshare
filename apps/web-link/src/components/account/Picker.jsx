import { useState } from "react";
import { EMOJI, rememberEmoji, usedEmoji } from "../../lib/emoji.js";
import { STICKERS } from "../../lib/stickers.js";
import { Sticker } from "../Sticker.jsx";

/// Emoji to write with, and stickers, which are sent as they are pressed.
export function Picker({ onEmoji, onSticker }) {
  const [shown, setShown] = useState("emoji");
  // Not while it is open: what is pressed would move.
  const [used] = useState(usedEmoji);
  const sections = used.length > 0 ? [["Used last", used], ...EMOJI] : EMOJI;
  return (
    <div className="picker" id="chat-picker">
      <div className="segmented" role="group" aria-label="Emoji or stickers">
        {[["emoji", "Emoji"], ["stickers", "Stickers"]].map(([id, label]) => (
          <button key={id} type="button" aria-pressed={shown === id} onClick={() => setShown(id)}>{label}</button>
        ))}
      </div>
      <div className="picker-list" key={shown}>
        {shown === "stickers" ? (
          <div className="stickers">
            {STICKERS.map(([id]) => <button key={id} type="button" data-sticker={id} onClick={() => onSticker(id)}><Sticker id={id} /></button>)}
          </div>
        ) : sections.map(([name, some]) => (
          <section key={name} aria-label={name}>
            <h3>{name}</h3>
            <div className="emoji">
              {some.map((one) => <button key={one} type="button" onClick={() => { rememberEmoji(one); onEmoji(one); }}>{one}</button>)}
            </div>
          </section>
        ))}
      </div>
    </div>
  );
}
