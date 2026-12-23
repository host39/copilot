// Tool servers on this computer. The Linux app keeps their programs in a file of its own and
// starts them (`apps/dap/src/programs`); the Copilot server only knows that they exist. Saving one
// opens the app's own dialog with the whole command, which the user must allow. Each program
// belongs to the Copilot server it was added on.

import { isAndroid, isNative, serverUrl } from "@web/config";

/** Whether this app can run programs: the Linux app. Android has no way to start them. */
export function canRunPrograms(): boolean {
  return isNative() && !isAndroid();
}

/** A program as the app shows it: the names of its variables, never their values. */
export type LocalProgram = {
  serverId: string;
  command: string;
  args: string[];
  envNames: string[];
};

export type ProgramToSave = {
  serverId: string;
  /** The tool server's name, for the app's dialog. */
  name: string;
  command: string;
  args: string[];
  /** Left out: the stored variables stay. */
  env?: Record<string, string>;
};

/** The query key of this computer's programs. */
export const PROGRAMS_KEY = ["programs"] as const;

/** Calls the app's `programs` plugin. */
export async function call<T>(command: string, args: Record<string, unknown> = {}): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(`plugin:programs|${command}`, args);
}

/** This computer's name. */
export function computerName(): Promise<string> {
  return call("computer");
}

/** The programs saved here for the connected Copilot server. */
export function listPrograms(): Promise<LocalProgram[]> {
  return call("list", { origin: serverUrl() });
}

/** Saves a program; `false` when the user did not allow it. */
export async function saveProgram(program: ProgramToSave): Promise<boolean> {
  const saved = await call<boolean>("save", { origin: serverUrl(), program });
  if (saved) serversChanged();
  return saved;
}

export async function removeProgram(serverId: string): Promise<void> {
  await call("remove", { origin: serverUrl(), serverId });
  serversChanged();
}

const listeners = new Set<() => void>();

/** Says that the tool servers of this device changed: its programs or its plugins. */
export function serversChanged(): void {
  for (const listener of [...listeners]) listener();
}

/** Hears when the tool servers of this device changed; returns the unsubscribe. */
export function onServersChanged(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

let linked: ReadonlySet<string> = new Set();
const waiting = new Set<() => void>();

/** Records which tool servers the open link answers for (none while it is closed). */
export function setLinked(serverIds: readonly string[]): void {
  linked = new Set(serverIds);
  for (const wake of [...waiting]) wake();
}

/** Resolves once the link answers for the tool server, or after `ms`. */
export function whenLinked(serverId: string, ms = 10_000): Promise<void> {
  if (linked.has(serverId)) return Promise.resolve();
  return new Promise((resolve) => {
    const finish = () => {
      clearTimeout(timer);
      waiting.delete(check);
      resolve();
    };
    const check = () => {
      if (linked.has(serverId)) finish();
    };
    const timer = setTimeout(finish, ms);
    waiting.add(check);
  });
}
