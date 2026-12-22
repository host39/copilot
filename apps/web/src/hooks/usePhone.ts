import { useSyncExternalStore } from "react";

/** Below Tailwind's `sm`. */
const PHONE_QUERY = "(max-width: 39.99rem)";

const query = () => globalThis.window?.matchMedia?.(PHONE_QUERY);

function subscribe(changed: () => void) {
  const list = query();
  list?.addEventListener("change", changed);
  return () => list?.removeEventListener("change", changed);
}

/** Whether the window is phone-sized, for the few screens whose parts change places. */
export function usePhone(): boolean {
  return useSyncExternalStore(
    subscribe,
    () => query()?.matches ?? false,
    () => false
  );
}
