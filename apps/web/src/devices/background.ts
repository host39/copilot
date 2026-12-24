// Whether the Linux app stays when its window is closed (`apps/dca/src/background.rs`).

import { isAndroid, isNative } from "@web/config";

/** The query key of this computer's choice. */
export const BACKGROUND_KEY = ["background"] as const;

/** Only the Linux app: Android decides itself how long an app in the background runs. */
export function canStay(): boolean {
  return isNative() && !isAndroid();
}

async function call<T>(command: string, args: Record<string, unknown> = {}): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(`plugin:background|${command}`, args);
}

export function staysOpen(): Promise<boolean> {
  return call("is_on");
}

export function stayOpen(on: boolean): Promise<void> {
  return call("set", { on });
}

export function quit(): Promise<void> {
  return call("quit");
}
