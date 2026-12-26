import { useEffect, useRef } from "react";

/// One pill for a row of choices, which glides to the chosen one: the edge in front
/// first, then the one behind (`styles/micro.css`). Returns the row's ref; `chosen` says
/// when to look again, and `selector` finds the choice.
export function useGlide(selector, chosen) {
  const row = useRef(null);
  const last = useRef([0, 0]);
  useEffect(() => {
    const place = () => {
      const element = row.current;
      const choice = element?.querySelector(selector);
      // Nothing here is chosen, as on a screen that is not in the row.
      if (element && !choice) delete element.dataset.glide;
      if (!choice?.offsetWidth) return;
      const [x, y] = [choice.offsetLeft, choice.offsetTop];
      if (x !== last.current[0] || y !== last.current[1]) {
        element.dataset.way = x > last.current[0] || y > last.current[1] ? "on" : "back";
        last.current = [x, y];
      }
      element.style.setProperty("--from-left", `${x}px`);
      element.style.setProperty("--from-top", `${y}px`);
      element.style.setProperty("--from-right", `${element.clientWidth - x - choice.offsetWidth}px`);
      element.style.setProperty("--from-bottom", `${element.clientHeight - y - choice.offsetHeight}px`);
      element.dataset.glide = "";
    };
    place();
    // Its size also changes when it is first shown, and with the screen.
    const watch = new ResizeObserver(place);
    watch.observe(row.current);
    return () => watch.disconnect();
  }, [selector, chosen]);
  return row;
}
