// Movement the pages share: rolling digits, decoding headlines, rows that fold away,
// swipe open or lift to be reordered, and the carousel. Each one only dresses up a
// change that happens anyway, and none runs for people who ask for reduced motion.

export const calm = () => typeof matchMedia !== "function"
  || matchMedia("(prefers-reduced-motion: reduce)").matches;

/// Show `text`, rolling each digit to its new value. The element's text is always
/// exactly `text`: the rolling strip is drawn by the stylesheet.
export function roll(element, text) {
  const cells = [...element.children];
  // Matched from the right, so units stay units when a digit is added in front.
  const spare = cells.length - text.length;
  element.replaceChildren(...[...text].map((character, index) => {
    const digit = character >= "0" && character <= "9";
    let cell = cells[index + spare];
    if (!cell || cell.classList.contains("digit") !== digit) {
      cell = document.createElement("span");
      if (digit) cell.className = "digit";
    }
    cell.textContent = character;
    return cell;
  }));
  // Placed first, then moved, so a new digit rolls up from zero.
  void element.offsetWidth;
  for (const cell of element.querySelectorAll(".digit")) cell.style.setProperty("--digit", cell.textContent);
}

/// Scramble an element's letters, then settle them from left to right.
export function decode(element) {
  if (calm() || element.dataset.decoding) return;
  const text = element.textContent;
  const letters = "abcdefghijkmnopqrstuvwxyz#%&*+=?";
  let settled = 0;
  element.dataset.decoding = "yes";
  const timer = setInterval(() => {
    settled += Math.max(0.5, text.length / 26);
    if (settled >= text.length) {
      clearInterval(timer);
      delete element.dataset.decoding;
      element.textContent = text;
      return;
    }
    const rest = document.createElement("span");
    rest.className = "scrambled";
    rest.textContent = text.slice(Math.floor(settled)).replace(/[^\s]/g,
      () => letters[Math.floor(Math.random() * letters.length)]);
    element.replaceChildren(text.slice(0, Math.floor(settled)), rest);
  }, 36);
}

/// Fold a row away and close the gap, then remove it.
export async function collapse(row) {
  if (!calm() && row.isConnected) {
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
  row.remove();
}

/// Let rows with buttons be pulled to the left: the buttons stretch in behind.
/// The same buttons are always there to click, so nothing depends on the gesture.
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
  document.addEventListener("pointerdown", (event) => close(event.target.closest?.("li")));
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
}

/// Let a list's rows be put in another order by their `.grip`, by dragging or with the
/// arrow keys. `list.onorder` is told once the rows are in their new places.
export function reorderable(list) {
  let drag = null;
  const move = (row, to) => {
    const others = [...list.children].filter((one) => one !== row);
    list.insertBefore(row, others[to] ?? null);
    list.onorder?.();
  };
  list.addEventListener("keydown", (event) => {
    const step = { ArrowUp: -1, ArrowDown: 1 }[event.key];
    const grip = event.target.closest(".grip");
    if (!step || !grip) return;
    event.preventDefault();
    const row = grip.closest("li");
    const to = [...list.children].indexOf(row) + step;
    if (to < 0 || to >= list.children.length) return;
    move(row, to);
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
    if (keep && to !== from) move(row, to);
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

/// Turn a row of cards into a carousel: the middle one sharp, the rest further back.
/// Without this script the cards stay a plain grid.
function carousel(root) {
  const cards = [...root.querySelectorAll(".feature")];
  const dots = root.querySelector(".dots");
  let middle = 0;
  const show = (index) => {
    middle = (index + cards.length) % cards.length;
    cards.forEach((card, at) => {
      let place = (at - middle + cards.length) % cards.length;
      if (place > cards.length / 2) place -= cards.length;
      card.dataset.place = String(place);
    });
    [...dots.children].forEach((dot, at) => dot.setAttribute("aria-current", String(at === middle)));
  };
  dots.replaceChildren(...cards.map((card, at) => {
    const dot = document.createElement("button");
    dot.type = "button";
    dot.setAttribute("aria-label", card.querySelector("h3").textContent);
    dot.addEventListener("click", () => show(at));
    return dot;
  }));
  root.querySelector(".previous").addEventListener("click", () => show(middle - 1));
  root.querySelector(".next").addEventListener("click", () => show(middle + 1));
  const track = root.querySelector(".features");
  let start = null;
  track.addEventListener("pointerdown", (event) => { start = event.clientX; });
  track.addEventListener("pointercancel", () => { start = null; });
  track.addEventListener("pointerup", (event) => {
    if (start === null) return;
    const moved = event.clientX - start;
    start = null;
    if (Math.abs(moved) > 40) show(middle + (moved < 0 ? 1 : -1));
    else {
      const card = event.target.closest(".feature");
      if (card) show(cards.indexOf(card));
    }
  });
  root.classList.add("carousel");
  root.querySelector(".carousel-bar").hidden = false;
  show(0);
}

if (typeof document !== "undefined") {
  for (const root of document.querySelectorAll("[data-carousel]")) carousel(root);
  const headlines = document.querySelectorAll("[data-decode]");
  if (headlines.length > 0 && typeof IntersectionObserver === "function") {
    const seen = new IntersectionObserver((entries) => {
      for (const { isIntersecting, target } of entries) {
        if (!isIntersecting) continue;
        seen.unobserve(target);
        decode(target);
      }
    }, { threshold: 0.6 });
    for (const headline of headlines) seen.observe(headline);
  }
}
