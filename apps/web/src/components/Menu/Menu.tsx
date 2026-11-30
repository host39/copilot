import { type KeyboardEvent, type ReactNode, useEffect, useId, useRef, useState } from "react";
import { LuEllipsisVertical } from "react-icons/lu";

export type MenuItem = {
  key: string;
  label: string;
  icon?: ReactNode;
  onSelect: () => void;
  /** `danger` for destructive actions (Delete). */
  tone?: "danger";
};

const TONE_CLASS_MAP = { default: "text-fg", danger: "text-danger" } as const;

const PLACE_CLASS_MAP = {
  "below-end": "top-full right-0 mt-1",
  "below-start": "top-full left-0 mt-1",
  "above-end": "bottom-full right-0 mb-1",
  "above-start": "bottom-full left-0 mb-1",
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
  /** Where the list opens: below the button (default) or above it (a row at the bottom). */
  side?: "below" | "above";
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
    root.current?.querySelector<HTMLButtonElement>('[role="menuitem"]')?.focus();
    const outside = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", outside);
    return () => document.removeEventListener("pointerdown", outside);
  }, [open]);

  function move(event: KeyboardEvent<HTMLDivElement>) {
    const entries = Array.from(
      root.current?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]') ?? []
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
        <div
          id={id}
          role="menu"
          aria-label={label}
          tabIndex={-1}
          onKeyDown={move}
          className={`absolute z-30 min-w-56 rounded-md border border-line bg-canvas p-1 shadow-sm ${PLACE_CLASS_MAP[`${side}-${align}`]}`}
        >
          {items.map((item) => (
            <button
              key={item.key}
              type="button"
              role="menuitem"
              onClick={() => {
                setOpen(false);
                item.onSelect();
              }}
              className={`flex min-h-10 w-full items-center gap-3 rounded-md px-3 text-left text-sm hover:bg-raised focus-visible:bg-raised focus-visible:outline-none ${TONE_CLASS_MAP[item.tone ?? "default"]}`}
            >
              {item.icon ? (
                <span aria-hidden className="text-muted">
                  {item.icon}
                </span>
              ) : null}
              {item.label}
            </button>
          ))}
        </div>
      ) : null}
    </div>
  );
}
