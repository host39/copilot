import {
  COLLAPSED_KEY,
  focusToggle,
  type Shell,
  ShellContext,
  SidebarButton,
} from "@web/components/Layout/Shell";
import { ShortcutsDialog } from "@web/components/Layout/ShortcutsDialog";
import { Sidebar } from "@web/components/Sidebar/Sidebar";
import { PageLoading } from "@web/components/Suspense/PageLoading";
import { useAppLinks } from "@web/hooks/useAppLinks";
import { useEventStream } from "@web/hooks/useEvents";
import { useBackButton, useHomeBeneath, useShortcuts } from "@web/hooks/usePlatform";
import { readItem, writeItem } from "@web/storage";
import { Suspense, useEffect, useMemo, useRef, useState } from "react";
import { LuMenu, LuX } from "react-icons/lu";
import { Outlet, useLocation } from "react-router-dom";

/**
 * The signed-in layout: a sidebar beside the screen on wide windows, and a drawer behind a menu
 * button on phones (a modal `<dialog>`, so Escape, focus, and the inert page come from the
 * browser). A page with its own top bar (`useOwnHeader`) replaces the phone header's row. The
 * shell reads the user's live events (`useEventStream`), so lists and dots stay current, takes the
 * native apps' sign-in links (`useAppLinks`), and owns the platform behavior: desktop shortcuts
 * (Ctrl+/ lists them), the Android back button, and the chat list beneath a deep link on phones.
 */
export function AppShell() {
  useEventStream();
  useAppLinks();
  const [shortcuts, setShortcuts] = useState(false);
  useShortcuts(() => setShortcuts(true));
  useBackButton();
  useHomeBeneath();
  const drawer = useRef<HTMLDialogElement>(null);
  const [open, setOpen] = useState(false);
  const [ownHeader, setOwnHeader] = useState(false);
  const [collapsed, setCollapsed] = useState(() => readItem(COLLAPSED_KEY) === "1");
  const location = useLocation();
  const shell = useMemo<Shell>(
    () => ({
      openMenu: () => {
        setOpen(true);
        drawer.current?.showModal();
      },
      setOwnHeader,
      collapsed,
      toggleSidebar: () => {
        const next = !collapsed;
        writeItem(COLLAPSED_KEY, next ? "1" : "0");
        setCollapsed(next);
        // The pressed button goes with the change: focus lands on the one that undoes it.
        requestAnimationFrame(() => focusToggle(next ? "Open sidebar" : "Close sidebar"));
      },
    }),
    [collapsed]
  );

  // Following a link closes the drawer.
  // biome-ignore lint/correctness/useExhaustiveDependencies: runs on every navigation
  useEffect(() => {
    drawer.current?.close();
  }, [location.key]);

  return (
    <ShellContext value={shell}>
      <div className="flex h-dvh bg-canvas text-fg">
        <aside
          id="sidebar"
          className={`hidden w-72 shrink-0 border-r border-line xl:w-80 ${collapsed ? "" : "lg:block"}`}
        >
          <Sidebar />
        </aside>

        {/* biome-ignore lint/a11y/useKeyWithClickEvents: a backdrop tap is the pointer shortcut; keyboards close with Escape (native) or the Close button */}
        <dialog
          ref={drawer}
          id="drawer"
          aria-label="Menu"
          onClose={() => setOpen(false)}
          onClick={(event) => {
            if (event.target === event.currentTarget) drawer.current?.close();
          }}
          className="m-0 h-dvh max-h-none w-[min(20rem,85vw)] max-w-none border-r border-line bg-surface p-0 text-fg backdrop:bg-black/50 lg:hidden"
        >
          <div className="relative h-full">
            <button
              type="button"
              onClick={() => drawer.current?.close()}
              aria-label="Close menu"
              className="absolute top-1.5 right-2 z-10 flex size-10 items-center justify-center rounded-md text-muted hover:bg-raised hover:text-fg"
            >
              <LuX aria-hidden />
            </button>
            {open ? <Sidebar /> : null}
          </div>
        </dialog>

        <div className="flex min-w-0 flex-1 flex-col">
          <header
            className={`h-14 shrink-0 items-center gap-2 border-b border-line px-2 lg:h-11 ${ownHeader ? "hidden" : collapsed ? "flex" : "flex lg:hidden"}`}
          >
            <SidebarButton />
            <button
              type="button"
              onClick={shell.openMenu}
              aria-label="Open menu"
              aria-controls="drawer"
              aria-expanded={open}
              className="flex size-10 items-center justify-center rounded-md hover:bg-raised lg:hidden"
            >
              <LuMenu aria-hidden className="size-5" />
            </button>
            <img src="/icons/icon.svg" alt="" className="size-6" />
            <span className="font-semibold tracking-tight">Copilot</span>
          </header>
          <main className="min-h-0 flex-1 overflow-y-auto">
            <Suspense fallback={<PageLoading />}>
              <Outlet />
            </Suspense>
          </main>
          <ShortcutsDialog open={shortcuts} onClose={() => setShortcuts(false)} />
        </div>
      </div>
    </ShellContext>
  );
}
