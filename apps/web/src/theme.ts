// Light and dark themes, and the accent color. The page follows the system scheme by default; the
// user can pin one in Settings, Appearance. The choice lives in `localStorage` and in
// `<meta name="color-scheme">`, which `main.css` maps to the `color-scheme` property that every color
// token (`light-dark()`) follows. The accent is the root's `data-accent`. `public/theme.js` applies
// stored choices before the first paint.

import { readItem, removeItem, writeItem } from "@web/storage";

export type Theme = "system" | "light" | "dark";

export const THEMES: readonly Theme[] = ["system", "light", "dark"];

const THEME_KEY = "copilot.color-scheme";

/** The stored choice; anything unknown reads as `system`. */
export function readTheme(): Theme {
  const stored = readItem(THEME_KEY);
  return stored === "light" || stored === "dark" ? stored : "system";
}

/** The `color-scheme` value for a choice. */
export function colorScheme(theme: Theme): string {
  return theme === "system" ? "light dark" : theme;
}

/** Shows `theme` on this page. */
export function applyTheme(theme: Theme): void {
  const meta = globalThis.document?.querySelector<HTMLMetaElement>('meta[name="color-scheme"]');
  if (meta) meta.content = colorScheme(theme);
}

/** Stores and shows `theme`; `system` removes the stored choice. */
export function saveTheme(theme: Theme): void {
  if (theme === "system") removeItem(THEME_KEY);
  else writeItem(THEME_KEY, theme);
  applyTheme(theme);
}

export type Accent = "blue" | "orange" | "green" | "teal" | "violet" | "pink" | "slate";

/** The accents of the picker, in its order; the first is the default. */
export const ACCENTS: readonly Accent[] = [
  "blue",
  "orange",
  "green",
  "teal",
  "violet",
  "pink",
  "slate",
];

const ACCENT_KEY = "copilot.accent";

/** The stored accent; anything unknown reads as blue. */
export function readAccent(): Accent {
  const stored = readItem(ACCENT_KEY);
  return ACCENTS.find((accent) => accent === stored) ?? "blue";
}

function applyAccent(accent: Accent): void {
  const root = globalThis.document?.documentElement;
  if (root) root.dataset.accent = accent;
}

/** Stores and shows `accent`; blue removes the stored choice. */
export function saveAccent(accent: Accent): void {
  if (accent === "blue") removeItem(ACCENT_KEY);
  else writeItem(ACCENT_KEY, accent);
  applyAccent(accent);
}

// Another tab changed the theme: show the same one.
globalThis.addEventListener?.("storage", (event: StorageEvent) => {
  if (event.key === THEME_KEY || event.key === null) applyTheme(readTheme());
  if (event.key === ACCENT_KEY || event.key === null) applyAccent(readAccent());
});
