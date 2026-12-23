// The network of a plugin in a browser: its worker calls `fetch` itself, for the origins the user
// allowed and no others. In the apps, Rust makes these requests (`packages/native/src/modules.rs`).

import type { FetchRequest } from "@web/devices/plugin-runtime";

const TIMEOUT_MS = 30_000;
const RESPONSE_MAX_BYTES = 8 * 1_024 * 1_024;

export type PluginResponse = { status: number /** Base64. */; body: string };

/** The URL of a request, if it is one of the plugin's `origins`. */
export function allowedUrl(text: string, origins: readonly string[]): URL {
  const url = URL.canParse(text) ? new URL(text) : undefined;
  // A `blob:` URL has the origin of the page that made it.
  const web = url?.protocol === "https:" || url?.protocol === "http:";
  if (!url || !web || url.username || url.password || !origins.includes(url.origin))
    throw new Error("The plugin may not call this address.");
  return url;
}

function decode(base64: string): Uint8Array<ArrayBuffer> {
  return Uint8Array.from(atob(base64), (character) => character.charCodeAt(0));
}

function encode(chunks: readonly Uint8Array[]): string {
  let binary = "";
  for (const chunk of chunks)
    for (let start = 0; start < chunk.length; start += 8_192)
      binary += String.fromCharCode(...chunk.subarray(start, start + 8_192));
  return btoa(binary);
}

async function readBody(response: Response): Promise<Uint8Array[]> {
  const chunks: Uint8Array[] = [];
  let size = 0;
  const reader = response.body?.getReader();
  while (reader) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.length;
    if (size > RESPONSE_MAX_BYTES) {
      void reader.cancel();
      throw new Error("The answer is too large.");
    }
    chunks.push(value);
  }
  return chunks;
}

export async function pluginFetch(
  request: FetchRequest,
  origins: readonly string[]
): Promise<PluginResponse> {
  const url = allowedUrl(request.url, origins);
  let response: Response;
  try {
    response = await fetch(url, {
      method: request.method,
      headers: request.headers,
      body: request.body === null ? undefined : decode(request.body),
      credentials: "omit",
      redirect: "manual",
      referrerPolicy: "no-referrer",
      cache: "no-store",
      signal: AbortSignal.timeout(TIMEOUT_MS),
    });
  } catch {
    // A browser does not say whether the server is down or refuses this page (CORS).
    throw new Error(`${url.origin} cannot be reached, or does not allow this page to call it.`);
  }
  if (response.type === "opaqueredirect") throw new Error("The answer is a redirect.");
  return { status: response.status, body: encode(await readBody(response)) };
}
