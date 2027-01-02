// Starts a plugin for a session of the device link: checks its file against the digest the user
// allowed, runs it in a worker of its own, and answers what it asks for.

import { apiRequest } from "@web/api/client";
import API from "@web/api/endpoints";
import { isNative } from "@web/config";
import type { Host, ProgramEvent } from "@web/devices/link";
import type { PluginRequest } from "@web/devices/plugin-runtime";
import { storage } from "@web/devices/plugin-storage";
import type { FromWorker, ToWorker } from "@web/devices/plugin-worker";
import {
  appFetch,
  type Grant,
  listGrants,
  origins,
  readSecret,
  writeSecret,
} from "@web/devices/plugins";
import { serversChanged } from "@web/devices/programs";
import { log } from "@web/logging";

/** Plugins running at once; one more is refused. */
const SESSIONS_MAX = 16;
/** A module that runs this long without a pause hangs. */
const BUSY_MAX_MS = 10_000;

/** The part of a `Worker` this file uses, so that tests can bring one. */
export type PluginWorker = Pick<Worker, "terminate"> & {
  postMessage: (message: ToWorker) => void;
  onmessage: ((event: MessageEvent<FromWorker>) => void) | null;
  onerror: ((event: ErrorEvent) => void) | null;
};

export function openWorker(): PluginWorker {
  // The server knows the file by this name.
  return new Worker(
    /* webpackChunkName: "plugin-worker" */ new URL(
      "@web/devices/plugin-worker.ts",
      import.meta.url
    ),
    { type: "module", name: "plugin" }
  );
}

/** The module, if it is still the file the user allowed. */
export async function loadModule(grant: Grant): Promise<ArrayBuffer> {
  const response = await apiRequest(API.pluginModule(grant.pluginId));
  const module = await response.arrayBuffer();
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", module));
  const hex = Array.from(digest, (byte) => byte.toString(16).padStart(2, "0")).join("");
  if (hex !== grant.sha256) {
    log("warn", "web.plugins.digest.changed", { pluginId: grant.pluginId });
    // It was upgraded: the next link leaves it to a device that allowed the new file. This one
    // first gives its answer.
    setTimeout(serversChanged, 1_000);
    throw "unknown";
  }
  return module;
}

async function answer(grant: Grant, request: PluginRequest): Promise<unknown> {
  const { serverId } = grant;
  switch (request.type) {
    case "showCode":
    case "elapsedMs":
    case "wait":
    case "commitSecret":
    case "signInEnd":
      throw new Error("Only available in plugin settings.");
    case "fetch":
      return appFetch(serverId, request);
    case "address":
      return grant.address;
    case "read":
      return storage.read(serverId, request.key);
    case "write":
      return storage.write(serverId, request.key, request.value);
    case "readSecret":
      return readSecret(serverId, request.key);
    case "writeSecret":
      return writeSecret(serverId, request.key, request.value);
  }
}

type Session = { worker: PluginWorker; end: () => void };

export function pluginHost(open: () => PluginWorker = openWorker): Host {
  const sessions = new Map<string, Session>();

  const start = async (
    serverId: string,
    id: string,
    onEvent: (event: ProgramEvent) => void
  ): Promise<void> => {
    const grant = (await listGrants()).find((item) => item.serverId === serverId);
    if (!grant) throw "unknown";
    const module = await loadModule(grant);
    if (sessions.size >= SESSIONS_MAX) throw "not_started";

    const worker = open();
    let watch: ReturnType<typeof setTimeout> | undefined;
    const end = () => {
      clearTimeout(watch);
      worker.terminate();
      sessions.delete(id);
    };
    sessions.set(id, { worker, end });
    await new Promise<void>((resolve, reject) => {
      let started = false;
      const fail = (reason: string) => {
        if (!sessions.has(id)) return;
        log("warn", "web.plugins.run.failed", { pluginId: grant.pluginId, reason });
        end();
        if (started) onEvent({ type: "closed", reason: "exited" });
        else reject("not_started");
      };
      worker.onerror = (event) => fail(event.message);
      worker.onmessage = ({ data }) => {
        if (!sessions.has(id)) return;
        switch (data.type) {
          case "started":
            started = true;
            resolve();
            return;
          case "message":
            onEvent({ type: "message", data: data.data });
            return;
          case "busy":
            clearTimeout(watch);
            if (data.running) watch = setTimeout(() => fail("It hangs."), BUSY_MAX_MS);
            return;
          case "failed":
            fail(data.reason);
            return;
          case "ask":
            void answer(grant, data.request).then(
              (value) => worker.postMessage({ type: "answer", id: data.id, value }),
              (error: unknown) =>
                worker.postMessage({
                  type: "answer",
                  id: data.id,
                  error: error instanceof Error ? error.message : String(error),
                })
            );
        }
      };
      worker.postMessage({ type: "start", module, origins: isNative() ? null : origins(grant) });
    });
  };

  return {
    start,
    send: async (id, data) => sessions.get(id)?.worker.postMessage({ type: "message", data }),
    stop: async (id) => sessions.get(id)?.end(),
  };
}
