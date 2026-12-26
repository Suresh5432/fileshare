import { calm } from "../lib/gestures.js";

/// A link that leans towards the mouse, its label a little further.
export function Magnetic({ children, className = "", ...rest }) {
  const lean = (event) => {
    if (event.pointerType !== "mouse" || calm()) return;
    const element = event.currentTarget;
    const box = element.getBoundingClientRect();
    element.style.setProperty("--lean-x", `${((event.clientX - box.left) / box.width - 0.5) * 16}px`);
    element.style.setProperty("--lean-y", `${((event.clientY - box.top) / box.height - 0.5) * 12}px`);
  };
  const settle = (event) => {
    event.currentTarget.style.removeProperty("--lean-x");
    event.currentTarget.style.removeProperty("--lean-y");
  };
  return (
    <a className={`magnetic ${className}`} {...rest} onPointerMove={lean} onPointerLeave={settle}>
      <span>{children}</span>
    </a>
  );
}
