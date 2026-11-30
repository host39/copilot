import { finePointer } from "@web/components/Chat/composer";
import { EMOJI_GROUPS, type EmojiGroup, findEmojis } from "@web/components/EmojiPicker/emojis";
import { isIcon } from "@web/routes/project/forms";
import {
  type KeyboardEvent,
  type RefObject,
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import { LuSearch } from "react-icons/lu";

/** What a typed or pasted icon is missing, or `null` when it can be used. */
export function pasteProblem(text: string): string | null {
  const icon = text.trim();
  if (icon === "") return "Paste or type an emoji first.";
  return isIcon(icon) ? null : "Choose one emoji as the icon.";
}

/** Which arrow key moves where in the grid. */
const DIRECTIONS: Record<string, "up" | "down" | "left" | "right"> = {
  ArrowUp: "up",
  ArrowDown: "down",
  ArrowLeft: "left",
  ArrowRight: "right",
};

/**
 * The emoji the arrow `direction` reaches from `from` among `items`, by where they are on the
 * screen: the nearest one past the current one's edge, preferring one in the same row or column
 * (so Down from the last row of a group lands in the next group's first row). `null` at an edge.
 */
export function nearest<T>(
  from: DOMRect,
  items: readonly { item: T; rect: DOMRect }[],
  direction: "up" | "down" | "left" | "right"
): T | null {
  const slack = 1;
  const vertical = direction === "up" || direction === "down";
  const ahead = items.filter(({ rect }) => {
    if (direction === "down") return rect.top >= from.bottom - slack;
    if (direction === "up") return rect.bottom <= from.top + slack;
    if (direction === "right") return rect.left >= from.right - slack;
    return rect.right <= from.left + slack;
  });
  const gap = (rect: DOMRect) => {
    if (direction === "down") return rect.top - from.bottom;
    if (direction === "up") return from.top - rect.bottom;
    if (direction === "right") return rect.left - from.right;
    return from.left - rect.right;
  };
  const offset = (rect: DOMRect) =>
    vertical
      ? Math.abs(rect.left + rect.width / 2 - (from.left + from.width / 2))
      : Math.abs(rect.top + rect.height / 2 - (from.top + from.height / 2));
  const overlaps = (rect: DOMRect) =>
    vertical
      ? rect.left < from.right && rect.right > from.left
      : rect.top < from.bottom && rect.bottom > from.top;
  const aligned = ahead.filter(({ rect }) => overlaps(rect));
  const pool = aligned.length > 0 ? aligned : ahead;
  const score = (rect: DOMRect) =>
    aligned.length > 0 ? gap(rect) * 1_000 + offset(rect) : gap(rect) + 2 * offset(rect);
  let best: { item: T; score: number } | null = null;
  for (const { item, rect } of pool) {
    const value = score(rect);
    if (!best || value < best.score) best = { item, score: value };
  }
  return best?.item ?? null;
}

/**
 * The option `key` moves to from `at` among `list`: Home and End to the ends, the arrows by place
 * on the screen ([`nearest`]); `null` for other keys and past an edge.
 */
function moveTarget(key: string, at: HTMLElement, list: HTMLElement[]): HTMLElement | null {
  if (key === "Home") return list[0] ?? null;
  if (key === "End") return list.at(-1) ?? null;
  const direction = DIRECTIONS[key];
  if (!direction) return null;
  const others = list.filter((item) => item !== at && item.checkVisibility?.() !== false);
  return nearest(
    at.getBoundingClientRect(),
    others.map((item) => ({ item, rect: item.getBoundingClientRect() })),
    direction
  );
}

type GridProps = {
  /** The search text; empty shows every group. */
  query: string;
  /** The chosen icon, marked in the grid. */
  value: string;
  onPick: (emoji: string) => void;
  groups?: readonly EmojiGroup[];
};

/**
 * The emojis as a listbox of options in eight columns: by group, or the matches of `query` in one
 * list. One option is in the tab order (the chosen one, else the first); the arrows move between
 * them by their place on the screen, Home and End jump to the ends, and Enter or Space picks.
 */
export function EmojiGrid({ query, value, onPick, groups = EMOJI_GROUPS }: GridProps) {
  const id = useId();
  const box = useRef<HTMLDivElement>(null);
  const found = query.trim() ? findEmojis(query, groups) : null;
  const sections = found
    ? [{ name: "Results", emojis: found }]
    : groups.map((group) => ({ name: group.name, emojis: group.emojis.map(([emoji]) => emoji) }));
  const all = sections.flatMap((section) => section.emojis);
  const [focus, setFocus] = useState<string | null>(null);
  const current = focus && all.includes(focus) ? focus : all.includes(value) ? value : all[0];

  function options(): HTMLElement[] {
    return Array.from(box.current?.querySelectorAll<HTMLElement>('[role="option"]') ?? []);
  }

  function go(target: HTMLElement | undefined | null) {
    if (!target) return false;
    setFocus(target.dataset.emoji ?? null);
    target.focus();
    target.scrollIntoView({ block: "nearest" });
    return true;
  }

  function keyDown(event: KeyboardEvent<HTMLDivElement>) {
    if (event.altKey || event.ctrlKey || event.metaKey || event.defaultPrevented) return;
    const at = event.target as HTMLElement;
    if (at.getAttribute("role") !== "option") return;
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      if (at.dataset.emoji) onPick(at.dataset.emoji);
      return;
    }
    // At an edge the key keeps its default (the list scrolls).
    if (go(moveTarget(event.key, at, options()))) event.preventDefault();
  }

  if (all.length === 0) {
    return (
      <p className="px-3 py-6 text-center text-sm text-muted">{`No emoji matches “${query.trim()}”. Paste one below.`}</p>
    );
  }

  return (
    <div
      ref={box}
      role="listbox"
      aria-label="Emojis"
      tabIndex={-1}
      onKeyDown={keyDown}
      className="space-y-2 outline-none"
    >
      {sections.map((section, at) => (
        // biome-ignore lint/a11y/useSemanticElements: a listbox groups its options with the group role; a fieldset groups form controls
        <div key={section.name} role="group" aria-labelledby={`${id}-${at}`}>
          <div
            id={`${id}-${at}`}
            role="presentation"
            className="px-1 pb-1 text-xs font-medium text-muted"
          >
            {section.name}
          </div>
          <div className="grid grid-cols-8 gap-0.5">
            {section.emojis.map((emoji) => (
              // biome-ignore lint/a11y/useKeyWithClickEvents: the listbox handles Enter and Space for its options
              <div
                key={emoji}
                role="option"
                aria-selected={emoji === value}
                aria-label={emoji}
                data-emoji={emoji}
                tabIndex={emoji === current ? 0 : -1}
                onClick={() => onPick(emoji)}
                onFocus={() => setFocus(emoji)}
                className="emoji-option"
              >
                {emoji}
              </div>
            ))}
          </div>
        </div>
      ))}
    </div>
  );
}

/** Whether this browser shows popovers in the top layer (above the dialog the field is in). */
export function hasPopover(): boolean {
  return typeof HTMLElement !== "undefined" && Object.hasOwn(HTMLElement.prototype, "popover");
}

/** Wider screens place the picker beside its button; phones get a sheet at the bottom. */
const WIDE_QUERY = "(min-width: 40rem)";

/** Places the open picker under its button, or above it when the screen has no room below. */
function place(panel: HTMLElement, anchor: HTMLElement) {
  if (!window.matchMedia?.(WIDE_QUERY).matches) {
    panel.style.removeProperty("top");
    panel.style.removeProperty("left");
    return;
  }
  const at = anchor.getBoundingClientRect();
  const size = panel.getBoundingClientRect();
  const margin = 8;
  const below = at.bottom + 4;
  const top =
    below + size.height <= window.innerHeight - margin
      ? below
      : Math.max(margin, at.top - 4 - size.height);
  const left = Math.min(Math.max(margin, at.left), window.innerWidth - size.width - margin);
  panel.style.top = `${top}px`;
  panel.style.left = `${left}px`;
}

type PickerProps = {
  /** The panel's id, which its button names (`popovertarget`). */
  id: string;
  /** The button that opens it: the picker sits beside it and gives focus back to it. */
  anchor: RefObject<HTMLElement | null>;
  value: string;
  onPick: (emoji: string) => void;
  /** Where popovers are missing, whether it shows (the button toggles it). */
  open: boolean;
  /** It opened or closed (the button, Escape, a tap outside, a pick). */
  onOpenChange: (open: boolean) => void;
  /** The browser has popovers (`hasPopover`). */
  popover: boolean;
};

/**
 * The emoji picker: a search field over the grid of the curated emojis (`EmojiGrid`), and under
 * them a field to paste any other emoji, checked by the project icon's rule. On wider screens it
 * is a popover beside its button, on phones a sheet at the bottom; both sit in the top layer
 * (`popover`, opened by the button's `popovertarget`), above the dialog the form is in, and close
 * on Escape or a tap outside. Without popovers it opens under the button.
 */
export function EmojiPicker({
  id,
  anchor,
  value,
  onPick,
  open,
  onOpenChange,
  popover,
}: PickerProps) {
  const panel = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState("");
  const [paste, setPaste] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const change = useRef(onOpenChange);
  change.current = onOpenChange;

  // Opening places the panel and puts focus in it: the search field with a keyboard, the chosen
  // emoji on a touch screen (whose keyboard stays down until the field is tapped).
  const opened = useCallback(() => {
    const element = panel.current;
    const button = anchor.current;
    if (!element || !button) return;
    place(element, button);
    if (finePointer()) search.current?.focus();
    else element.querySelector<HTMLElement>('[role="option"][tabindex="0"]')?.focus();
  }, [anchor]);

  const reset = useCallback(() => {
    setQuery("");
    setPaste("");
    setProblem(null);
  }, []);

  useEffect(() => {
    const element = panel.current;
    if (!element || !popover) return;
    const toggle = (event: Event) => {
      const now = (event as ToggleEvent).newState === "open";
      change.current(now);
      if (now) opened();
      else reset();
    };
    const resize = () => {
      if (anchor.current && element.matches(":popover-open")) place(element, anchor.current);
    };
    element.addEventListener("toggle", toggle);
    window.addEventListener("resize", resize);
    return () => {
      element.removeEventListener("toggle", toggle);
      window.removeEventListener("resize", resize);
    };
  }, [anchor, popover, opened, reset]);

  // Without popovers the button toggles `open`; a tap outside closes it.
  useEffect(() => {
    if (popover || !open) return;
    opened();
    const outside = (event: PointerEvent) => {
      const target = event.target as Node;
      if (!panel.current?.contains(target) && !anchor.current?.contains(target)) {
        change.current(false);
        reset();
      }
    };
    document.addEventListener("pointerdown", outside);
    return () => document.removeEventListener("pointerdown", outside);
  }, [anchor, popover, open, opened, reset]);

  function choose(emoji: string) {
    onPick(emoji);
    if (popover) panel.current?.hidePopover();
    else {
      change.current(false);
      reset();
    }
    anchor.current?.focus();
  }

  function use() {
    const next = pasteProblem(paste);
    setProblem(next);
    if (next === null) choose(paste.trim());
  }

  return (
    <div
      ref={panel}
      id={id}
      {...(popover ? { popover: "auto" } : { hidden: !open })}
      role="dialog"
      aria-label="Choose an icon"
      onKeyDown={(event) => {
        if (popover || event.key !== "Escape") return;
        // Otherwise the dialog around the form would take Escape and close.
        event.preventDefault();
        event.stopPropagation();
        change.current(false);
        reset();
        anchor.current?.focus();
      }}
      className={`emoji-panel ${popover ? "" : "absolute top-full left-0 z-40 mt-1"}`}
    >
      <div className="relative border-b border-line p-2">
        <LuSearch aria-hidden className="input-icon left-4" />
        <input
          ref={search}
          type="search"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          onKeyDown={(event) => {
            if (event.nativeEvent.isComposing) return;
            if (event.key === "ArrowDown") {
              const first = panel.current?.querySelector<HTMLElement>(
                '[role="option"][tabindex="0"]'
              );
              if (first) {
                event.preventDefault();
                first.focus();
              }
            } else if (event.key === "Enter") {
              // Enter picks the first match instead of sending the project form.
              event.preventDefault();
              const first = findEmojis(query)[0];
              if (first) choose(first);
            }
          }}
          placeholder="Search emoji"
          aria-label="Search emoji"
          autoComplete="off"
          spellCheck={false}
          className="field-input mt-0 py-1.5 pl-8"
        />
      </div>
      <div className="max-h-64 overflow-y-auto overscroll-contain p-2 max-sm:max-h-[45dvh]">
        <EmojiGrid query={query} value={value} onPick={choose} />
      </div>
      <div className="border-t border-line p-2">
        <div className="flex gap-2">
          <input
            value={paste}
            onChange={(event) => {
              setPaste(event.target.value);
              setProblem(null);
            }}
            onKeyDown={(event) => {
              if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
              // Enter uses the emoji instead of sending the project form.
              event.preventDefault();
              use();
            }}
            placeholder="Or paste any emoji"
            aria-label="Or paste any emoji"
            aria-invalid={problem ? true : undefined}
            aria-describedby={problem ? `${id}-problem` : undefined}
            autoComplete="off"
            className="field-input mt-0 min-w-0 flex-1 py-1.5"
          />
          <button type="button" onClick={use} className="button-quiet">
            Use
          </button>
        </div>
        {problem ? (
          <p id={`${id}-problem`} role="alert" className="field-error">
            {problem}
          </p>
        ) : null}
      </div>
    </div>
  );
}
