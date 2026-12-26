// Light, dark, or the system's choice, kept in this browser. Without this script, or
// without storage, the pages follow the system.
const KEY = "sharely-theme";
const root = document.documentElement;

function stored() {
  try {
    const value = localStorage.getItem(KEY);
    return value === "light" || value === "dark" ? value : "system";
  } catch {
    return "system";
  }
}

function apply(theme) {
  if (theme === "system") delete root.dataset.theme;
  else root.dataset.theme = theme;
  for (const button of document.querySelectorAll("[data-theme-choice]")) {
    button.setAttribute("aria-pressed", String(button.dataset.themeChoice === theme));
  }
}

/// The outline of a blot of ink `radius` wide around a point, with `drops` beside it.
/// Always the same number of points, so one outline can turn into another.
function ink(x, y, radius, spread, size) {
  const round = (cx, cy, points, reach) => `M${Array.from({ length: points }, (_, index) => {
    const angle = (index / points) * 2 * Math.PI;
    const at = reach(angle);
    return `${(cx + Math.cos(angle) * at).toFixed(1)} ${(cy + Math.sin(angle) * at).toFixed(1)}`;
  }).join("L")}Z`;
  const blot = round(x, y, 260, (angle) =>
    radius * (1 + 0.1 * Math.sin(3 * angle + 1) + 0.06 * Math.sin(7 * angle) + 0.03 * Math.sin(17 * angle + 2)));
  const drops = Array.from({ length: 9 }, (_, index) => {
    const angle = index * 2.4;
    const away = radius * (spread + 0.09 * (index % 3));
    return round(x + Math.cos(angle) * away, y + Math.sin(angle) * away, 14, () => size * (1 + (index % 4) * 0.6));
  });
  return `path("${blot}${drops.join("")}")`;
}

/// Change the theme, the new one spreading out from the button like ink.
function wipe(theme, button) {
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const dark = theme === "system" ? matchMedia("(prefers-color-scheme: dark)").matches : theme === "dark";
  if (still || dark === isDark() || typeof document.startViewTransition !== "function") return choose(theme);
  const box = button.getBoundingClientRect();
  const x = box.left + box.width / 2;
  const y = box.top + box.height / 2;
  const far = Math.hypot(Math.max(x, innerWidth - x), Math.max(y, innerHeight - y));
  document.startViewTransition(() => choose(theme)).ready.then(() => {
    root.animate({
      clipPath: [ink(x, y, 0, 1, 0), ink(x, y, far * 0.4, 1.2, 9), ink(x, y, far * 1.3, 1, 9)],
      offset: [0, 0.45, 1],
    }, { duration: 850, easing: "cubic-bezier(0.5, 0, 0.3, 1)", fill: "both", pseudoElement: "::view-transition-new(root)" });
  }).catch(() => {
    // Skipped, as in a page in the background: the theme has changed all the same.
  });
}

function choose(theme) {
  try {
    if (theme === "system") localStorage.removeItem(KEY);
    else localStorage.setItem(KEY, theme);
  } catch {
    // Not kept, but it still applies to this page.
  }
  apply(theme);
}

const isDark = () => (root.dataset.theme
  ?? (matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light")) === "dark";

for (const button of document.querySelectorAll("[data-theme-toggle]")) {
  button.hidden = false;
  button.addEventListener("click", () => wipe(isDark() ? "light" : "dark", button));
}
for (const button of document.querySelectorAll("[data-theme-choice]")) {
  button.addEventListener("click", () => wipe(button.dataset.themeChoice, button));
}
apply(stored());
