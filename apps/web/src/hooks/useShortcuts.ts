import { findShortcut, focusState, isMac, type ShortcutId, scopeOpen } from "@web/shortcuts";
import { useEffect, useRef } from "react";

/** What each shortcut a component binds does; returning `false` leaves the key to the browser. */
export type ShortcutHandlers = Partial<Record<ShortcutId, () => unknown>>;

/** The open dialogs by kind: the ones the address opened, the drawer, and every other one. */
function openDialogs(): ("route" | "drawer" | "other")[] {
  return Array.from(document.querySelectorAll<HTMLDialogElement>("dialog[open]")).map((dialog) => {
    if (dialog.dataset.route !== undefined) return "route";
    return dialog.id === "drawer" ? "drawer" : "other";
  });
}

/**
 * Binds the registry's shortcuts (`@web/shortcuts`) that `handlers` names, while `enabled`. One
 * key press runs at most the handlers bound to its shortcut, takes the key from the browser
 * (`preventDefault`) once one handled it, and waits while a dialog that is not its scope's is
 * open ([`scopeOpen`]). Text input and input methods keep their keys ([`findShortcut`]).
 */
export function useShortcuts(handlers: ShortcutHandlers, enabled = true): void {
  const latest = useRef(handlers);
  useEffect(() => {
    latest.current = handlers;
  });

  useEffect(() => {
    if (!enabled) return;
    const mac = isMac();
    const listener = (event: KeyboardEvent) => {
      const found = findShortcut(event, mac, focusState(event.target));
      if (!found) return;
      const handler = latest.current[found.id];
      if (!handler || !scopeOpen(found.scope, openDialogs())) return;
      if (handler() === false) return;
      event.preventDefault();
    };
    document.addEventListener("keydown", listener);
    return () => document.removeEventListener("keydown", listener);
  }, [enabled]);
}
