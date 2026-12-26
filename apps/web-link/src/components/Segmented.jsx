import { useGlide } from "../hooks/useGlide.js";

/// A few choices side by side. `choices` maps each value to its label.
export function Segmented({ label, choices, value, onChoose }) {
  const row = useGlide('[aria-pressed="true"]', value);
  return (
    <div ref={row} className="segmented" role="group" aria-label={label}>
      {Object.entries(choices).map(([one, text]) => (
        <button key={one} type="button" aria-pressed={value === one} onClick={(event) => onChoose(one, event)}>{text}</button>
      ))}
    </div>
  );
}
