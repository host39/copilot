// Native builds (Tauri) send API calls through `@tauri-apps/plugin-http`, which runs them from
// Rust: no CORS, no mixed-content block, and no Android cleartext limit for a LAN server, while
// bodies still stream. Uploads go through it too, without byte progress (`XMLHttpRequest` would
// meet the limits the plugin avoids). They also receive `copilot://` links through
// `@tauri-apps/plugin-deep-link` (a tool server sign-in handed back by the browser). Both plugins
// are imported on demand, so web bundles never load them.

import { setTransport } from "@web/api/client";
import { isNative } from "@web/config";

/** Installs the plugin's `fetch` in native builds; does nothing on the web. */
export async function installNativeTransport(): Promise<void> {
  if (!isNative()) return;
  const http = await import("@tauri-apps/plugin-http");
  setTransport({ fetch: (input, init) => http.fetch(input, init), upload: null });
}

/**
 * Calls `handle` with every `copilot://` link the app receives: the one it was started with (the
 * deep-link plugin keeps it), then each one that reaches the running app (on Linux, a second
 * start hands its link over through the single-instance plugin and exits). Resolves to the
 * function that stops listening; on the web it never calls `handle`.
 */
export async function listenAppLinks(handle: (url: string) => void): Promise<() => void> {
  if (!isNative()) return () => {};
  const links = await import("@tauri-apps/plugin-deep-link");
  const each = (urls: string[] | null) => {
    for (const url of urls ?? []) handle(url);
  };
  const stop = await links.onOpenUrl(each);
  each(await links.getCurrent());
  return stop;
}
