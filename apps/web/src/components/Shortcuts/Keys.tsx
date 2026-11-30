import {
  type Combo,
  comboKeys,
  comboText,
  isMac,
  type ShortcutId,
  shortcutFor,
} from "@web/shortcuts";

/** One combination as keyboard keys (`⇧ ⌘ O`, `Ctrl Shift O`). */
export function ComboKeys({ combo, mac = isMac() }: { combo: Combo; mac?: boolean }) {
  return (
    <span className="inline-flex items-center gap-1">
      {comboKeys(combo, mac).map((key) => (
        <kbd key={key} className="kbd">
          {key}
        </kbd>
      ))}
    </span>
  );
}

/**
 * The first combination of shortcut `id` as quiet text beside a control's label (`⌘K`,
 * `Ctrl+K`), shown with a mouse or trackpad only. Screen readers hear the control's
 * `aria-keyshortcuts` instead ([`ariaKeys`]).
 */
export function KeyHint({ id, mac = isMac() }: { id: ShortcutId; mac?: boolean }) {
  const combo = shortcutFor(id).combos[0];
  if (!combo) return null;
  return (
    <kbd aria-hidden className="key-hint">
      {comboText(combo, mac)}
    </kbd>
  );
}

const ARIA_KEYS: Record<string, string> = { "?": "?", "/": "/", ",": "," };

/** Shortcut `id` in the `aria-keyshortcuts` form (`Control+K`, `Meta+Shift+O`). */
export function ariaKeys(id: ShortcutId, mac: boolean = isMac()): string {
  return shortcutFor(id)
    .combos.map((combo) =>
      [
        combo.mod ? (mac ? "Meta" : "Control") : "",
        combo.alt ? "Alt" : "",
        combo.shift ? "Shift" : "",
        ARIA_KEYS[combo.key] ?? (combo.key.length === 1 ? combo.key.toUpperCase() : combo.key),
      ]
        .filter(Boolean)
        .join("+")
    )
    .join(" ");
}
