import { useEffect, useState } from "react";

/// The digit itself is the text; the rolling strip is drawn by the stylesheet.
function Digit({ value }) {
  const [shown, setShown] = useState("0");
  // Drawn at the old digit first, then moved, so it rolls.
  useEffect(() => setShown(value), [value]);
  return <span className="digit" style={{ "--digit": shown }}>{value}</span>;
}

/// Text whose digits roll to their new value.
export function Odometer({ text, ...rest }) {
  return (
    <strong {...rest}>
      {[...text].map((character, index) => {
        // Counted from the right, so units stay units when a digit is added in front.
        const place = text.length - index;
        return /\d/.test(character)
          ? <Digit key={place} value={character} />
          : <span key={place}>{character}</span>;
      })}
    </strong>
  );
}
