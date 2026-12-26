import { useEffect, useRef, useState } from "react";
import { useAction } from "../hooks/useAction.js";

const HOLD = 900;

/// A button for what cannot be undone. Holding it down fills it, and letting go early
/// drains it again. Pressing it twice works too, for keyboards and screen readers;
/// `onArm` explains what the second press will do.
export function HoldButton({ action, onArm, children, ...rest }) {
  const [run, busy] = useAction(action);
  const [holding, setHolding] = useState(false);
  const [armed, setArmed] = useState(false);
  const timer = useRef(null);
  const finished = useRef(false);
  useEffect(() => () => clearTimeout(timer.current), []);

  const release = () => {
    clearTimeout(timer.current);
    setHolding(false);
  };
  const go = () => {
    release();
    setArmed(false);
    run();
  };
  const press = (event) => {
    if (event.button !== 0) return;
    finished.current = false;
    setHolding(true);
    clearTimeout(timer.current);
    timer.current = setTimeout(() => {
      finished.current = true;
      go();
    }, HOLD);
  };
  const click = (event) => {
    release();
    // The end of a completed hold, or the second half of a double click.
    if (finished.current || event.detail > 1) {
      finished.current = false;
      return;
    }
    if (armed) go();
    else {
      setArmed(true);
      onArm?.();
    }
  };
  return (
    <button type="button" {...rest} disabled={busy}
      className={`hold ${holding ? "holding" : ""} ${armed ? "armed" : ""} ${rest.className ?? ""}`}
      onPointerDown={press} onPointerUp={release} onPointerLeave={release} onPointerCancel={release}
      onContextMenu={(event) => event.preventDefault()} onBlur={() => setArmed(false)} onClick={click}>
      <span>{armed ? "Press again" : children}</span>
    </button>
  );
}
