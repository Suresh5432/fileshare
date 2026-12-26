import { useEffect } from "react";
import { createRoot, hydrateRoot } from "react-dom/client";
import { applyStoredTheme } from "./lib/theme.js";
import "./styles/index.css";

/// Marks the page once React answers its buttons, for the browser tests.
function Ready({ children }) {
  useEffect(() => { document.documentElement.dataset.ready = "yes"; }, []);
  return children;
}

/// Start a page: take over the built HTML, or draw it from nothing under `npm run dev`.
export function mount(page) {
  applyStoredTheme();
  const root = document.getElementById("root");
  const app = <Ready>{page}</Ready>;
  if (root.firstElementChild) hydrateRoot(root, app);
  else createRoot(root).render(app);
}
