import { log } from "@web/logging";
import { useSyncExternalStore } from "react";

/** How often a page that stays open asks for a new release, at most. */
const CHECK_INTERVAL = 60 * 60 * 1000;

const listeners = new Set<() => void>();
let outdated = false;

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Whether the server has a newer release than this page. A reload brings it. */
export function useOutdated(): boolean {
  return useSyncExternalStore(subscribe, () => outdated);
}

/** The worker names the scripts and styles of the release it just saved (`pwa/worker.js`). */
function compare({ data }: MessageEvent) {
  if (data?.type !== "release") return;
  const loaded = [...document.querySelectorAll("script[src], link[rel=stylesheet]")].map((tag) =>
    tag.getAttribute(tag instanceof HTMLScriptElement ? "src" : "href")
  );
  const next = !data.entries.every((entry: string) => loaded.includes(entry));
  if (next === outdated) return;
  outdated = next;
  for (const listener of listeners) listener();
}

async function register() {
  try {
    const registration = await navigator.serviceWorker.register("/service-worker.js", {
      updateViaCache: "none",
    });
    let checked = Date.now();
    document.addEventListener("visibilitychange", () => {
      if (document.visibilityState !== "visible" || Date.now() - checked < CHECK_INTERVAL) return;
      checked = Date.now();
      registration.update().catch(() => undefined);
    });
  } catch {
    log("warn", "web.pwa.register.failed");
  }
}

/** Starts the service worker in a browser. The desktop and Android apps carry their own files. */
export function startPwa(): void {
  if (!import.meta.env.PROD || "isTauri" in window || !("serviceWorker" in navigator)) return;
  navigator.serviceWorker.addEventListener("message", compare);
  if (document.readyState === "complete") void register();
  else window.addEventListener("load", () => void register(), { once: true });
}
