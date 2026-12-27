import { useEffect, useRef, useState } from "react";
import { calm } from "../lib/gestures.js";

const HALF = 3;
const LENGTH = HALF * 2;
// How long the joined code folds, and how long its tick is seen.
const FOLDS = 520;
const SEEN = 1100;

const digits = (text) => text.replace(/\D/g, "").slice(0, LENGTH);
const wait = (time) => new Promise((done) => { setTimeout(done, calm() ? 0 : time); });

/// `[phase, check]` for a `CodeFold`. `check(action)` joins the halves and runs
/// `action(accepted)`, which awaits `accepted()` once the code turned out right: it then
/// folds into a tick. A refused code splits open again.
export function useCodeFold() {
  // "typing", "joined", then "wrong", or "folded" and "tick".
  const [phase, setPhase] = useState("typing");
  const check = async (action) => {
    setPhase("joined");
    try {
      await action(async () => {
        setPhase("folded");
        await wait(FOLDS);
        setPhase("tick");
        await wait(SEEN);
      });
    } catch (error) {
      // Something else can be wrong, such as the password beside it.
      setPhase(/\bcode\b|\bdigits\b/i.test(error?.message) ? "wrong" : "typing");
      throw error;
    }
  };
  return [phase, check, setPhase];
}

function Half({ side, typed, active }) {
  const start = side === "left" ? 0 : HALF;
  return (
    <span className={`fold-half ${side}${typed.length >= start + HALF ? " full" : ""}`}>
      {Array.from({ length: HALF }, (_, index) => {
        const digit = typed[start + index];
        return (
          <span key={index} className={`fold-cell${active === start + index ? " active" : ""}`}>
            {digit && <span className="fold-character">{digit}</span>}
          </span>
        );
      })}
    </span>
  );
}

/// Six digits to type, in two halves that fold into a tick. One real input takes the typing
/// and pasting; the rest is drawn. `onType` hears that the code is being changed.
export function CodeFold({ ref, phase, onType, ...rest }) {
  const own = useRef(null);
  const input = ref ?? own;
  const [typed, setTyped] = useState("");
  const [focused, setFocused] = useState(false);
  useEffect(() => {
    // A browser may have filled it in without a word.
    if (phase === "joined") setTyped(digits(input.current.value));
    // Typing again replaces the whole code.
    if (phase === "wrong") {
      input.current.focus();
      input.current.select();
    }
  }, [phase, input]);
  const busy = phase !== "typing" && phase !== "wrong";
  const active = focused && phase === "typing" ? typed.length : -1;
  return (
    <div className="fold" data-phase={phase}>
      <input {...rest} ref={input} className="fold-input" inputMode="numeric" autoComplete="one-time-code"
        readOnly={busy} aria-invalid={phase === "wrong"}
        onInput={(event) => {
          const code = digits(event.target.value);
          event.target.value = code;
          setTyped(code);
          onType();
        }}
        onFocus={() => setFocused(true)} onBlur={() => setFocused(false)} />
      <div className="fold-art" aria-hidden="true">
        <Half side="left" typed={typed} active={active} />
        <span className="fold-seam" />
        <Half side="right" typed={typed} active={active} />
      </div>
    </div>
  );
}
