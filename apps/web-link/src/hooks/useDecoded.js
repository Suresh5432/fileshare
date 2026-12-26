import { useEffect, useRef, useState } from "react";
import { calm } from "../lib/gestures.js";

const LETTERS = "abcdefghijkmnopqrstuvwxyz#%&*+=?";
const scramble = (text) => text.replace(/[^\s]/g, () => LETTERS[Math.floor(Math.random() * LETTERS.length)]);

/// Scramble a text once it comes into view, then settle it from left to right. Returns a
/// ref for its element, the part that has settled and the part that has not.
export function useDecoded(text) {
  const ref = useRef(null);
  const [parts, setParts] = useState([text, ""]);
  useEffect(() => {
    if (calm() || typeof IntersectionObserver !== "function") return undefined;
    let timer;
    const seen = new IntersectionObserver(([{ isIntersecting }]) => {
      if (!isIntersecting) return;
      seen.disconnect();
      let settled = 0;
      timer = setInterval(() => {
        settled += Math.max(0.5, text.length / 26);
        const done = Math.min(text.length, Math.floor(settled));
        setParts([text.slice(0, done), scramble(text.slice(done))]);
        if (done === text.length) clearInterval(timer);
      }, 36);
    }, { threshold: 0.6 });
    seen.observe(ref.current);
    return () => {
      seen.disconnect();
      clearInterval(timer);
    };
  }, [text]);
  return [ref, ...parts];
}
