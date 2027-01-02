// The worker of one session of a plugin. The server sends this file with a policy of its own
// (`WORKER_CSP` in packages/routes/src/routes/web.rs), which lets it call other hosts.

import { pluginFetch } from "@web/devices/plugin-fetch";
import { type PluginRequest, run } from "@web/devices/plugin-runtime";

export type ToWorker =
  | {
      type: "start";
      module: ArrayBuffer;
      signIn?: boolean;
      /** What it may call from here; `null`: the page makes the plugin's requests. */
      origins: string[] | null;
    }
  | { type: "message"; data: string }
  | { type: "answer"; id: number; value?: unknown; error?: string };

export type FromWorker =
  | { type: "started" }
  | { type: "message"; data: string }
  | { type: "ask"; id: number; request: PluginRequest }
  | { type: "busy"; running: boolean }
  | { type: "failed"; reason: string };

type Waiting = { resolve: (value: unknown) => void; reject: (error: Error) => void };

const waiting = new Map<number, Waiting>();
let asked = 0;
let origins: string[] | null = null;
let receive: ((message: string) => void) | undefined;

const post = (message: FromWorker) => globalThis.postMessage(message);
const failed = (reason: unknown) => post({ type: "failed", reason: String(reason) });

function ask(request: PluginRequest): Promise<unknown> {
  if (request.type === "fetch" && origins) return pluginFetch(request, origins);
  return new Promise((resolve, reject) => {
    const id = asked++;
    waiting.set(id, { resolve, reject });
    post({ type: "ask", id, request });
  });
}

globalThis.addEventListener("message", ({ data }: MessageEvent<ToWorker>) => {
  switch (data.type) {
    case "start":
      origins = data.origins;
      run(
        data.module,
        {
          send: (message) => post({ type: "message", data: message }),
          ask,
          busy: (running) => post({ type: "busy", running }),
          failed,
        },
        data.signIn
      ).then((next) => {
        receive = next;
        post({ type: "started" });
      }, failed);
      return;
    case "message":
      receive?.(data.data);
      return;
    case "answer": {
      const request = waiting.get(data.id);
      waiting.delete(data.id);
      if (data.error === undefined) request?.resolve(data.value);
      else request?.reject(new Error(data.error));
    }
  }
});
