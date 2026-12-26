import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useAction } from "../hooks/useAction.js";
import { calm } from "../lib/gestures.js";
import { MoreIcon } from "./Icons.jsx";

const LEAVES = 170;

/// The open menu. It is drawn over the page, since a row clips what is inside it.
function Items({ button, items, closing, onChoose, onClose }) {
  const list = useRef(null);
  const [place, setPlace] = useState(null);
  useLayoutEffect(() => {
    const at = button.current.getBoundingClientRect();
    const { offsetWidth: width, offsetHeight: height } = list.current;
    const up = at.bottom + height + 14 > innerHeight && at.top > height + 14;
    const left = Math.max(8, Math.min(at.right - width, innerWidth - width - 8));
    setPlace({
      left,
      top: up ? at.top - height - 6 : at.bottom + 6,
      // It grows from the middle of its button.
      transformOrigin: `${at.left + at.width / 2 - left}px ${up ? height + 6 + at.height / 2 : -6 - at.height / 2}px`,
    });
  }, [button]);
  useEffect(() => {
    if (place) list.current.querySelector("button:not(:disabled)")?.focus({ preventScroll: true });
  }, [place]);
  useEffect(() => {
    const outside = (event) => {
      if (!list.current.contains(event.target) && !button.current.contains(event.target)) onClose();
    };
    const moved = () => onClose();
    document.addEventListener("pointerdown", outside);
    addEventListener("scroll", moved, { passive: true });
    addEventListener("resize", moved);
    return () => {
      document.removeEventListener("pointerdown", outside);
      removeEventListener("scroll", moved);
      removeEventListener("resize", moved);
    };
  }, [button, onClose]);

  const key = (event) => {
    const choices = [...list.current.querySelectorAll("button:not(:disabled)")];
    const at = choices.indexOf(document.activeElement);
    const to = { ArrowDown: at + 1, ArrowUp: at - 1 + choices.length, Home: 0, End: choices.length - 1 }[event.key];
    if (to !== undefined) choices[to % choices.length].focus();
    else if (event.key === "Escape" || event.key === "Tab") {
      button.current.focus();
      onClose();
    } else return;
    event.preventDefault();
  };
  const item = ({ label, name, quick, pressed, checked, note, danger, disabled, action }) => (
    <button key={label} type="button" role={quick ? "menuitemradio" : checked !== undefined ? "menuitemcheckbox" : "menuitem"} aria-checked={quick ? Boolean(pressed) : checked} aria-label={name} tabIndex={-1}
      className={danger ? "danger" : undefined} disabled={disabled} onClick={() => onChoose(action)}>{checked === undefined ? label : <><span className="menu-switch"><span>{label}</span><i aria-hidden="true" /></span><small>{note}</small></>}</button>
  );
  const quick = items.filter((one) => one.quick);
  return createPortal(
    <div ref={list} role="menu" className={`menu${place ? " placed" : ""}${closing ? " closing" : ""}`} style={place ?? undefined} onKeyDown={key}>
      {quick.length > 0 && <div className="quick" role="group">{quick.map(item)}</div>}
      {items.filter((one) => !one.quick).map(item)}
    </div>,
    document.body,
  );
}

/// A "⋯" button and its menu. `items` are `{ label, action, danger, disabled }`. Those
/// with `checked`, true or false, are switches with a `note` below. Those
/// that are `quick`, as an emoji, stand side by side at the top; `name` says what they do.
export function Menu({ label, items }) {
  const button = useRef(null);
  // "open", "closing" while it shrinks back into the button, or null.
  const [state, setState] = useState(null);
  const [run, busy] = useAction(useCallback((action) => action(), []));
  const close = useCallback(() => setState((now) => now && "closing"), []);
  useEffect(() => {
    if (state !== "closing") return undefined;
    const timer = setTimeout(() => setState(null), calm() ? 0 : LEAVES);
    return () => clearTimeout(timer);
  }, [state]);
  return (
    <>
      <button ref={button} type="button" className="icon menu-button" aria-label={label} aria-haspopup="menu"
        aria-expanded={state === "open"} disabled={busy} onClick={() => (state === "open" ? close() : setState("open"))}>
        <MoreIcon />
      </button>
      {state && (
        <Items button={button} items={items} closing={state === "closing"} onClose={close} onChoose={(action) => {
          button.current.focus({ preventScroll: true });
          close();
          run(action);
        }} />
      )}
    </>
  );
}
