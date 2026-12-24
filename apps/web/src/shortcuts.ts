// The keyboard shortcuts: one list that both binds the keys (`hooks/useShortcuts`) and draws the
// cheat sheet (`components/Shortcuts/ShortcutsDialog`), so the two never disagree. Pure functions,
// so tests check every rule without a browser.
//
// `mod` is Cmd on macOS and Ctrl elsewhere. The list leaves the combinations browsers keep for
// themselves alone (Ctrl/Cmd with N, T, W, R, L, P, and Tab: new window and tab, close, reload,
// the address bar, print, switching tabs), the developer tools (F12, Ctrl+Shift+I and J, and
// Cmd+Option+I on a Mac), and on macOS Cmd+Shift+[ and ] (switching tabs) and Ctrl with letters
// (the text fields' Emacs keys, Ctrl+K deletes to the line's end). The combinations it does take
// only replace a browser default the page may override, named beside each one.

export type ShortcutId =
  | "help"
  | "search"
  | "settings"
  | "sidebar"
  | "newChat"
  | "previousChat"
  | "nextChat"
  | "focus"
  | "model"
  | "send"
  | "newline"
  | "stop"
  | "copy"
  | "details"
  | "delete";

/** The cheat sheet's groups, in its order. */
export const GROUPS = ["General", "Navigation", "Chat"] as const;

export type Group = (typeof GROUPS)[number];

/** A key with its modifiers. */
export type Combo = {
  /** `KeyboardEvent.key`: a lowercase letter, a character (`/`, `?`), or a named key. */
  key: string;
  /** Cmd on macOS, Ctrl elsewhere. */
  mod?: boolean;
  shift?: boolean;
  alt?: boolean;
  /** The key counts with or without Shift: some layouts need Shift to type `/` or `,`. */
  anyShift?: boolean;
};

/**
 * Where a shortcut acts: `app` also over a dialog the address opened (Settings, Search,
 * Scheduled, New Assistant), `page` only while no dialog is open (it acts on the screen behind),
 * and `local` is handled by the composer itself, listed here for the cheat sheet only.
 */
export type Scope = "app" | "page" | "local";

export type Shortcut = {
  id: ShortcutId;
  group: Group;
  /** What it does, in the cheat sheet's words. */
  label: string;
  /** The combinations; the first is the one hints show. */
  combos: readonly Combo[];
  scope: Scope;
};

export const SHORTCUTS: readonly Shortcut[] = [
  {
    id: "help",
    group: "General",
    label: "Show Keyboard Shortcuts",
    // `?` only while not typing; Ctrl+/ (ChatGPT's) anywhere.
    combos: [
      { key: "?", anyShift: true },
      { key: "/", mod: true, anyShift: true },
    ],
    scope: "app",
  },
  {
    id: "search",
    group: "General",
    label: "Search Chats",
    // Replaces the browser's search-in-the-address-bar key, as most web apps do.
    combos: [{ key: "k", mod: true }],
    scope: "app",
  },
  {
    id: "settings",
    group: "General",
    label: "Open Settings",
    // The desktop apps' Preferences key. Browsers on macOS may keep Cmd+, for their own settings.
    combos: [{ key: ",", mod: true }],
    scope: "app",
  },
  {
    id: "sidebar",
    group: "General",
    label: "Show or Hide the Sidebar",
    // Firefox's bookmarks sidebar gives way; no text field here uses Ctrl+B for bold.
    combos: [{ key: "b", mod: true }],
    scope: "page",
  },
  {
    id: "newChat",
    group: "Navigation",
    label: "New Chat",
    // ChatGPT's key; Chrome's bookmark manager gives way. Ctrl/Cmd+N stays the browser's.
    combos: [{ key: "o", mod: true, shift: true }],
    scope: "app",
  },
  {
    id: "previousChat",
    group: "Navigation",
    label: "Previous Chat in the Sidebar",
    // Alt with an arrow moves the caret on macOS, so it waits while a field holds text.
    combos: [{ key: "ArrowUp", alt: true }],
    scope: "page",
  },
  {
    id: "nextChat",
    group: "Navigation",
    label: "Next Chat in the Sidebar",
    combos: [{ key: "ArrowDown", alt: true }],
    scope: "page",
  },
  {
    id: "focus",
    group: "Chat",
    label: "Focus the Message Field",
    // `/` only while not typing; Shift+Esc (ChatGPT's, Chrome's task manager gives way) anywhere.
    combos: [
      { key: "/", anyShift: true },
      { key: "Escape", shift: true },
    ],
    scope: "page",
  },
  {
    id: "model",
    group: "Chat",
    label: "Choose the Model",
    // Chrome's profile menu and Firefox's responsive design mode give way.
    combos: [{ key: "m", mod: true, shift: true }],
    scope: "page",
  },
  {
    id: "send",
    group: "Chat",
    label: "Send the Message",
    combos: [{ key: "Enter" }],
    scope: "local",
  },
  {
    id: "newline",
    group: "Chat",
    label: "Add a Line to the Message",
    combos: [{ key: "Enter", shift: true }],
    scope: "local",
  },
  {
    id: "stop",
    group: "Chat",
    label: "Stop the Answer Being Written",
    combos: [{ key: "Escape" }],
    scope: "page",
  },
  {
    id: "copy",
    group: "Chat",
    label: "Copy the Last Answer",
    // ChatGPT's key; the developer tools' element picker gives way.
    combos: [{ key: "c", mod: true, shift: true }],
    scope: "page",
  },
  {
    id: "details",
    group: "Chat",
    label: "Show the Details of the Last Answer",
    // Firefox's page info and Safari's mail-this-page give way. Not Ctrl+Shift+I, the developer
    // tools on Linux and Windows.
    combos: [{ key: "i", mod: true }],
    scope: "page",
  },
  {
    id: "delete",
    group: "Chat",
    label: "Delete the Chat",
    combos: [{ key: "Backspace", mod: true, shift: true }],
    scope: "page",
  },
];

/** The shortcut named `id`. */
export function shortcutFor(id: ShortcutId): Shortcut {
  const found = SHORTCUTS.find((item) => item.id === id);
  if (!found) throw new Error(`unknown shortcut ${id}`);
  return found;
}

/**
 * When a combination fires while focus is in a text field: `always` for Ctrl or Cmd with a key
 * and named keys (Esc), which type nothing; `never` for a single character (`/`, `?`), which the
 * field needs; `empty` for Alt with a key, only while the field is empty (Alt with an arrow moves
 * the caret on macOS).
 */
export function typingRule(combo: Combo): "always" | "never" | "empty" {
  if (combo.mod) return "always";
  if (combo.alt) return "empty";
  return [...combo.key].length === 1 ? "never" : "always";
}

/** Where focus is: nowhere to type, an empty text field, or one holding text. */
export type Focus = "none" | "empty" | "text";

const TEXT_INPUTS = new Set([
  "text",
  "search",
  "email",
  "url",
  "tel",
  "password",
  "number",
  "date",
  "datetime-local",
  "time",
  "month",
  "week",
]);

type Target = {
  tagName?: string;
  type?: string;
  value?: string;
  isContentEditable?: boolean;
  textContent?: string | null;
} | null;

/** What the focused element (a key press's target) means for shortcuts ([`Focus`]). */
export function focusState(target: Target | EventTarget | null): Focus {
  if (!target || typeof target !== "object") return "none";
  const element = target as Exclude<Target, null>;
  if (element.isContentEditable) return element.textContent ? "text" : "empty";
  const tag = element.tagName?.toUpperCase();
  // A select takes the arrows and letters itself.
  if (tag === "SELECT") return "text";
  const field = tag === "TEXTAREA" || (tag === "INPUT" && TEXT_INPUTS.has(element.type ?? "text"));
  if (!field) return "none";
  return element.value ? "text" : "empty";
}

/** Whether `combo` may fire with focus in `focus` ([`typingRule`]). */
export function firesWhile(combo: Combo, focus: Focus): boolean {
  const rule = typingRule(combo);
  return focus === "none" || rule === "always" || (rule === "empty" && focus === "empty");
}

/** The part of a key press a shortcut reads. */
export type KeyPress = Pick<
  KeyboardEvent,
  | "key"
  | "code"
  | "ctrlKey"
  | "metaKey"
  | "shiftKey"
  | "altKey"
  | "isComposing"
  | "defaultPrevented"
>;

/**
 * Whether the press is `key`. A letter also counts by its place on the keyboard when the layout
 * types no Latin letter there (Cyrillic, Greek, or ø on a Norwegian O key), so Ctrl+K works on
 * every layout.
 */
function sameKey(key: string, press: KeyPress): boolean {
  if (!/^[a-z]$/.test(key)) return press.key === key;
  const typed = press.key.toLowerCase();
  if (/^[a-z]$/.test(typed)) return typed === key;
  return press.code === `Key${key.toUpperCase()}`;
}

/** Whether `press` is `combo` (Cmd for `mod` on a Mac, Ctrl elsewhere; the other one not held). */
export function matches(combo: Combo, press: KeyPress, mac: boolean): boolean {
  const mod = mac ? press.metaKey : press.ctrlKey;
  const other = mac ? press.ctrlKey : press.metaKey;
  if (Boolean(combo.mod) !== mod || other) return false;
  if (Boolean(combo.alt) !== press.altKey) return false;
  if (!combo.anyShift && Boolean(combo.shift) !== press.shiftKey) return false;
  return sameKey(combo.key, press);
}

/**
 * The shortcut a key press names, or `null`: never while an input method composes, once
 * something else took the key, or for the keys the composer handles itself.
 */
export function findShortcut(press: KeyPress, mac: boolean, focus: Focus): Shortcut | null {
  if (press.defaultPrevented || press.isComposing || press.key === "Process") return null;
  for (const item of SHORTCUTS) {
    if (item.scope === "local") continue;
    if (item.combos.some((combo) => matches(combo, press, mac) && firesWhile(combo, focus))) {
      return item;
    }
  }
  return null;
}

/** Whether two combinations can be the same key press. */
export function overlaps(left: Combo, right: Combo): boolean {
  return (
    left.key.toLowerCase() === right.key.toLowerCase() &&
    Boolean(left.mod) === Boolean(right.mod) &&
    Boolean(left.alt) === Boolean(right.alt) &&
    (Boolean(left.anyShift) ||
      Boolean(right.anyShift) ||
      Boolean(left.shift) === Boolean(right.shift))
  );
}

/** Whether the keyboard is a Mac's (Cmd instead of Ctrl, and the ⌘ ⇧ ⌥ symbols). */
export function isMac(platform?: string): boolean {
  const name = platform ?? navigatorPlatform();
  return /mac|iphone|ipad|ipod/i.test(name);
}

function navigatorPlatform(): string {
  const nav = globalThis.navigator as
    | (Navigator & { userAgentData?: { platform?: string } })
    | undefined;
  return nav?.userAgentData?.platform || nav?.platform || nav?.userAgent || "";
}

const KEY_NAMES: Record<string, [mac: string, other: string]> = {
  ArrowUp: ["↑", "↑"],
  ArrowDown: ["↓", "↓"],
  Escape: ["Esc", "Esc"],
  Backspace: ["⌫", "Backspace"],
  Enter: ["Enter", "Enter"],
};

/**
 * The keys of `combo` as a keyboard shows them, in each platform's order: `⇧ ⌘ O` on a Mac,
 * `Ctrl Shift O` elsewhere.
 */
export function comboKeys(combo: Combo, mac: boolean): string[] {
  const named = KEY_NAMES[combo.key];
  const key = named ? named[mac ? 0 : 1] : combo.key.toUpperCase();
  if (mac) {
    return [combo.alt ? "⌥" : "", combo.shift ? "⇧" : "", combo.mod ? "⌘" : "", key].filter(
      Boolean
    );
  }
  return [combo.mod ? "Ctrl" : "", combo.alt ? "Alt" : "", combo.shift ? "Shift" : "", key].filter(
    Boolean
  );
}

/** `combo` as one string for a tooltip: `⇧⌘O` on a Mac, `Ctrl+Shift+O` elsewhere. */
export function comboText(combo: Combo, mac: boolean): string {
  return comboKeys(combo, mac).join(mac ? "" : "+");
}

/** The first combination of shortcut `id`, as `comboText` writes it. */
export function hintFor(id: ShortcutId, mac: boolean = isMac()): string {
  const combo = shortcutFor(id).combos[0];
  return combo ? comboText(combo, mac) : "";
}

/** A tooltip with its shortcut: `Search (Ctrl+K)`. */
export function withHint(label: string, id: ShortcutId, mac: boolean = isMac()): string {
  return `${label} (${hintFor(id, mac)})`;
}

/**
 * Whether shortcuts of `scope` may act while `open` dialogs show: `app` ones over the dialogs the
 * address opened and the drawer, `page` ones only with nothing open (they act on the screen
 * behind, and a sheet or a confirmation has the user's attention).
 */
export function scopeOpen(scope: Scope, open: readonly ("route" | "drawer" | "other")[]): boolean {
  if (scope === "local") return false;
  if (scope === "page") return open.length === 0;
  return open.every((kind) => kind !== "other");
}

/**
 * The chat `step` places from `current` in the sidebar's order (`ids`), or `null` past either
 * end. From a screen that is no chat in the list, both directions start at the top.
 */
export function stepChat(
  ids: readonly string[],
  current: string | null,
  step: 1 | -1
): string | null {
  const at = current === null ? -1 : ids.indexOf(current);
  if (at === -1) return ids[0] ?? null;
  return ids[at + step] ?? null;
}
