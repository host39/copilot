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

export function sameGrant(saved: Grant, grant: Grant): boolean {
  return (
    saved.serverId === grant.serverId &&
    saved.pluginId === grant.pluginId &&
    saved.address === grant.address &&
    saved.sha256 === grant.sha256 &&
    saved.hosts.join() === grant.hosts.join()
  );
}

/** Allows a plugin here; `false` when the user refused in the app's dialog. */
export async function allowPlugin(name: string, grant: Grant): Promise<boolean> {
  if (isNative()) {
    if (!(await call<boolean>("allow", { origin: serverUrl(), name, grant }))) return false;
  } else {
    await changeBrowser(() => {
      const { serverId } = grant;
      requireCurrent(serverId);
      store([...stored().filter((other) => other.serverId !== serverId), grant]);
      publish(serverId, secrets.get(serverId) ?? new Map());
    });
  }
  serversChanged();
  return true;
}

/** Forgets a plugin with everything it kept here. */
export async function forgetPlugin(serverId: string): Promise<void> {
  if (isNative()) await call("remove", { origin: serverUrl(), serverId });
  else {
    await changeBrowser(() => {
      store(stored().filter((grant) => grant.serverId !== serverId));
      forgetHere(serverId);
    });
  }
  await storage.clear(serverId);
  serversChanged();
}

/** Forgets every plugin, when the user signs out. */
export async function forgetPlugins(): Promise<void> {
  if (isNative()) await call("clear");
  else {
    await changeBrowser(() => {
      for (const { serverId } of stored()) forgetHere(serverId);
      removeItem(GRANTS_KEY);
      revisions.clear();
      secrets.clear();
    });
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

type Note =
  | { type: "ask" }
  | { type: "snapshot"; serverId: string; revision: string; entries: [string, string][] }
  | { type: "forget"; serverId: string };

const secrets = new Map<string, Map<string, string>>();
const revisions = new Map<string, string>();
let channel: BroadcastChannel | undefined;

const revisionKey = (id: string) => `copilot.plugins.revision.${id}`;

export function supportsPrivateAction(): boolean {
  return isNative() || (!!globalThis.navigator?.locks && typeof BroadcastChannel === "function");
}

// A revision is an unrelated random identifier. The values and their names stay in memory.
function isCurrent(id: string): boolean {
  return !supportsPrivateAction() || (revisions.get(id) ?? null) === readItem(revisionKey(id));
}

function requireCurrent(id: string) {
  if (!isCurrent(id)) {
    channel?.postMessage({ type: "ask" } satisfies Note);
    throw new LocalError("Plugin settings changed in another tab. Wait a moment and try again.");
  }
}

function share(serverId: string, revision: string, entries: Map<string, string>) {
  channel?.postMessage({
    type: "snapshot",
    serverId,
    revision,
    entries: [...entries],
  } satisfies Note);
}

function publish(id: string, next: Map<string, string>) {
  const revision = crypto.randomUUID();
  if (supportsPrivateAction() && !writeItem(revisionKey(id), revision))
    throw new LocalError("The browser cannot save the plugin settings.");
  revisions.set(id, revision);
  secrets.set(id, next);
  share(id, revision, next);
}

function forgetHere(serverId: string) {
  removeItem(revisionKey(serverId));
  secrets.delete(serverId);
  revisions.delete(serverId);
  channel?.postMessage({ type: "forget", serverId } satisfies Note);
}

function hear(note: Note): void {
  if (note.type === "ask") {
    for (const [id, revision] of revisions)
      if (isCurrent(id)) share(id, revision, secrets.get(id) ?? new Map());
    return;
  }
  const { serverId } = note;
  const revision = readItem(revisionKey(serverId));
  if (note.type === "forget") {
    if (revision === null) {
      secrets.delete(serverId);
      revisions.delete(serverId);
    }
  } else if (!supportsPrivateAction() || note.revision === revision) {
    secrets.set(serverId, new Map(note.entries));
    revisions.set(serverId, note.revision);
  }
}

// Serialize browser writes, including settings and forgetting all grants. A shared lock lives
// as long as the page. Only the first page after every other tab closed drops old revisions.
let joined = false;
async function changeBrowser<T>(change: () => T): Promise<T> {
  const locks = globalThis.navigator?.locks;
  if (!locks || !supportsPrivateAction()) return change();
  return locks.request("copilot-plugin-storage", async () => {
    if (!joined) {
      const tabs = "copilot-plugin-tabs";
      await locks.request(tabs, { ifAvailable: true }, (first) => {
        if (first) for (const grant of stored()) removeItem(revisionKey(grant.serverId));
        void locks.request(tabs, { mode: "shared" }, () => new Promise<void>(() => undefined));
        joined = true;
      });
    }
    return change();
  });
}

export async function actionRevision(grant: Grant): Promise<string | null> {
  if (isNative()) return null;
  return changeBrowser(() => {
    requireCurrent(grant.serverId);
    return revisions.get(grant.serverId) ?? null;
  });
}

/** Follows the other tabs of this browser: their secrets, and what they allow. */
export function followTabs(): () => void {
  if (isNative() || typeof BroadcastChannel !== "function") return () => undefined;
  const opened = new BroadcastChannel("copilot-plugins");
  channel = opened;
  opened.onmessage = ({ data }: MessageEvent<Note>) => hear(data);
  void changeBrowser(() => {
    if (channel === opened) opened.postMessage({ type: "ask" } satisfies Note);
  });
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
  if (isNative())
    await call("write_secret", { origin: serverUrl(), serverId, key, value, expected: null });
  else
    await changeBrowser(() => {
      requireCurrent(serverId);
      const next = new Map(secrets.get(serverId));
      if (value === null) next.delete(key);
      else next.set(key, value);
      publish(serverId, next);
    });
}

/** Compare and replace in one operation in the storage that owns the current value. */
export async function commitSecret(
  grant: Grant,
  before: ReadonlyMap<string, string | null>,
  revision: string | null,
  key: string,
  value: string,
  begin: () => boolean
): Promise<boolean> {
  if (!before.has(key)) return false;
  const { serverId } = grant;
  if (isNative()) {
    if (!begin()) return false;
    return call("write_secret", {
      origin: serverUrl(),
      serverId,
      key,
      value,
      expected: { grant, values: Object.fromEntries(before) },
    });
  }
  return changeBrowser(() => {
    if (!isCurrent(serverId) || readItem(revisionKey(serverId)) !== revision) return false;
    if (!stored().some((saved) => sameGrant(saved, grant))) return false;
    const current = secrets.get(serverId);
    for (const [name, previous] of before) {
      if ((current?.get(name) ?? null) !== previous) return false;
    }
    if (!begin()) return false;
    publish(serverId, new Map(current).set(key, value));
    return true;
  });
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
