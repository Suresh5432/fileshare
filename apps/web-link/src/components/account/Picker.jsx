import { useEffect, useState } from "react";
import { useAction } from "../../hooks/useAction.js";
import { EMOJI, rememberEmoji, usedEmoji } from "../../lib/emoji.js";
import { STICKERS } from "../../lib/stickers.js";
import { Sticker } from "../Sticker.jsx";
import { StickerMaker } from "./StickerMaker.jsx";

/// One's own stickers, the way to make one, and then Sharely's.
function Stickers({ onSticker, actions }) {
  const [own, setOwn] = useState([]);
  const [file, setFile] = useState(null);
  useEffect(() => {
    let over = false;
    actions.ownStickers().then((list) => { if (!over) setOwn(list); });
    return () => { over = true; };
  }, [actions]);
  const [remove, busy] = useAction(async (picture) => setOwn(await actions.removeSticker(picture)));
  if (file) {
    return <StickerMaker file={file} onClose={() => setFile(null)} onMade={async (sticker) => {
      setOwn(await actions.addSticker(sticker));
      setFile(null);
    }} />;
  }
  return (
    <div className="stickers">
      <label className="make-sticker">
        <span aria-hidden="true">+</span>Make your own
        <input id="sticker-file" type="file" accept="image/*" aria-label="Make a sticker from a picture" onChange={(event) => setFile(event.target.files[0] ?? null)} />
      </label>
      {own.map((sticker) => (
        <div key={sticker.picture} className="own-sticker">
          <button type="button" onClick={() => onSticker(sticker)}><Sticker id={sticker} /></button>
          <button type="button" className="remove-sticker" aria-label="Remove this sticker" title="Remove" disabled={busy} onClick={() => remove(sticker.picture)}>×</button>
        </div>
      ))}
      {STICKERS.map(([id]) => <button key={id} type="button" data-sticker={id} onClick={() => onSticker(id)}><Sticker id={id} /></button>)}
    </div>
  );
}

/// Emoji to write with, and stickers, which are sent as they are pressed.
export function Picker({ onEmoji, onSticker, actions }) {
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
          <Stickers onSticker={onSticker} actions={actions} />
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
