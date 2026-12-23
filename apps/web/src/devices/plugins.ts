// The plugins the user allowed on this device (docs/adr/014-plugins-on-your-device.md). What a
// device remembers is the digest of the one file it runs, the hosts that file may call, and what
// the user entered for it. The apps keep this in Rust, which asks in a dialog of its own and puts
// secrets into the system's secure storage (`packages/native/src/modules.rs`). A browser keeps
// it in `localStorage`, and secrets only in memory: until its last tab with Copilot closes.

import type { PluginModule, PluginSummary } from "@copilot/contracts";
import { LocalError } from "@web/api/errors";
import { isNative, serverUrl } from "@web/config";
import { storage } from "@web/devices/plugin-storage";
import { serversChanged } from "@web/devices/programs";
import { readItem, removeItem, writeItem } from "@web/storage";

const GRANTS_KEY = "copilot.plugins";

/** The query key of this device's plugins. */
export const GRANTS_QUERY = ["plugin-grants"] as const;

/** What the user allowed one plugin on this device. */
export type Grant = {
  /** The plugin's tool server. */
  serverId: string;
  pluginId: string;
  sha256: string;
  hosts: string[];
  /** The address of the user's own app, without a trailing slash. */
  address: string | null;
};

/** Whether plugins can run here: a page over plain `http` has no digests to check them with. */
export function canRunPlugins(): boolean {
  return isNative() || (globalThis.isSecureContext && typeof Worker === "function");
}

/** Calls the app's `modules` plugin. */
async function call<T>(command: string, args: Record<string, unknown> = {}): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  try {
    return await invoke<T>(`plugin:modules|${command}`, args);
  } catch (error) {
    throw new LocalError(String(error));
  }
}

function stored(): Grant[] {
  try {
    return JSON.parse(readItem(GRANTS_KEY) ?? "[]");
  } catch {
    return [];
  }
}

function store(grants: Grant[]): void {
  if (grants.length === 0) removeItem(GRANTS_KEY);
  else if (!writeItem(GRANTS_KEY, JSON.stringify(grants)))
    throw new LocalError("This browser does not let Copilot store anything.");
}

export async function listGrants(): Promise<Grant[]> {
  return isNative() ? call("list", { origin: serverUrl() }) : stored();
}

/** Allows a plugin here; `false` when the user refused in the app's dialog. */
export async function allowPlugin(name: string, grant: Grant): Promise<boolean> {
  if (isNative()) {
    if (!(await call<boolean>("allow", { origin: serverUrl(), name, grant }))) return false;
  } else {
    store([...stored().filter((other) => other.serverId !== grant.serverId), grant]);
  }
  serversChanged();
  return true;
}

/** Forgets a plugin with everything it kept here. */
export async function forgetPlugin(serverId: string): Promise<void> {
  if (isNative()) await call("remove", { origin: serverUrl(), serverId });
  else {
    store(stored().filter((grant) => grant.serverId !== serverId));
    tell({ type: "forget", serverId });
  }
  await storage.clear(serverId);
  serversChanged();
}

/** Forgets every plugin, when the user signs out. */
export async function forgetPlugins(): Promise<void> {
  if (isNative()) await call("clear");
  else {
    removeItem(GRANTS_KEY);
    tell({ type: "forget" });
  }
  await storage.clear();
  serversChanged();
}

/** Whether the user allowed this very file, with these hosts. */
export function allows(grant: Grant | undefined, module: PluginModule): grant is Grant {
  return (
    grant !== undefined &&
    grant.sha256 === module.sha256 &&
    grant.hosts.join() === module.hosts.join() &&
    (grant.address === null) === (module.address === null)
  );
}

/** The grants for a plugin as it is installed now; an upgrade has to be allowed again. */
export function usable(grants: readonly Grant[], plugins: readonly PluginSummary[]): Grant[] {
  return grants.filter((grant) => {
    const module = plugins.find((plugin) => plugin.id === grant.pluginId)?.plugin.module;
    return module ? allows(grant, module) : false;
  });
}

/** What a plugin may call. */
export function origins(grant: Grant): string[] {
  return grant.address ? [...grant.hosts, new URL(grant.address).origin] : grant.hosts;
}

// Secrets of a browser. Its tabs tell each other, since any of them may run the plugins, and a new
// or reloaded one asks the others.

type Secrets = [serverId: string, key: string, value: string][];
type Note =
  | { type: "ask" }
  | { type: "secrets"; secrets: Secrets }
  | { type: "secret"; serverId: string; key: string; value: string | null }
  | { type: "forget"; serverId?: string };

const secrets = new Map<string, Map<string, string>>();
let channel: BroadcastChannel | undefined;

function keep(serverId: string, key: string, value: string | null): void {
  const kept = secrets.get(serverId) ?? new Map<string, string>();
  if (value === null) kept.delete(key);
  else kept.set(key, value);
  secrets.set(serverId, kept);
}

function hear(note: Note): void {
  switch (note.type) {
    case "ask": {
      const all: Secrets = [...secrets].flatMap(([serverId, kept]) =>
        [...kept].map(([key, value]): Secrets[number] => [serverId, key, value])
      );
      if (all.length > 0) channel?.postMessage({ type: "secrets", secrets: all } satisfies Note);
      return;
    }
    case "secrets":
      for (const [serverId, key, value] of note.secrets)
        if (!secrets.get(serverId)?.has(key)) keep(serverId, key, value);
      return;
    case "secret":
      keep(note.serverId, note.key, note.value);
      return;
    case "forget":
      if (note.serverId === undefined) secrets.clear();
      else secrets.delete(note.serverId);
  }
}

function tell(note: Note): void {
  hear(note);
  channel?.postMessage(note);
}

/** Follows the other tabs of this browser: their secrets, and what they allow. */
export function followTabs(): () => void {
  if (isNative() || typeof BroadcastChannel !== "function") return () => undefined;
  const opened = new BroadcastChannel("copilot-plugins");
  channel = opened;
  opened.onmessage = ({ data }: MessageEvent<Note>) => hear(data);
  opened.postMessage({ type: "ask" } satisfies Note);
  const follow = (event: StorageEvent) => {
    if (event.key === GRANTS_KEY || event.key === null) serversChanged();
  };
  globalThis.addEventListener("storage", follow);
  return () => {
    globalThis.removeEventListener("storage", follow);
    opened.close();
    if (channel === opened) channel = undefined;
  };
}

export async function readSecret(serverId: string, key: string): Promise<string | null> {
  if (isNative()) return call("read_secret", { origin: serverUrl(), serverId, key });
  return secrets.get(serverId)?.get(key) ?? null;
}

/** Keeps a secret of a plugin; `null` deletes it. */
export async function writeSecret(
  serverId: string,
  key: string,
  value: string | null
): Promise<void> {
  if (isNative()) await call("write_secret", { origin: serverUrl(), serverId, key, value });
  else tell({ type: "secret", serverId, key, value });
}

/** The secrets the plugin asks for that this device does not have, optional ones too. */
export async function missingSecrets(
  grant: Grant | undefined,
  module: PluginModule
): Promise<string[]> {
  if (!grant) return module.secrets.map(({ name }) => name);
  const kept = await Promise.all(
    module.secrets.map(async ({ name }) => ((await readSecret(grant.serverId, name)) ? [] : [name]))
  );
  return kept.flat();
}

/** Makes a plugin's request from the app. */
export function appFetch(serverId: string, request: unknown): Promise<unknown> {
  return call("fetch", { origin: serverUrl(), serverId, request });
}
