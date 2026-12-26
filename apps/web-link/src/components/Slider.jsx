import { useEffect, useRef, useState } from "react";
import { calm } from "../lib/gestures.js";

/// A slider with its value in a bubble, which leans back the faster it is dragged.
/// `input` holds the value; `text(value)` words it.
export function Slider({ input, min, max, text, ...rest }) {
  const [value, setValue] = useState(max);
  const box = useRef(null);
  const last = useRef(null);
  const settle = useRef(null);
  // The browser clamps the field itself when the limit changes.
  const shown = Math.min(value, max);
  const drag = (event) => {
    if (event.buttons !== 1 || calm()) return;
    const now = { x: event.clientX, at: event.timeStamp };
    if (last.current && now.at > last.current.at) {
      const speed = (now.x - last.current.x) / (now.at - last.current.at);
      box.current.style.setProperty("--tilt", `${Math.max(-28, Math.min(28, speed * -22))}deg`);
    }
    last.current = now;
    clearTimeout(settle.current);
    settle.current = setTimeout(() => {
      last.current = null;
      box.current?.style.setProperty("--tilt", "0deg");
    }, 70);
  };
  const part = max > min ? (shown - min) / (max - min) : 1;
  // Not a `style` in the HTML, which the Content-Security-Policy would block.
  useEffect(() => box.current.style.setProperty("--part", part), [part]);
  return (
    <div ref={box} className="slider">
      <output className="slider-bubble" aria-hidden="true">{text(shown)}</output>
      <input {...rest} ref={input} type="range" min={min} max={max} defaultValue={max} disabled={max === min}
        aria-valuetext={text(shown)} onInput={(event) => setValue(Number(event.target.value))} onPointerMove={drag} />
    </div>
  );
}
