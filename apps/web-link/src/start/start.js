// Runs before anything is drawn, so that a reload shows neither the other theme nor the
// welcome page. Everything else waits for the page's own script. Without storage it does
// nothing.
try {
  const root = document.documentElement;
  const theme = localStorage.getItem("sharely-theme");
  if (theme === "light" || theme === "dark") root.dataset.theme = theme;
  // This browser was signed in when it last opened the account (lib/opening.js).
  if (location.pathname === "/l/dashboard" && localStorage.getItem("sharely-here")) {
    root.dataset.opening = location.hash === "#connection" && sessionStorage.getItem("sharely-connection") ? "connection" : "account";
  }
} catch { /* Storage is blocked. */ }
