// Runs the WebAssembly module of a plugin (docs/adr/014-plugins-on-your-device.md) inside its
// worker. The module has the four imports below and nothing else: no page, no session, no files.

/** A module larger than this in memory is stopped. */
const MEMORY_MAX_BYTES = 256 * 1_024 * 1_024;
/** The longest message or request, either way. */
export const MESSAGE_MAX_BYTES = 12 * 1_024 * 1_024;
/** Requests under way at once; one more fails. */
const REQUESTS_MAX = 32;
/** The most `crypto.getRandomValues` fills at once. */
const RANDOM_CHUNK_BYTES = 65_536;

export type FetchRequest = {
  type: "fetch";
  method: string;
  url: string;
  headers: [string, string][];
  /** Base64. */
  body: string | null;
};

/** What a module may ask for. */
export type PluginRequest =
  | FetchRequest
  | { type: "address" }
  | { type: "elapsedMs" }
  | { type: "showCode"; uri: string; code: string; seconds: number }
  | { type: "wait"; seconds: number }
  | { type: "commitSecret"; key: string; value: string }
  | { type: "signInEnd" }
  | { type: "read" | "readSecret"; key: string }
  | { type: "write" | "writeSecret"; key: string; value: string | null };

export type PluginHost = {
  /** Takes one MCP message for the server. */
  send: (message: string) => void;
  /** Answers a request, or rejects with an error whose message the module gets. */
  ask: (request: PluginRequest) => Promise<unknown>;
  /** Says when the module starts and stops running, so that one that hangs is noticed. */
  busy: (running: boolean) => void;
  /** The module broke or passed a limit. It gets nothing after this. */
  failed: (reason: unknown) => void;
};

type Exports = {
  memory: WebAssembly.Memory;
  copilot_allocate: (length: number) => number;
  copilot_receive: (pointer: number, length: number) => void;
  copilot_answer: (request: number, pointer: number, length: number) => void;
  copilot_sign_in?: () => void;
};

const KEY_MAX_LENGTH = 512;

/** The request as this file's types have it; the module's JSON can be anything. */
export function parseRequest(value: unknown): PluginRequest {
  const request = (value ?? {}) as Record<string, unknown>;
  const { type, key } = request;
  switch (type) {
    case "address":
      return { type };
    case "fetch": {
      const { method, url, headers, body } = request;
      const pairs = Array.isArray(headers) ? headers : [];
      const valid = pairs.every(
        (pair) =>
          Array.isArray(pair) && pair.length === 2 && pair.every((part) => typeof part === "string")
      );
      if (typeof method !== "string" || typeof url !== "string" || !valid) break;
      return { type, method, url, headers: pairs, body: typeof body === "string" ? body : null };
    }
    case "read":
    case "readSecret":
      if (!isKey(key)) break;
      return { type, key };
    case "write":
    case "writeSecret":
      if (!isKey(key)) break;
      return { type, key, value: typeof request.value === "string" ? request.value : null };
  }
  return privateRequest(request);
}

function privateRequest(request: Record<string, unknown>): PluginRequest {
  const { type, key } = request;
  switch (type) {
    case "elapsedMs":
    case "signInEnd":
      return { type };
    case "showCode":
    case "wait": {
      const { uri, code, seconds } = request;
      if (typeof seconds !== "number" || !Number.isInteger(seconds) || seconds < 1 || seconds > 900)
        break;
      if (type === "wait") return { type, seconds };
      if (typeof uri !== "string" || typeof code !== "string" || !/^[A-Za-z0-9-]{4,32}$/.test(code))
        break;
      return { type, uri, code, seconds };
    }
    case "commitSecret":
      if (!isKey(key) || typeof request.value !== "string" || !request.value) break;
      return { type, key, value: request.value };
  }
  throw new Error("Copilot does not know this request.");
}

function isKey(key: unknown): key is string {
  return typeof key === "string" && key !== "" && key.length <= KEY_MAX_LENGTH;
}

/** Starts a module; the result hands it one MCP message of the server. */
export async function run(
  bytes: BufferSource,
  host: PluginHost,
  signIn = false
): Promise<(message: string) => void> {
  const encoder = new TextEncoder();
  const decoder = new TextDecoder();
  let ended = false;
  let requests = 0;
  let waiting = 0;
  let exports: Exports;

  // Wasm hands over 32-bit numbers with a sign.
  const view = (pointer: number, length: number) =>
    new Uint8Array(exports.memory.buffer, pointer >>> 0, length >>> 0);
  const read = (pointer: number, length: number) => {
    if (length >>> 0 > MESSAGE_MAX_BYTES) throw new Error("The message is too long.");
    return decoder.decode(view(pointer, length));
  };

  /** Runs the module, which ends for good when it breaks. */
  const enter = (work: () => void) => {
    if (ended) return;
    host.busy(true);
    try {
      work();
      if (exports.memory.buffer.byteLength > MEMORY_MAX_BYTES)
        throw new Error("The plugin uses too much memory.");
    } catch (error) {
      ended = true;
      host.failed(error);
    } finally {
      host.busy(false);
    }
  };
  const write = (text: string): [number, number] => {
    const data = encoder.encode(text);
    const pointer = exports.copilot_allocate(data.length);
    view(pointer, data.length).set(data);
    return [pointer, data.length];
  };

  const answer = async (request: string): Promise<unknown> => {
    if (waiting > REQUESTS_MAX) throw new Error("The plugin has too many requests under way.");
    return host.ask(parseRequest(JSON.parse(request)));
  };
  const copilot = {
    send: (pointer: number, length: number) => {
      if (signIn) throw new Error("Sign-in has no MCP connection.");
      host.send(read(pointer, length));
    },
    request: (pointer: number, length: number) => {
      const id = requests++;
      const text = read(pointer, length);
      waiting += 1;
      void answer(text)
        .then(
          (value) => ({ value: value ?? null }),
          (error: unknown) => ({ error: error instanceof Error ? error.message : String(error) })
        )
        .then((reply) => {
          waiting -= 1;
          enter(() => exports.copilot_answer(id, ...write(JSON.stringify(reply))));
        });
      return id;
    },
    now: () => Date.now(),
    random: (pointer: number, length: number) => {
      const target = view(pointer, length);
      for (let start = 0; start < target.length; start += RANDOM_CHUNK_BYTES)
        crypto.getRandomValues(target.subarray(start, start + RANDOM_CHUNK_BYTES));
    },
  };

  host.busy(true);
  try {
    const { instance } = await WebAssembly.instantiate(bytes, { copilot });
    exports = instance.exports as Exports;
  } finally {
    host.busy(false);
  }
  if (signIn) {
    const action = exports.copilot_sign_in;
    if (!action) throw new Error("The plugin has no sign-in action.");
    enter(action);
    return () => undefined;
  }
  return (message) => enter(() => exports.copilot_receive(...write(message)));
}
