import { useCallback, useEffect, useRef } from "react";
import { flushSync } from "react-dom";
import { collapse, reorderable, swipeable } from "../lib/gestures.js";

/// A list whose rows swipe open and, given `onMove(from, to)`, can be reordered by a Grip.
/// `still` rows do not swipe, as their buttons are in a menu.
export function Rows({ onMove, still, children, ...rest }) {
  const list = useRef(null);
  const move = useRef(onMove);
  useEffect(() => { move.current = onMove; });
  useEffect(() => {
    const stop = still ? undefined : swipeable(list.current);
    // The gesture measures the new order at once, so it is drawn at once.
    if (move.current) reorderable(list.current, (from, to) => flushSync(() => move.current(from, to)));
    return stop;
  }, [still]);
  return <ul ref={list} className="list" {...rest}>{children}</ul>;
}

/// A row: its picture if it has one (an `Avatar`), its text, then its buttons. `children(fold)` can fold the row away before the
/// change that removes it.
export function Row({ text, grip, picture, children, ...rest }) {
  const row = useRef(null);
  const fold = useCallback(() => collapse(row.current), []);
  return (
    <li ref={row} className={picture ? "pictured" : undefined} {...rest}>
      {grip}
      {picture}
      <span className="words">{text}</span>
      {children?.(fold)}
    </li>
  );
}

export const Grip = ({ name }) => (
  <span className="grip" tabIndex={0} role="button" aria-label={`Move ${name}: drag, or press the up and down arrows`} />
);
