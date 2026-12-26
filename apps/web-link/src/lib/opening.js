// Whether this browser is signed in, for the next time the page loads: `start.js` then
// shows the account opening instead of the welcome page. It says nothing about whose.
const KEY = "sharely-here";

// What the top bar shows of the account, for a reload of this tab.
const TOP = "sharely-top";

/// What the top bar showed before a reload, while the account is opening again.
export function keptTop() {
  if (!document.documentElement.dataset.opening) return null;
  try {
    return JSON.parse(sessionStorage.getItem(TOP));
  } catch {
    return null;
  }
}

/// The account is open, or it is clear that something is asked of the visitor first.
export function settled(open, top) {
  try {
    if (open) {
      localStorage.setItem(KEY, "yes");
      sessionStorage.setItem(TOP, JSON.stringify(top));
    } else {
      localStorage.removeItem(KEY);
      sessionStorage.removeItem(TOP);
    }
  } catch { /* The welcome page shows for a moment. */ }
  delete document.documentElement.dataset.opening;
}
