// The screens that open as dialogs over a page (Settings, Search, Scheduled, New Project, New Assistant,
// New Agent)
// while keeping their own addresses: a link, a reload, or back and forward open them as before. The
// shell remembers the page they opened over and shows it behind them; opened by their address alone,
// they show over the new chat screen. Pure functions, so tests check every rule without a browser.

import path from "@web/routes/path";

export type DialogName = "settings" | "search" | "scheduled" | "project" | "assistant" | "agent";

/** Whether `pathname` is `base` or below it. */
function within(pathname: string, base: string): boolean {
  return pathname === base || pathname.startsWith(`${base}/`);
}

/** The dialog an address opens, or `null` for a page. A trailing slash counts as none. */
export function dialogAt(pathname: string): DialogName | null {
  const at = pathname.length > 1 ? pathname.replace(/\/+$/, "") : pathname;
  if (at === path.search) return "search";
  if (at === path.projectNew) return "project";
  if (at === path.assistantNew) return "assistant";
  if (at === path.agentNew) return "agent";
  if (within(at, path.settings)) return "settings";
  if (within(at, path.scheduled)) return "scheduled";
  return null;
}

/** A place in the app's history, as the shell sees each move. */
export type Stop<Place> = {
  /** The router's location (its `key` tells moves apart). */
  place: Place;
  /** Where it is in this tab's history of the app (`history.state.idx`). */
  index: number;
  dialog: boolean;
};

/** What the shell remembers about the dialogs over the page. */
export type Trail<Place> = {
  /** The last page shown: the one behind a dialog. `null` when the app opened on a dialog. */
  page: Place | null;
  /** The history index of the dialog's first entry, while one is open. */
  start: number | null;
  /** The entry just before `start` is `page`, so closing can go back to it. */
  backable: boolean;
  /** The last stop, to tell how the next one was reached. */
  last: Stop<Place> | null;
};

export function emptyTrail<Place>(): Trail<Place> {
  return { page: null, start: null, backable: false, last: null };
}

/**
 * The trail after a move to `next`. A page becomes the page behind; a dialog reached from a page
 * one entry earlier (a link, or forward) can go back to it; moves between dialogs keep where the
 * first one started.
 */
export function follow<Place>(trail: Trail<Place>, next: Stop<Place>): Trail<Place> {
  if (!next.dialog) return { page: next.place, start: null, backable: false, last: next };
  const last = trail.last;
  if (last?.dialog && trail.start !== null && next.index >= trail.start) {
    return { ...trail, last: next };
  }
  const fromPage = last !== null && !last.dialog;
  return {
    page: trail.page,
    start: next.index,
    backable: fromPage && last.index === next.index - 1,
    last: next,
  };
}

/**
 * How a dialog closes from history index `index`: back past its entries to the page it opened
 * over (so forward opens it again), or, when no such entry is known (it was opened by its
 * address), in place of its entry with the page behind it.
 */
export function closeStep<Place>(
  trail: Trail<Place>,
  index: number
): { go: number } | { replace: true } {
  if (trail.backable && trail.start !== null && index >= trail.start) {
    return { go: -(index - trail.start + 1) };
  }
  return { replace: true };
}

/** What a reload keeps of the trail (in this tab's `sessionStorage`). */
type Kept = {
  page: { pathname: string; search: string; hash: string } | null;
  start: number | null;
  backable: boolean;
  index: number;
};

type Place = { pathname: string; search: string; hash: string };

/** The trail as text, to keep across a reload while a dialog is open. */
export function keepTrail(trail: Trail<Place>): string | null {
  const last = trail.last;
  if (!last?.dialog) return null;
  const page = trail.page
    ? { pathname: trail.page.pathname, search: trail.page.search, hash: trail.page.hash }
    : null;
  const kept: Kept = { page, start: trail.start, backable: trail.backable, index: last.index };
  return JSON.stringify(kept);
}

/**
 * The trail a reload kept, when it belongs to `index` (the entry the reload opened on), as the
 * trail just before that entry: following the entry again restores the page behind and how to
 * go back to it. `make` turns the kept page into a router location.
 */
export function restoreTrail<P>(
  text: string | null,
  index: number,
  make: (page: Place) => P
): Trail<P> | null {
  if (!text) return null;
  try {
    const kept = JSON.parse(text) as Partial<Kept>;
    if (kept.index !== index || typeof kept.start !== "number" || kept.start > index) return null;
    const page = kept.page ? make(kept.page) : null;
    return {
      page,
      start: kept.start,
      backable: kept.backable === true,
      last: { place: page as P, index: kept.start, dialog: true },
    };
  } catch {
    return null;
  }
}
