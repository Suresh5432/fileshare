import { useId } from "react";

const HEART = "M12 20.5C5.5 16 3 12.6 3 9.2 3 6.6 5 4.7 7.4 4.7c1.9 0 3.6 1.1 4.6 2.9 1-1.8 2.7-2.9 4.6-2.9C19 4.7 21 6.6 21 9.2c0 3.4-2.5 6.8-9 11.3z";

/// A heart that fills up like a glass, waves and all, and then settles.
export function Heart({ on, label, onToggle }) {
  const inside = useId();
  return (
    <button type="button" className="icon heart" aria-pressed={on} aria-label={label} onClick={onToggle}>
      <svg viewBox="0 0 24 24" aria-hidden="true">
        <clipPath id={inside}><path d={HEART} /></clipPath>
        <g clipPath={`url(#${inside})`}>
          <path className="heart-liquid" d="M-24 2 q3 -2.4 6 0 t6 0 t6 0 t6 0 t6 0 t6 0 t6 0 t6 0 V30 H-24z" />
        </g>
        <path className="heart-line" d={HEART} />
      </svg>
    </button>
  );
}
