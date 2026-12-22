// The Linux and Android apps show this web app and answer every request themselves
// (`packages/device`): the page hands each one to the command `api` of the shell
// (`packages/native`). They also receive `copilot://` links through `@tauri-apps/plugin-deep-link`
// (a tool server sign-in handed back by the browser), which web bundles never load.

import { Channel, invoke } from "@tauri-apps/api/core";
import { bodiless, setTransport } from "@web/api/client";
import { fetchApp } from "@web/api/routes/app";
import { isNative, setServerUrl } from "@web/config";

type Head = { status: number; headers: [string, string][] };

/** A piece of a body, or whether all of it came. Android's web view gets lists of numbers. */
type Message = ArrayBuffer | number[] | boolean;

/**
 * `fetch` for a path that the app answers or sends to the server. The body streams: its pieces
 * come on a channel of their own.
 */
export async function nativeFetch(path: string, init: RequestInit = {}): Promise<Response> {
  const { signal } = init;
  const cancelled = () => new DOMException("The request was cancelled.", "AbortError");
  // Turns a form into bytes and names its boundary.
  const request = new Response(init.body);
  const bytes = await request.arrayBuffer();
  if (signal?.aborted) throw cancelled();

  const channel = new Channel<Message>();
  const cancel = () => void invoke("cancel", { id: channel.id });
  let done = () => {};
  const body = new ReadableStream<Uint8Array>({
    start: (stream) => {
      const abort = () => {
        done();
        cancel();
        stream.error(cancelled());
      };
      done = () => {
        signal?.removeEventListener("abort", abort);
        channel.onmessage = () => {};
      };
      signal?.addEventListener("abort", abort, { once: true });
      channel.onmessage = (message) => {
        if (typeof message !== "boolean") {
          stream.enqueue(new Uint8Array(message));
          return;
        }
        done();
        if (message) stream.close();
        else stream.error(new TypeError("The answer broke off."));
      };
    },
    cancel: () => {
      done();
      cancel();
    },
  });

  const given = new Headers(init.headers);
  const headers: Record<string, string> = {
    "x-method": init.method ?? "GET",
    "x-path": path,
    "x-channel": channel.toJSON(),
  };
  // The shell sets `Accept` and `Content-Type` of its own on the way.
  const passed = {
    authorization: given.get("Authorization"),
    "x-accept": given.get("Accept"),
    "x-type": given.get("Content-Type") ?? request.headers.get("Content-Type"),
    "x-request-id": given.get("X-Request-Id"),
  };
  for (const [name, value] of Object.entries(passed)) {
    if (value) headers[name] = value;
  }

  let head: Head;
  try {
    head = await invoke<Head>("api", bytes, { headers });
  } catch (error) {
    done();
    throw signal?.aborted ? cancelled() : new TypeError(String(error));
  }
  return new Response(bodiless(head.status) ? null : body, {
    status: head.status,
    headers: head.headers,
  });
}

/** Sends requests through the app and learns its server; does nothing on the web. */
export async function startNative(): Promise<void> {
  if (!isNative()) return;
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
