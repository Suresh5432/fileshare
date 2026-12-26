// Puts each page's first render into its built HTML, so the text is there before any
// script runs, and for readers without one. React then takes the page over. The one script
// that runs first is named after its content, like all others.
import { createHash } from "node:crypto";
import { readFile, writeFile } from "node:fs/promises";

const start = await readFile(new URL("src/start/start.js", import.meta.url));
const startName = `start-${createHash("sha256").update(start).digest("hex").slice(0, 8)}.js`;
await writeFile(new URL(`dist/${startName}`, import.meta.url), start);

process.env.NODE_ENV = "production";
const { createServer } = await import("vite");
const vite = await createServer({ appType: "custom", logLevel: "error", mode: "production", server: { middlewareMode: true, ws: false } });
try {
  const { render, pages } = await vite.ssrLoadModule("/src/prerender.jsx");
  for (const page of pages) {
    const file = new URL(`dist/${page}.html`, import.meta.url);
    const html = await readFile(file, "utf8");
    if (!html.includes("<!--app-->")) throw new Error(`${page}.html has no place for the page`);
    if (!html.includes("<!--start-->")) throw new Error(`${page}.html has no place for the first script`);
    await writeFile(file, html.replace("<!--start-->", `<script src="/l/assets/${startName}"></script>`).replace("<!--app-->", () => render(page)));
  }
} finally {
  await vite.close();
}
