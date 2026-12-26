import { useEffect, useRef, useState } from "react";
import { calm } from "../lib/gestures.js";

const HALF = 4;
const LENGTH = HALF * 2;
// How long the joined code winds up, and then how long it folds, before it is a tick.
const WINDS = 750;
const FOLDS = 520;

/// The letters and digits of a code, however it was typed or pasted.
export const plainCode = (text) => text.toLowerCase().replace(/[^0-9a-z]/g, "").slice(0, LENGTH);

function Half({ side, typed, active }) {
  const start = side === "left" ? 0 : HALF;
  return (
    <span className={`fold-half ${side}${typed.length >= start + HALF ? " full" : ""}`}>
      {Array.from({ length: HALF }, (_, index) => {
        const character = typed[start + index];
        return (
          <span key={index} className={`fold-cell${active === start + index ? " active" : ""}`}>
            {character && <span className="fold-character">{character}</span>}
          </span>
        );
      })}
    </span>
  );
}

/// Eight characters to type from another screen, in two halves. Once complete, the halves
/// join; a code that matches `expected` folds at the dash into a tick, and any other
/// splits open again. One real input takes the typing and pasting; the rest is drawn.
export function CodeFold({ expected, onMatch, ...rest }) {
  const input = useRef(null);
  const [typed, setTyped] = useState("");
  const [focused, setFocused] = useState(false);
  // "typing", "joined", then "wrong", or "folded" and "tick".
  const [phase, setPhase] = useState("typing");
  const matched = useRef(onMatch);
  useEffect(() => { matched.current = onMatch; });

  useEffect(() => {
    const right = typed === plainCode(expected);
    const next = { joined: [right ? "folded" : "wrong", WINDS], folded: ["tick", FOLDS] }[phase];
    if (!next) {
      if (phase === "tick") matched.current();
      // Typing again replaces the whole code.
      if (phase === "wrong") input.current.select();
      return undefined;
    }
    const timer = setTimeout(() => setPhase(next[0]), calm() ? 0 : next[1]);
    return () => clearTimeout(timer);
  }, [phase, typed, expected]);

  const type = (event) => {
    const code = plainCode(event.target.value);
    event.target.value = code;
    setTyped(code);
    setPhase(code.length === LENGTH ? "joined" : "typing");
  };
  const busy = phase !== "typing" && phase !== "wrong";
  const active = focused && phase === "typing" ? typed.length : -1;
  return (
    <div className="fold" data-phase={phase}>
      <input {...rest} ref={input} className="fold-input" autoComplete="off" autoCapitalize="none" spellCheck={false}
        readOnly={busy} aria-invalid={phase === "wrong"} onInput={type}
        onFocus={() => setFocused(true)} onBlur={() => setFocused(false)} />
      <div className="fold-art" aria-hidden="true">
        <Half side="left" typed={typed} active={active} />
        <span className="fold-seam" />
        <Half side="right" typed={typed} active={active} />
      </div>
      <p className="fold-message" role="status">
        {phase === "wrong" && <><s>{typed.slice(0, HALF)}-{typed.slice(HALF)}</s> does not match. If the other device really shows this, do not approve it.</>}
        {phase === "tick" && "The start matches."}
      </p>
    </div>
  );
}
