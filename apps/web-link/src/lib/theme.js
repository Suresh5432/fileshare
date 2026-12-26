// Light, dark, or the system's choice, kept in this browser. Without storage, the pages
// follow the system.
const KEY = "sharely-theme";
const listeners = new Set();
let theme = "system";

export const getTheme = () => theme;
export function subscribeTheme(listener) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

function apply(chosen) {
  theme = chosen;
  const root = document.documentElement;
  if (theme === "system") delete root.dataset.theme;
  else root.dataset.theme = theme;
  for (const listener of listeners) listener();
}

export function applyStoredTheme() {
  try {
    const value = localStorage.getItem(KEY);
    if (value === "light" || value === "dark") apply(value);
  } catch {
    // No storage: the system decides.
  }
}

function choose(chosen) {
  try {
    if (chosen === "system") localStorage.removeItem(KEY);
    else localStorage.setItem(KEY, chosen);
  } catch {
    // Not kept, but it still applies to this page.
  }
  apply(chosen);
}

const systemIsDark = () => matchMedia("(prefers-color-scheme: dark)").matches;
export const isDark = (which = theme) => (which === "system" ? systemIsDark() : which === "dark");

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
export function changeTheme(chosen, button) {
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  if (still || isDark(chosen) === isDark() || typeof document.startViewTransition !== "function") return choose(chosen);
  const box = button.getBoundingClientRect();
  const x = box.left + box.width / 2;
  const y = box.top + box.height / 2;
  const far = Math.hypot(Math.max(x, innerWidth - x), Math.max(y, innerHeight - y));
  document.startViewTransition(() => choose(chosen)).ready.then(() => {
    document.documentElement.animate({
      clipPath: [ink(x, y, 0, 1, 0), ink(x, y, far * 0.4, 1.2, 9), ink(x, y, far * 1.3, 1, 9)],
      offset: [0, 0.45, 1],
    }, { duration: 850, easing: "cubic-bezier(0.5, 0, 0.3, 1)", fill: "both", pseudoElement: "::view-transition-new(root)" });
  }).catch(() => {
    // Skipped, as in a page in the background: the theme has changed all the same.
  });
}
