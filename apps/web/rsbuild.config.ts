import path from "node:path";
import { defineConfig } from "@rsbuild/core";
import { pluginReact } from "@rsbuild/plugin-react";
import { pluginPwa } from "#pwa";

// Where the dev server forwards `/api` and `/health`: the API of this checkout. The web client calls
// its own origin, so development needs no CORS.
const apiTarget = process.env.API_PROXY_TARGET || "http://localhost:3000";

// apps/apk: when a phone must reach the dev server over the network (`tauri android dev` with
// `--host`), Tauri sets TAURI_DEV_HOST to this machine's address; the server listens there and the
// live-reload socket connects there. Tauri sets TAURI_ENV_PLATFORM for the dev server it starts,
// which must take port 4000 (`devUrl`) rather than move to a free one.
const tauriHost = process.env.TAURI_DEV_HOST;
const tauri = Boolean(process.env.TAURI_ENV_PLATFORM);

// The optional features the bundle is built with: `FEATURE_MEMORY=false pnpm build` leaves the
// memory screens out, and the others work the same way. The names are the server's own switches
// (docs/ENV.md, Optional Features); `src/env.d.ts` declares the constants.
const features = Object.fromEntries(
  ["MEMORY", "RETRIEVAL", "RAG", "SPECIALISTS", "PLUGINS"].map((name) => [
    `BUILD_${name}`,
    JSON.stringify(process.env[`FEATURE_${name}`]?.toLowerCase() !== "false"),
  ])
);

export default defineConfig({
  plugins: [
    pluginReact(),
    pluginPwa({
      serverPaths: ["/api", "/health", "/.well-known", "/mcp"],
      publicFiles: ["/theme.js"],
    }),
  ],
  source: { define: features },
  html: {
    title: "Copilot",
    template: "./index.html",
    meta: {
      // `resizes-content` keeps the composer above the on-screen keyboard.
      viewport: "width=device-width, initial-scale=1, interactive-widget=resizes-content",
      // Both schemes; `public/theme.js` narrows it to a scheme the user pinned.
      "color-scheme": "light dark",
      description: "A self-hosted chat client for any model provider.",
      "theme-color-light": {
        name: "theme-color",
        content: "#ffffff",
        media: "(prefers-color-scheme: light)",
      },
      "theme-color-dark": {
        name: "theme-color",
        content: "#0f1b33",
        media: "(prefers-color-scheme: dark)",
      },
    },
    tags: [
      // Before the first paint, and not deferred, so a pinned scheme never flashes.
      { tag: "script", attrs: { src: "/theme.js" }, head: true, append: true },
      // Installable from the browser (Android, Linux) before the native apps exist.
      { tag: "link", attrs: { rel: "manifest", href: "/manifest.webmanifest" }, head: true },
      { tag: "link", attrs: { rel: "icon", href: "/icons/icon.svg", type: "image/svg+xml" } },
      { tag: "link", attrs: { rel: "icon", href: "/icons/icon-192.png", sizes: "192x192" } },
      { tag: "link", attrs: { rel: "apple-touch-icon", href: "/icons/apple-touch-icon.png" } },
    ],
  },
  // Fonts stay files: the Content Security Policy allows none in a data: address.
  output: { dataUriLimit: { font: 0 } },
  server: {
    port: 4000,
    strictPort: tauri,
    ...(tauriHost ? { host: tauriHost } : {}),
    proxy: {
      "/api": apiTarget,
      "/health": apiTarget,
    },
  },
  dev: tauriHost ? { client: { protocol: "ws", host: tauriHost, port: 4000 } } : {},
  resolve: {
    alias: {
      "@web": path.join(import.meta.dirname, "src"),
      "@contracts": path.join(import.meta.dirname, "../../packages/contracts/ts"),
    },
  },
});
