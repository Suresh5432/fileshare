// Movement of list rows: folding away, swiping open, lifting to be reordered. They only
// dress up a change that happens anyway. React owns the rows, so these touch nothing but
// a row's inline style and the classes below while it moves.

/// Whether the visitor asks for reduced motion.
export const calm = () => typeof matchMedia !== "function"
  || matchMedia("(prefers-reduced-motion: reduce)").matches;

/// Fold a row away and close the gap. The caller removes it afterwards.
export async function collapse(row) {
  if (calm() || !row?.isConnected) return;
  const gap = parseFloat(getComputedStyle(row.parentElement).rowGap) || 0;
  row.style.overflow = "hidden";
  const folding = row.animate([
    { height: `${row.offsetHeight}px`, opacity: 1, transform: "none", marginBottom: "0" },
    { opacity: 0, transform: "scale(0.96)", offset: 0.45, height: `${row.offsetHeight}px`, marginBottom: "0" },
    { height: "0", minHeight: "0", paddingTop: "0", paddingBottom: "0", borderWidth: "0", opacity: 0, transform: "scale(0.96)", marginBottom: `${-gap}px` },
  ], { duration: 380, easing: "cubic-bezier(0.2, 0.8, 0.2, 1)", fill: "forwards" });
  // A page in the background may never finish an animation.
  await Promise.race([folding.finished.catch(() => {}), new Promise((resolve) => { setTimeout(resolve, 450); })]);
}

/// Let rows with buttons be pulled to the left: the buttons stretch in behind.
/// The same buttons are always there to click, so nothing depends on the gesture.
/// Returns how to stop.
export function swipeable(list) {
  // As far as the icon is wide, so the name stays readable.
  const reach = 60;
  let pull = null;
  const close = (except) => {
    for (const row of list.querySelectorAll("li.open")) {
      if (row === except) continue;
      row.classList.remove("open");
      row.style.removeProperty("--pull");
    }
  };
  const elsewhere = (event) => close(event.target.closest?.("li"));
  document.addEventListener("pointerdown", elsewhere);
  list.addEventListener("pointerdown", (event) => {
    const row = event.target.closest("li");
    if (!row?.querySelector("button:not([hidden])") || event.target.closest("button, .grip") || event.button !== 0) return;
    pull = { row, x: event.clientX, from: row.classList.contains("open") ? reach : 0, by: 0, moving: false };
  });
  list.addEventListener("pointermove", (event) => {
    if (!pull) return;
    const moved = pull.x - event.clientX;
    if (!pull.moving) {
      if (Math.abs(moved) < 8) return;
      pull.moving = true;
      pull.row.setPointerCapture(event.pointerId);
      pull.row.classList.add("pulling", "open");
    }
    const by = Math.max(0, pull.from + moved);
    // Past its reach the row resists.
    pull.by = by > reach ? reach + (by - reach) * 0.2 : by;
    pull.row.style.setProperty("--pull", `${pull.by}px`);
  });
  const end = () => {
    if (pull?.moving) {
      const open = pull.by > reach / 2;
      pull.row.classList.remove("pulling");
      pull.row.classList.toggle("open", open);
      pull.row.style.setProperty("--pull", open ? `${reach}px` : "0px");
    }
    pull = null;
  };
  list.addEventListener("pointerup", end);
  list.addEventListener("pointercancel", end);
  return () => document.removeEventListener("pointerdown", elsewhere);
}

/// Let a list's rows be put in another order by their `.grip`, by dragging or with the
/// arrow keys. `onMove(from, to)` must have drawn the new order when it returns.
export function reorderable(list, onMove) {
  let drag = null;
  list.addEventListener("keydown", (event) => {
    const step = { ArrowUp: -1, ArrowDown: 1 }[event.key];
    const grip = event.target.closest(".grip");
    if (!step || !grip) return;
    event.preventDefault();
    const from = [...list.children].indexOf(grip.closest("li"));
    const to = from + step;
    if (to < 0 || to >= list.children.length) return;
    onMove(from, to);
    // Moving an element takes the focus off it.
    grip.focus();
  });
  list.addEventListener("pointerdown", (event) => {
    const grip = event.target.closest(".grip");
    if (!grip || event.button !== 0) return;
    event.preventDefault();
    const row = grip.closest("li");
    const rows = [...list.children];
    const boxes = rows.map((one) => one.getBoundingClientRect());
    const from = rows.indexOf(row);
    drag = { row, rows, boxes, from, to: from, y: event.clientY, gap: parseFloat(getComputedStyle(list).rowGap) || 0 };
    grip.setPointerCapture(event.pointerId);
    row.classList.add("lifted");
  });
  list.addEventListener("pointermove", (event) => {
    if (!drag) return;
    const by = event.clientY - drag.y;
    const own = drag.boxes[drag.from];
    const middle = own.top + own.height / 2 + by;
    drag.row.style.transform = `translateY(${by}px) scale(1.03)`;
    drag.to = drag.boxes.filter((box, index) => index !== drag.from && box.top + box.height / 2 < middle).length;
    drag.rows.forEach((row, index) => {
      if (index === drag.from) return;
      const place = index > drag.from ? index - 1 : index;
      const shift = (place >= drag.to ? 1 : 0) - (index > drag.from ? 1 : 0);
      row.style.transform = shift ? `translateY(${shift * (own.height + drag.gap)}px)` : "";
    });
  });
  const drop = (keep) => {
    if (!drag) return;
    const { row, rows, from, to } = drag;
    drag = null;
    const before = row.getBoundingClientRect().top;
    list.classList.add("settling");
    for (const one of rows) one.style.transform = "";
    row.classList.remove("lifted");
    if (keep && to !== from) onMove(from, to);
    void list.offsetWidth;
    list.classList.remove("settling");
    if (!calm() && row.isConnected) {
      row.animate([{ transform: `translateY(${before - row.getBoundingClientRect().top}px) scale(1.03)` }, { transform: "none" }],
        { duration: 260, easing: "cubic-bezier(0.2, 0.8, 0.2, 1)" });
    }
  };
  list.addEventListener("pointerup", () => drop(true));
  list.addEventListener("pointercancel", () => drop(false));
}
