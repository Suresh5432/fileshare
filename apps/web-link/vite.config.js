import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

/// Every page is its own HTML file, served by sharely-server at the address on the right.
const PAGES = { home: /^\/$/, dashboard: /^\/l\/dashboard$/, nearby: /^\/l\/nearby$/, index: /^\/l\/[0-9a-f]{32}$/,
  privacy: /^\/privacy$/, support: /^\/support$/, delete: /^\/account\/delete$/ };
const BASE = "/l/assets/";

/// `npm run dev` answers at the same addresses as the server does, and fills in what the
/// server fills in.
const sameAddresses = {
  name: "sharely-addresses",
  apply: "serve",
  configureServer({ middlewares }) {
    middlewares.use((request, _response, next) => {
      const [path, query] = request.url.split("?");
      const page = Object.keys(PAGES).find((name) => PAGES[name].test(path));
      if (page) request.url = `${BASE}${page}.html${query ? `?${query}` : ""}`;
      next();
    });
  },
  transformIndexHtml: (html) => html
    .replace("<!--start-->", `<script src="${BASE}src/start/start.js"></script>`)
    .replaceAll("{{SUPPORT_EMAIL}}", "support@example.com").replaceAll("{{BACKUP_DAYS}}", "7"),
};

const server = process.env.SHARELY_SERVER ?? "http://127.0.0.1:8080";

export default defineConfig({
  base: BASE,
  plugins: [react(), sameAddresses],
  build: {
    // The server serves one flat folder.
    assetsDir: "",
    // The Content-Security-Policy allows no data: URLs.
    assetsInlineLimit: 0,
    modulePreload: { polyfill: false },
    rolldownOptions: { input: Object.keys(PAGES).map((name) => `${name}.html`) },
  },
  server: { proxy: { "/v1": server, "/billing": server } },
});
