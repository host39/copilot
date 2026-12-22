// How the page hands a request to the app under it: the command `api` of the shell
// (`packages/native`).

import { Channel, invoke } from "@tauri-apps/api/core";
import { bodiless } from "@web/api/client";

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
