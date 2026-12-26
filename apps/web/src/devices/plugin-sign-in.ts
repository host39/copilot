// A sign-in lives only in Settings. It has a worker of its own and never joins the device link.
import { isNative, serverUrl } from "@web/config";
import { allowedUrl } from "@web/devices/plugin-fetch";
import { loadModule, openWorker, type PluginWorker } from "@web/devices/plugin-host";
import type { PluginRequest } from "@web/devices/plugin-runtime";
import { storage } from "@web/devices/plugin-storage";
import {
  actionRevision,
  appFetch,
  commitSecret,
  type Grant,
  listGrants,
  readSecret,
  sameGrant,
  supportsPrivateAction,
} from "@web/devices/plugins";
import { onServersChanged } from "@web/devices/programs";

export type Verification = { uri: string; code: string };
type Settings = {
  signal: AbortSignal;
  show: (verification?: Verification) => void;
};

const active = new Set<string>();
const CLEANUP_MS = 35_000;
const LIMIT_MS = 900_000;

export async function supportsSignIn(grant: Grant): Promise<boolean> {
  if (!supportsPrivateAction() || !grant.address || new URL(grant.address).protocol !== "https:")
    return false;
  const module = await WebAssembly.compile(await loadModule(grant));
  return WebAssembly.Module.exports(module).some(
    (item) => item.kind === "function" && item.name === "copilot_sign_in"
  );
}

async function current(grant: Grant): Promise<boolean> {
  return (await listGrants()).some((saved) => sameGrant(saved, grant));
}

/** Deny duplicates and discard all error details. A plugin error can contain credentials. */
export async function signIn(
  grant: Grant,
  settings: Settings,
  open: () => PluginWorker = openWorker
): Promise<boolean> {
  const { serverId, address } = grant;
  const copilot = serverUrl();
  if (copilot === undefined || !supportsPrivateAction() || !address || active.has(serverId))
    return false;
  active.add(serverId);
  try {
    const url = new URL(address);
    if (url.protocol !== "https:" || url.username || url.password || url.search || url.hash)
      return false;
    const begin = async () => {
      const revision = await actionRevision(grant);
      if (copilot !== serverUrl()) return false;
      const module = await loadModule(grant);
      if (copilot !== serverUrl() || !(await current(grant))) return false;
      if (copilot !== serverUrl() || settings.signal.aborted) return false;
      return runAction(grant, revision, copilot, url.origin, module, open(), settings);
    };
    // A browser may have the same plugin open on several tabs.
    const locks = globalThis.navigator?.locks;
    return locks
      ? await locks.request(`copilot-sign-in:${serverId}`, { ifAvailable: true }, (lock) =>
          lock ? begin() : false
        )
      : await begin();
  } catch {
    return false;
  } finally {
    active.delete(serverId);
  }
}

function runAction(
  grant: Grant,
  revision: string | null,
  copilot: string,
  origin: string,
  module: ArrayBuffer,
  worker: PluginWorker,
  { signal, show }: Settings
): Promise<boolean> {
  return new Promise((resolve) => {
    const { serverId } = grant;
    const secrets = new Map<string, string | null>();
    let shown = false;
    let canceled = false;
    let saving = false;
    let saved = false;
    let ended = false;
    const startedAt = performance.now();
    let expiresAt = startedAt + LIMIT_MS;
    let deadline = Date.now() + LIMIT_MS;
    let resume: (() => void) | undefined;
    let watch: ReturnType<typeof setTimeout> | undefined;
    let timer = setTimeout(cancel, LIMIT_MS);
    const stop = onServersChanged(() => {
      if (copilot !== serverUrl()) return cancel();
      void current(grant).then((allowed) => {
        if (!allowed || copilot !== serverUrl()) cancel();
      }, cancel);
    });
    // A wall-clock adjustment cannot extend the grant. Keep the wall deadline too, since
    // performance.now() can pause while a device sleeps.
    const live = () =>
      !ended &&
      !canceled &&
      !saving &&
      !saved &&
      performance.now() < expiresAt &&
      Date.now() < deadline &&
      copilot === serverUrl();

    function finish() {
      if (ended || saving) return;
      ended = true;
      stop();
      signal.removeEventListener("abort", cancel);
      clearTimeout(watch);
      clearTimeout(timer);
      resume?.();
      worker.terminate();
      resolve(saved);
    }

    // The caller can still cancel a pending approval or revoke a late result at the same server.
    function cancel() {
      if (ended || canceled || saving || saved) return;
      canceled = true;
      show();
      clearTimeout(timer);
      timer = setTimeout(finish, CLEANUP_MS);
      resume?.();
    }

    async function commit(key: string, value: string) {
      if (!shown || !live()) return false;
      let started = false;
      try {
        const accepted = await commitSecret(grant, secrets, revision, key, value, () => {
          if (!live()) return false;
          saving = true;
          started = true;
          return true;
        });
        if (!accepted) return false;
        saved = accepted;
        clearTimeout(timer);
        timer = setTimeout(finish, CLEANUP_MS);
        return true;
      } finally {
        if (started) saving = false;
      }
    }

    function display(request: Extract<PluginRequest, { type: "showCode" }>) {
      if (!live() || shown) return false;
      const url = allowedUrl(request.uri, [origin]);
      if (url.search || url.hash) {
        cancel();
        return false;
      }
      shown = true;
      expiresAt = Math.min(expiresAt, performance.now() + request.seconds * 1000);
      deadline = Math.min(deadline, Date.now() + request.seconds * 1000);
      clearTimeout(timer);
      timer = setTimeout(cancel, Math.min(expiresAt - performance.now(), deadline - Date.now()));
      show({ uri: url.href, code: request.code });
      return true;
    }

    function pause(seconds: number) {
      if (!live() || !shown || resume) return false;
      return new Promise<boolean>((done) => {
        const timeout = setTimeout(wake, seconds * 1000);
        function wake() {
          clearTimeout(timeout);
          resume = undefined;
          done(live());
        }
        resume = wake;
      });
    }

    async function snapshot(key: string) {
      if (!live() || (shown && !secrets.has(key))) return null;
      if (!secrets.has(key)) secrets.set(key, await readSecret(serverId, key));
      return secrets.get(key);
    }

    async function answer(request: PluginRequest): Promise<unknown> {
      if (request.type !== "signInEnd" && copilot !== serverUrl()) {
        cancel();
        throw new Error("The Copilot server changed.");
      }
      switch (request.type) {
        case "address":
          return grant.address;
        case "fetch":
          allowedUrl(request.url, [origin]);
          return appFetch(serverId, request);
        case "read":
          return live() ? storage.read(serverId, request.key) : null;
        case "readSecret":
          return snapshot(request.key);
        case "write":
        case "writeSecret":
          throw new Error("Private sign-in can only commit a session.");
        case "showCode":
          return display(request);
        case "elapsedMs":
          return live() ? Math.floor(performance.now() - startedAt) : null;
        case "wait":
          return pause(request.seconds);
        case "commitSecret":
          return commit(request.key, request.value);
        case "signInEnd":
          finish();
      }
    }

    signal.addEventListener("abort", cancel);
    worker.onerror = (event) => {
      event.preventDefault();
      finish();
    };
    worker.onmessage = ({ data }) => {
      if (ended) return;
      switch (data.type) {
        case "started":
          return;
        case "busy":
          clearTimeout(watch);
          if (data.running) watch = setTimeout(finish, 10_000);
          return;
        case "ask":
          void answer(data.request).then(
            (value) => {
              if (!ended) worker.postMessage({ type: "answer", id: data.id, value });
            },
            () => {
              if (data.request.type === "showCode") cancel();
              if (!ended) worker.postMessage({ type: "answer", id: data.id, error: "Refused." });
            }
          );
          return;
        case "message":
        case "failed":
          finish();
      }
    };
    worker.postMessage({
      type: "start",
      signIn: true,
      module,
      origins: isNative() ? null : [origin],
    });
  });
}
