// Puts each page's first render into its built HTML, so the text is there before any
// script runs, and for readers without one. React then takes the page over.
import { readFile, writeFile } from "node:fs/promises";

process.env.NODE_ENV = "production";
const { createServer } = await import("vite");
const vite = await createServer({ appType: "custom", logLevel: "error", mode: "production", server: { middlewareMode: true, ws: false } });
try {
  const { render, pages } = await vite.ssrLoadModule("/src/prerender.jsx");
  for (const page of pages) {
    const file = new URL(`dist/${page}.html`, import.meta.url);
    const html = await readFile(file, "utf8");
    if (!html.includes("<!--app-->")) throw new Error(`${page}.html has no place for the page`);
    await writeFile(file, html.replace("<!--app-->", () => render(page)));
  }
} finally {
  await vite.close();
}
