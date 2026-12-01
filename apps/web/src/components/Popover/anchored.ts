// A panel that opens beside its button: in the top layer (`popover="auto"`, so Escape and a tap
// outside close it, and it shows above dialogs), placed by script on wider screens and a sheet
// along the bottom on phones (the `pop-panel` class). Browsers without popovers get a fixed panel
// that the same events close. CSS anchor positioning is not in every engine the apps run on
// (WebKitGTK, Firefox), so the place is computed here, preferring the room above the button: an
// answer's details then never cover the composer below it, and the composer's panels open upward.

import { useCallback, useEffect, useRef, useState } from "react";

/** Whether this browser shows popovers in the top layer. */
export function hasPopover(): boolean {
  return typeof HTMLElement !== "undefined" && Object.hasOwn(HTMLElement.prototype, "popover");
}

/** Wider screens place a panel beside its button; phones get a sheet at the bottom. */
export const WIDE_QUERY = "(min-width: 40rem)";

/** The space kept between a panel and the window's edges, in pixels. */
const MARGIN = 8;
/** The space between a panel and its button, in pixels. */
const GAP = 4;

type Box = { top: number; bottom: number; left: number; right: number };
type Size = { width: number; height: number };
/** The band of the window a panel may cover, top to bottom (the window's by default). */
type Band = { top: number; bottom: number };

/** Where a panel goes: its top and left, and a height cap when it fits neither above nor below. */
export type Placement = { top: number; left: number; maxHeight: number | null };

/**
 * Where a panel of `size` goes beside `anchor` in `viewport`: above it when it fits there, else
 * below, else on the roomier side with its height capped (it scrolls). It lines up with the
 * button's start or end edge, stays inside the window, and covers only `band` (an answer's
 * details stay over the conversation, never over the composer under it).
 */
export function position(
  anchor: Box,
  size: Size,
  viewport: Size,
  align: "start" | "end" = "start",
  band: Band = { top: 0, bottom: viewport.height }
): Placement {
  const upper = Math.max(0, band.top) + MARGIN;
  const lower = Math.min(viewport.height, band.bottom) - MARGIN;
  const above = anchor.top - GAP - upper;
  const below = lower - anchor.bottom - GAP;
  let top: number;
  let maxHeight: number | null = null;
  if (size.height <= above) top = anchor.top - GAP - size.height;
  else if (size.height <= below) top = anchor.bottom + GAP;
  else if (above >= below) {
    maxHeight = Math.max(0, above);
    top = upper;
  } else {
    maxHeight = Math.max(0, below);
    top = anchor.bottom + GAP;
  }
  const start = align === "start" ? anchor.left : anchor.right - size.width;
  const left = Math.max(MARGIN, Math.min(start, viewport.width - size.width - MARGIN));
  return { top: Math.round(top), left: Math.round(left), maxHeight };
}

/** The box of the nearest ancestor of `element` that scrolls vertically, if any. */
function scroller(element: HTMLElement): Band | undefined {
  for (let node = element.parentElement; node; node = node.parentElement) {
    const overflow = getComputedStyle(node).overflowY;
    if (overflow === "auto" || overflow === "scroll") return node.getBoundingClientRect();
  }
  return undefined;
}

/**
 * Places the open `panel` beside `anchor` ([`position`]), within the area the button scrolls in
 * when `contain`; on phones the sheet's CSS places it.
 */
function place(panel: HTMLElement, anchor: HTMLElement, align: "start" | "end", contain: boolean) {
  panel.style.removeProperty("max-height");
  if (!window.matchMedia?.(WIDE_QUERY).matches) {
    panel.style.removeProperty("top");
    panel.style.removeProperty("left");
    return;
  }
  const at = position(
    anchor.getBoundingClientRect(),
    panel.getBoundingClientRect(),
    { width: window.innerWidth, height: window.innerHeight },
    align,
    (contain ? scroller(anchor) : undefined) ?? { top: 0, bottom: window.innerHeight }
  );
  panel.style.top = `${at.top}px`;
  panel.style.left = `${at.left}px`;
  if (at.maxHeight !== null) panel.style.maxHeight = `${at.maxHeight}px`;
}

/**
 * The state of a panel opened by a button: refs for both, whether it is open, and `show` and
 * `hide`. While open it stays beside the button as the page scrolls, the window resizes, or its
 * content changes size (content that loads after it opened); with `contain` it covers only the
 * area the button scrolls in. Spread `attributes` on the panel.
 */
export function useAnchored(align: "start" | "end" = "start", contain = false) {
  const button = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const [popover] = useState(hasPopover);
  const [open, setOpen] = useState(false);

  const show = useCallback(() => {
    const element = panel.current;
    if (!popover) setOpen(true);
    else if (element && !element.matches(":popover-open")) element.showPopover();
  }, [popover]);

  const hide = useCallback(() => {
    const element = panel.current;
    if (!popover) setOpen(false);
    else if (element?.matches(":popover-open")) element.hidePopover();
  }, [popover]);

  // A popover reports every change (its button, Escape, a tap outside) with `toggle`.
  useEffect(() => {
    const element = panel.current;
    if (!element || !popover) return;
    const toggle = (event: Event) => setOpen((event as ToggleEvent).newState === "open");
    element.addEventListener("toggle", toggle);
    return () => element.removeEventListener("toggle", toggle);
  }, [popover]);

  useEffect(() => {
    const element = panel.current;
    const anchor = button.current;
    if (!open || !element || !anchor) return;
    const update = () => place(element, anchor, align, contain);
    update();
    const observer = typeof ResizeObserver === "function" ? new ResizeObserver(update) : null;
    observer?.observe(element);
    window.addEventListener("resize", update);
    window.addEventListener("scroll", update, { capture: true, passive: true });
    // Without popovers, a tap outside or Escape closes the panel as a popover's would.
    const outside = (event: PointerEvent) => {
      const target = event.target as Node;
      if (!element.contains(target) && !anchor.contains(target)) setOpen(false);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      setOpen(false);
    };
    if (!popover) {
      document.addEventListener("pointerdown", outside);
      document.addEventListener("keydown", onKey);
    }
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", update);
      window.removeEventListener("scroll", update, { capture: true });
      document.removeEventListener("pointerdown", outside);
      document.removeEventListener("keydown", onKey);
    };
  }, [open, popover, align, contain]);

  /** The panel's own attributes: a popover, or a fixed panel hidden while closed. */
  const attributes = popover ? ({ popover: "auto" } as const) : { hidden: !open };
  /** The classes a panel without popovers needs to float above the page. */
  const frame = popover ? "" : "fixed z-40";

  return { button, panel, open, show, hide, popover, attributes, frame };
}

/** Whether a popover is open on the page (Escape belongs to it, not to the page's shortcuts). */
export function popoverOpen(): boolean {
  try {
    return document.querySelector(":popover-open") !== null;
  } catch {
    // A browser without popovers knows no `:popover-open`.
    return false;
  }
}
