import { RouteCloseContext } from "@web/components/Dialog/RouteDialog";
import { TitleContext } from "@web/components/Layout/PageTitle";
import { NARROW_QUERY } from "@web/components/Layout/platform";
import {
  COLLAPSED_KEY,
  focusToggle,
  type Shell,
  ShellContext,
  SidebarButton,
} from "@web/components/Layout/Shell";
import { assistantsOf, firstAssistant, sharedAgents } from "@web/components/Persona/roles";
import { ShortcutsDialog } from "@web/components/Shortcuts/ShortcutsDialog";
import { Sidebar } from "@web/components/Sidebar/Sidebar";
import { PageLoading } from "@web/components/Suspense/PageLoading";
import { useAppLinks } from "@web/hooks/useAppLinks";
import { useCurrentPersona } from "@web/hooks/useCurrentPersona";
import { useDeviceLink } from "@web/hooks/useDeviceLink";
import { useEventStream } from "@web/hooks/useEvents";
import { useFeatures } from "@web/hooks/useFeatures";
import { usePersonas } from "@web/hooks/usePersonas";
import { historyIndex, useBackButton, useHomeBeneath } from "@web/hooks/usePlatform";
import { useShortcuts } from "@web/hooks/useShortcuts";
import {
  closeStep,
  dialogAt,
  emptyTrail,
  follow,
  keepTrail,
  restoreTrail,
  type Trail,
} from "@web/routes/dialogs";
import path, { link } from "@web/routes/path";
import { stepIn } from "@web/shortcuts";
import { readItem, removeItem, writeItem } from "@web/storage";
import { type ReactNode, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { LuMenu, LuX } from "react-icons/lu";
import { type Location, Routes, useLocation, useNavigate } from "react-router-dom";

/** Where this tab keeps the page behind an open dialog across a reload. */
const TRAIL_KEY = "copilot.dialog.trail";

/** The page behind a dialog opened by its address alone: the first assistant. */
const HOME: Location = { pathname: path.home, search: "", hash: "", state: null, key: "home" };

/**
 * The page and the dialog the address shows. A dialog's address (`dialogAt`) shows the page it
 * opened over, or the first assistant, with the dialog on top; closing it goes back to that page
 * ([`closeStep`]).
 */
function useLayers() {
  const location = useLocation();
  const navigate = useNavigate();
  const dialog = dialogAt(location.pathname) !== null;
  // A reload over a dialog finds the page behind it again (this tab's session storage).
  const [trail, setTrail] = useState<Trail<Location>>(
    () =>
      restoreTrail(readItem(TRAIL_KEY, "session"), historyIndex(), (page) => ({
        ...page,
        state: null,
        key: "restored",
      })) ?? emptyTrail()
  );
  // Each move updates the trail while rendering, so the page behind never flashes the dialog's
  // address (React's pattern for state that follows a prop).
  let current = trail;
  if (trail.last?.place !== location) {
    current = follow(trail, { place: location, index: historyIndex(), dialog });
    setTrail(current);
  }
  const page = dialog ? (current.page ?? HOME) : location;
  const latest = useRef(current);
  latest.current = current;

  useEffect(() => {
    const kept = keepTrail(trail);
    if (kept) writeItem(TRAIL_KEY, kept, "session");
    else removeItem(TRAIL_KEY, "session");
  }, [trail]);

  const close = useCallback(() => {
    const step = closeStep(latest.current, historyIndex());
    if ("go" in step) navigate(step.go);
    else navigate(latest.current.page ?? HOME, { replace: true });
  }, [navigate]);

  return { page, dialog, close };
}

/** Everyone in the sidebar's order, for Alt+Up and Alt+Down. */
function useOrder(): string[] {
  const { specialists } = useFeatures();
  const personas = usePersonas().data;
  return useMemo(() => {
    const all = personas ?? [];
    return [...assistantsOf(all), ...(specialists ? sharedAgents(all) : [])].map(({ id }) => id);
  }, [personas, specialists]);
}

type AppShellProps = {
  /** The page routes, shown beside the sidebar (or behind a dialog). */
  pages: ReactNode;
  /** The dialog routes (`RouteDialog`s), shown over the page while the address names one. */
  dialogs: ReactNode;
};

/**
 * The signed-in layout: a sidebar beside the screen on wide windows, and a drawer behind a menu
 * button on phones (a modal `<dialog>`, so Escape, focus, and the inert page come from the
 * browser). A page with its own top bar (`useOwnHeader`) replaces the phone header's row.
 * Settings, Search, Scheduled, New Assistant, and New Agent open as dialogs over the page ([`useLayers`]).
 * The shell reads the user's live events (`useEventStream`), so lists and dots stay current,
 * takes the native apps' sign-in links (`useAppLinks`), runs the tool servers of this computer
 * (`useDeviceLink`), and owns the platform behavior: the
 * app-wide keyboard shortcuts (`?` lists them all), the Android back button, and the first
 * assistant beneath a deep link on phones.
 */
export function AppShell({ pages, dialogs }: AppShellProps) {
  useEventStream();
  useAppLinks();
  useDeviceLink();
  useBackButton();
  useHomeBeneath();
  const navigate = useNavigate();
  const location = useLocation();
  const layers = useLayers();
  const drawer = useRef<HTMLDialogElement>(null);
  const [open, setOpen] = useState(false);
  const [ownHeader, setOwnHeader] = useState(false);
  const [shortcuts, setShortcuts] = useState(false);
  const [collapsed, setCollapsed] = useState(() => readItem(COLLAPSED_KEY) === "1");
  const order = useOrder();
  const current = useCurrentPersona(layers.page.pathname);
  const first = firstAssistant(usePersonas().data ?? [])?.id ?? null;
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
        requestAnimationFrame(() => focusToggle(next ? "Open Sidebar" : "Close Sidebar"));
      },
      openShortcuts: () => setShortcuts(true),
      personaId: current ?? first,
    }),
    [collapsed, current, first]
  );

  useShortcuts({
    help: () => setShortcuts(true),
    search: () => {
      const field = document.getElementById("search");
      if (dialogAt(location.pathname) === "search" && field instanceof HTMLInputElement) {
        field.focus();
        field.select();
      } else navigate(path.search);
    },
    settings: () => {
      if (dialogAt(location.pathname) !== "settings") navigate(path.settings);
    },
    newThread: () => {
      if (!shell.personaId) return false;
      navigate(link.newThread(shell.personaId));
    },
    sidebar: () => {
      if (!window.matchMedia?.(NARROW_QUERY).matches) shell.toggleSidebar();
      else if (drawer.current?.open) drawer.current.close();
      else shell.openMenu();
    },
    previous: () => go(stepIn(order, current, -1)),
    next: () => go(stepIn(order, current, 1)),
  });

  /** Opens an assistant or agent of the sidebar and shows its row. */
  function go(target: string | null): boolean {
    if (!target || target === current) return target !== null;
    navigate(link.persona(target));
    requestAnimationFrame(() =>
      document.querySelector("#sidebar [aria-current='page']")?.scrollIntoView({ block: "nearest" })
    );
    return true;
  }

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
          className={`hidden w-66 shrink-0 border-r border-line ${collapsed ? "" : "lg:block"}`}
        >
          <Sidebar pathname={layers.page.pathname} />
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
          className="m-0 h-dvh max-h-none w-[min(20rem,85vw)] max-w-none border-r border-line bg-surface p-0 text-fg backdrop:bg-scrim lg:hidden"
        >
          <div className="relative h-full">
            <button
              type="button"
              onClick={() => drawer.current?.close()}
              aria-label="Close Menu"
              className="absolute top-3 right-2 z-10 icon-button"
            >
              <LuX aria-hidden />
            </button>
            {open ? <Sidebar pathname={layers.page.pathname} /> : null}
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
              aria-label="Open Menu"
              aria-controls="drawer"
              aria-expanded={open}
              className="icon-button text-fg lg:hidden"
            >
              <LuMenu aria-hidden className="size-5" />
            </button>
            <img src="/icons/icon.svg" alt="" className="size-6 rounded-md" />
            <span className="font-display text-lg font-semibold">Copilot</span>
          </header>
          <main className="min-h-0 flex-1 overflow-y-auto">
            <TitleContext value={!layers.dialog}>
              <Suspense fallback={<PageLoading />}>
                <Routes location={layers.page}>{pages}</Routes>
              </Suspense>
            </TitleContext>
          </main>
          <RouteCloseContext value={layers.close}>
            <Routes>{dialogs}</Routes>
          </RouteCloseContext>
          <ShortcutsDialog open={shortcuts} onClose={() => setShortcuts(false)} />
        </div>
      </div>
    </ShellContext>
  );
}
