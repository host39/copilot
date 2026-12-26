import { ChoicePanel } from "@web/components/Dialog/ChoicePanel";
import { KeyHint } from "@web/components/Shortcuts/Keys";
import type { ShortcutId } from "@web/shortcuts";
import { type KeyboardEvent, type ReactNode, useEffect, useId, useRef, useState } from "react";
import { LuCheck, LuEllipsisVertical } from "react-icons/lu";

export type MenuItem = {
  key: string;
  label: string;
  icon?: ReactNode;
  onSelect: () => void;
  /** `danger` for destructive actions (Delete). */
  tone?: "danger";
  /** The shortcut that does the same, shown at the right with a mouse or trackpad. */
  hint?: ShortcutId;
  /** A choice among the menu's items (a radio item): marked with a check while chosen. */
  checked?: boolean;
};

const TONE_CLASS_MAP = { default: "text-fg", danger: "text-danger" } as const;

const PLACE_CLASS_MAP = {
  "below-end": "top-full right-0 mt-1",
  "below-start": "top-full left-0 mt-1",
  "above-end": "bottom-full right-0 mb-1",
  "above-start": "bottom-full left-0 mb-1",
  "adaptive-end": "bottom-full right-0 mb-1 sm:top-full sm:bottom-auto sm:mt-1 sm:mb-0",
  "adaptive-start": "bottom-full left-0 mb-1 sm:top-full sm:bottom-auto sm:mt-1 sm:mb-0",
} as const;

type MenuProps = {
  /** Names the list, and the button when it has no `trigger`. */
  label: string;
  items: MenuItem[];
  /** The button's content instead of the ellipsis; its text then names the button. */
  trigger?: ReactNode;
  /** The button's classes (the square `icon-button` by default). */
  buttonClass?: string;
  /** The wrapper's classes, for a trigger that must shrink (a long title). */
  className?: string;
  /**
   * Where the list opens: below the button (default), above it (a row at the bottom), or
   * `adaptive`, above on phones (where the button sits at the screen's bottom) and below on
   * wider screens.
   */
  side?: "below" | "above" | "adaptive";
  /** Which edge of the button the list lines up with. */
  align?: "start" | "end";
};

/**
 * An overflow menu: a button that opens a list of actions below (or above) it. Arrow keys move
 * between the actions, Escape or a tap outside closes it, and choosing an action closes it first.
 */
export function Menu({
  label,
  items,
  trigger,
  buttonClass = "icon-button",
  className = "",
  side = "below",
  align = "end",
}: MenuProps) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const id = useId();

  useEffect(() => {
    if (!open) return;
    const items = root.current?.querySelectorAll<HTMLButtonElement>('[role^="menuitem"]');
    const chosen = Array.from(items ?? []).find(
      (item) => item.getAttribute("aria-checked") === "true"
    );
    (chosen ?? items?.[0])?.focus();
    const outside = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", outside);
    return () => document.removeEventListener("pointerdown", outside);
  }, [open]);

  function move(event: KeyboardEvent<HTMLDivElement>) {
    const entries = Array.from(
      root.current?.querySelectorAll<HTMLButtonElement>('[role^="menuitem"]') ?? []
    );
    const at = entries.indexOf(document.activeElement as HTMLButtonElement);
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (event.key === "Escape") {
      event.preventDefault();
      setOpen(false);
      button.current?.focus();
    } else if (step !== undefined && entries.length > 0) {
      event.preventDefault();
      entries[(at + step + entries.length) % entries.length]?.focus();
    } else if (event.key === "Home" || event.key === "End") {
      event.preventDefault();
      entries[event.key === "Home" ? 0 : entries.length - 1]?.focus();
    }
  }

  return (
    <div ref={root} className={`relative ${className}`}>
      <button
        ref={button}
        type="button"
        aria-label={trigger ? undefined : label}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        onClick={() => setOpen((value) => !value)}
        className={buttonClass}
      >
        {trigger ?? <LuEllipsisVertical aria-hidden />}
      </button>
      {open ? (
        <ChoicePanel
          title={label}
          onClose={() => setOpen(false)}
          className={`menu-panel absolute z-30 ${PLACE_CLASS_MAP[`${side}-${align}`]}`}
        >
          <div id={id} role="menu" aria-label={label} tabIndex={-1} onKeyDown={move}>
            {items.map((item) => (
              <button
                key={item.key}
                type="button"
                {...(item.checked === undefined
                  ? { role: "menuitem" }
                  : { role: "menuitemradio", "aria-checked": item.checked })}
                onClick={() => {
                  setOpen(false);
                  // Focus goes back to the button, so a dialog the action opens returns it there.
                  button.current?.focus();
                  item.onSelect();
                }}
                className={`menu-item ${TONE_CLASS_MAP[item.tone ?? "default"]}`}
              >
                {item.icon ? (
                  <span aria-hidden className="flex w-4 shrink-0 justify-center text-muted">
                    {item.icon}
                  </span>
                ) : null}
                <span className="min-w-0 flex-1 truncate">{item.label}</span>
                {item.hint ? <KeyHint id={item.hint} /> : null}
                {item.checked ? <LuCheck aria-hidden className="shrink-0 text-fg" /> : null}
              </button>
            ))}
          </div>
        </ChoicePanel>
      ) : null}
    </div>
  );
}
