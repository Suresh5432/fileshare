import { useRef, useState } from "react";

/// Cards side by side. On a phone, a carousel with the middle one sharp and the others
/// further back (`styles/landing.css`). Built pages show it before any script runs, so every
/// card is in the HTML.
export function Carousel({ cards }) {
  const [middle, setMiddle] = useState(0);
  const start = useRef(null);
  const show = (index) => setMiddle((index + cards.length) % cards.length);
  const place = (index) => {
    const after = (index - middle + cards.length) % cards.length;
    return after > cards.length / 2 ? after - cards.length : after;
  };
  const release = (event) => {
    if (start.current === null) return;
    const moved = event.clientX - start.current;
    start.current = null;
    if (Math.abs(moved) > 40) show(middle + (moved < 0 ? 1 : -1));
    else {
      const card = event.target.closest(".feature");
      if (card) show([...event.currentTarget.children].indexOf(card));
    }
  };
  return (
    <div className="carousel">
      <div className="features"
        onPointerDown={(event) => { start.current = event.clientX; }}
        onPointerCancel={() => { start.current = null; }}
        onPointerUp={release}>
        {cards.map(({ title, art, text }, index) => (
          <article key={title} className="panel feature" data-place={place(index)}>
            {art}
            <div>
              <h3>{title}</h3>
              <p>{text}</p>
            </div>
          </article>
        ))}
      </div>
      <div className="carousel-bar">
        <button className="icon-button previous" type="button" aria-label="Previous" onClick={() => show(middle - 1)}>‹</button>
        <div className="dots">
          {cards.map(({ title }, index) => (
            <button key={title} type="button" aria-label={title} aria-current={index === middle} onClick={() => show(index)} />
          ))}
        </div>
        <button className="icon-button next" type="button" aria-label="Next" onClick={() => show(middle + 1)}>›</button>
      </div>
    </div>
  );
}
