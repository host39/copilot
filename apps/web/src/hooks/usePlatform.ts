import { backAction, closeTop, NARROW_QUERY, needsHome } from "@web/components/Layout/platform";
import { isAndroid } from "@web/config";
import { log } from "@web/logging";
import path from "@web/routes/path";
import { useEffect, useRef } from "react";
import { type NavigateFunction, useLocation, useNavigate } from "react-router-dom";

/** Where the router stands in this tab's history of the app (0 on the page it opened on). */
export function historyIndex(): number {
  const state = globalThis.history?.state as { idx?: unknown } | null | undefined;
  return typeof state?.idx === "number" ? state.idx : 0;
}

/** The open dialogs, the topmost last (the drawer, sheets, and confirmations are all `<dialog>`s). */
function openDialogs(): NodeListOf<HTMLDialogElement> {
  return document.querySelectorAll<HTMLDialogElement>("dialog[open]");
}

/** The open popovers (the emoji picker), which sit above every dialog. */
function openPopovers(): HTMLElement[] {
  try {
    return Array.from(document.querySelectorAll<HTMLElement>(":popover-open"));
  } catch {
    // A browser without popovers knows no `:popover-open`.
    return [];
  }
}

/** What one press of Android back does: `exit` leaves the app, the rest stay in it. */
function goBack(navigate: NavigateFunction, atHome: boolean, exit: () => void): void {
  const popover = openPopovers().at(-1);
  const action = backAction({
    overlay: popover !== undefined || openDialogs().length > 0,
    canGoBack: historyIndex() > 0,
    atHome,
  });
  if (action === "close" && popover) popover.hidePopover();
  else if (action === "close") closeTop(openDialogs());
  else if (action === "back") navigate(-1);
  else if (action === "home") navigate(path.home, { replace: true });
  else exit();
}

/**
 * Android back in the native app: closes an open popover or the topmost dialog, then goes back
 * in the app's history, then to the first assistant, and leaves the app only from there. Browsers
 * already close popovers and modal dialogs on back (close requests) and go back in history
 * themselves; the desktop app has no back button (Tauri's listener exists only on Android).
 */
export function useBackButton(): void {
  const navigate = useNavigate();
  const location = useLocation();
  const at = useRef(location.pathname);
  at.current = location.pathname;

  useEffect(() => {
    if (!isAndroid()) return;
    let stopped = false;
    let unregister: (() => Promise<void>) | undefined;
    import("@tauri-apps/api/app")
      .then(async (app) => {
        const listener = await app.onBackButtonPress(() =>
          goBack(navigate, at.current === path.home, () => void app.exit(0))
        );
        if (stopped) void listener.unregister();
        else unregister = () => listener.unregister();
      })
      .catch((error: unknown) => log("warn", "web.back.listen.failed", { error: String(error) }));
    return () => {
      stopped = true;
      void unregister?.();
    };
  }, [navigate]);
}

/**
 * On a narrow screen, an app opened on another page than the first assistant (a link to a thread)
 * gets the assistant beneath it, so back reaches it before it leaves the app.
 */
export function useHomeBeneath(): void {
  const navigate = useNavigate();
  const location = useLocation();
  const done = useRef(false);

  useEffect(() => {
    if (done.current) return;
    done.current = true;
    const narrow = window.matchMedia?.(NARROW_QUERY).matches ?? false;
    const atHome = location.pathname === path.home;
    if (!needsHome({ index: historyIndex(), atHome, narrow })) return;
    const target = `${location.pathname}${location.search}${location.hash}`;
    navigate(path.home, { replace: true });
    navigate(target, { state: location.state });
  }, [location, navigate]);
}
