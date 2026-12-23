import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import path from "node:path";
import type { RsbuildPlugin } from "@rsbuild/core";

/** Files above this size are saved for offline use when the app first asks for them. */
const PRECACHE_LIMIT = 4 * 1024 * 1024;

type Options = {
  /** Paths the server answers itself. The worker never touches a request below them. */
  serverPaths: string[];
  /** Files of `public/` that the page needs to start offline, such as a theme script. */
  publicFiles?: string[];
};

function digest(data: string | Uint8Array) {
  return createHash("sha256").update(data).digest("hex");
}

/**
 * Writes `service-worker.js` (`worker.js` with the list of this build's files), which makes the app
 * start without a connection. See `docs/pwa.md`.
 */
export function pluginPwa({ serverPaths, publicFiles = [] }: Options): RsbuildPlugin {
  return {
    name: "app-pwa",
    apply: "build",
    setup(api) {
      api.processAssets(
        { stage: "report", targets: ["web"] },
        ({ assets, compilation, sources }) => {
          const page = assets["index.html"]?.source().toString() ?? "";
          const entries = [...page.matchAll(/(?:src|href)="(\/static\/[^"]+\.(?:js|css))"/g)].map(
            (match) => match[1]
          );
          if (!entries.length)
            throw new Error("index.html names no script or style of this build.");

          const files = Object.entries(assets)
            .filter(([name]) => name.startsWith("static/") && !/\.(?:map|txt|gz|br)$/.test(name))
            .filter(([, asset]) => asset.size() <= PRECACHE_LIMIT)
            .map(([name]) => `/${name}`)
            .sort();
          const worker = readFileSync(path.join(import.meta.dirname, "worker.js"), "utf8");
          const version = digest(
            JSON.stringify([
              digest(worker),
              digest(page),
              files,
              serverPaths,
              publicFiles.map((name) =>
                digest(readFileSync(path.join(api.context.rootPath, "public", name)))
              ),
            ])
          );
          const build = { version, entries, files, publicFiles, serverPaths };
          compilation.emitAsset(
            "service-worker.js",
            new sources.RawSource(worker.replace('"__BUILD__"', () => JSON.stringify(build)))
          );
        }
      );
    },
  };
}
