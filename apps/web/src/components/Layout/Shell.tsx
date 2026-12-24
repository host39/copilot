import { withHint } from "@web/shortcuts";
import { createContext, useContext, useLayoutEffect } from "react";
import { LuMenu, LuPanelLeftOpen } from "react-icons/lu";

export type Shell = {
  /** Opens the drawer (the sidebar on phones). */
  openMenu: () => void;
  /** A page with its own top bar on phones hides the shell's (the chat screen). */
  setOwnHeader: (own: boolean) => void;
  /** The sidebar is folded away on wide windows (remembered on this device). */
  collapsed: boolean;
  /** Folds the wide windows' sidebar away, or brings it back. */
  toggleSidebar: () => void;
  /** Opens the keyboard shortcuts' cheat sheet. */
  openShortcuts: () => void;
  /** Who a new thread is with: who the page is about, else the first assistant. */
  personaId: string | null;
};

/** Where this device remembers that the sidebar is folded away. */
export const COLLAPSED_KEY = "copilot.sidebar.collapsed";

/** The toggle the user should land on after a fold: the visible one of `label`. */
export function focusToggle(label: string): void {
  const buttons = document.querySelectorAll<HTMLButtonElement>(`button[aria-label="${label}"]`);
  Array.from(buttons)
    .find((button) => button.offsetParent !== null)
    ?.focus();
}

export const ShellContext = createContext<Shell | null>(null);

/**
 * Called by a page that draws its own top bar with a `MenuButton`: the shell leaves out its bar
 * while the page is shown, so phones keep one row.
 */
export function useOwnHeader(): void {
  const shell = useContext(ShellContext);
  useLayoutEffect(() => {
    if (!shell) return;
    shell.setOwnHeader(true);
    return () => shell.setOwnHeader(false);
  }, [shell]);
}

/** Brings the folded sidebar back; shown on wide windows only while it is folded away. */
export function SidebarButton() {
  const shell = useContext(ShellContext);
  if (!shell?.collapsed) return null;
  return (
    <button
      type="button"
      onClick={shell.toggleSidebar}
      aria-label="Open Sidebar"
      title={withHint("Open Sidebar", "sidebar")}
      aria-controls="sidebar"
      aria-expanded={false}
      className="icon-button hidden lg:flex"
    >
      <LuPanelLeftOpen aria-hidden className="size-[1.125rem]" />
    </button>
  );
}

/**
 * The start of a page's own top bar: the drawer button on phones, and on wide windows the button
 * that brings a folded sidebar back. Nothing outside the shell.
 */
export function MenuButton() {
  const shell = useContext(ShellContext);
  if (!shell) return null;
  return (
    <>
      <button
        type="button"
        onClick={shell.openMenu}
        aria-label="Open Menu"
        aria-controls="drawer"
        className="icon-button text-fg lg:hidden"
      >
        <LuMenu aria-hidden className="size-5" />
      </button>
      <SidebarButton />
    </>
  );
}
