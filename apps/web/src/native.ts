// The Linux and Android apps show this web app and answer every request themselves
// (`packages/device`). They also receive `copilot://` links through `@tauri-apps/plugin-deep-link`
// (a tool server sign-in handed back by the browser). Browsers never load the code for either.

import { setTransport } from "@web/api/client";
import { isNative, setServerUrl } from "@web/config";

/** Sends requests through the app and learns its server; does nothing on the web. */
export async function startNative(): Promise<void> {
  if (!isNative()) return;
  const [{ nativeFetch }, { fetchApp }] = await Promise.all([
    import("@web/native-fetch"),
    import("@web/api/routes/app"),
  ]);
  setTransport({ fetch: nativeFetch, upload: null, server: () => "" });
  const { server } = await fetchApp();
  setServerUrl(server ?? undefined);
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
