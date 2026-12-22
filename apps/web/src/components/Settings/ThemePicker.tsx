import {
  ACCENTS,
  type Accent,
  readAccent,
  readTheme,
  saveAccent,
  saveTheme,
  THEMES,
  type Theme,
} from "@web/theme";
import { useState } from "react";

const LABELS: Record<Theme, string> = { system: "System", light: "Light", dark: "Dark" };

const ACCENT_LABELS: Record<Accent, string> = {
  blue: "Blue",
  orange: "Orange",
  green: "Green",
  teal: "Teal",
  violet: "Violet",
  pink: "Pink",
  slate: "Slate",
};

/** Light, dark, or the system's scheme, as a radio group. */
export function ThemePicker() {
  const [theme, setTheme] = useState<Theme>(readTheme);
  return (
    <fieldset className="setting-row">
      <legend className="sr-only">Theme</legend>
      <span aria-hidden>Theme</span>
      <div className="segments">
        {THEMES.map((option) => (
          <label key={option} className="segment">
            <input
              type="radio"
              name="theme"
              value={option}
              checked={theme === option}
              onChange={() => {
                saveTheme(option);
                setTheme(option);
              }}
              className="sr-only"
            />
            {LABELS[option]}
          </label>
        ))}
      </div>
    </fieldset>
  );
}

/** The accent color as round swatches, each in its own color. */
export function AccentPicker() {
  const [accent, setAccent] = useState<Accent>(readAccent);
  return (
    <fieldset className="setting-row flex-wrap">
      <legend className="sr-only">Accent Color</legend>
      <span aria-hidden>Accent Color</span>
      <div className="flex flex-wrap gap-2.5">
        {ACCENTS.map((option) => (
          <label
            key={option}
            data-accent={option}
            title={ACCENT_LABELS[option]}
            className="relative size-[1.625rem] cursor-pointer rounded-full bg-(--accent) ring-offset-2 ring-offset-canvas has-checked:ring-2 has-checked:ring-(--accent) has-focus-visible:outline-2 has-focus-visible:outline-offset-4 has-focus-visible:outline-fg pointer-coarse:size-9"
          >
            <input
              type="radio"
              name="accent"
              value={option}
              aria-label={ACCENT_LABELS[option]}
              checked={accent === option}
              onChange={() => {
                saveAccent(option);
                setAccent(option);
              }}
              className="absolute inset-0 m-0 size-full cursor-pointer appearance-none rounded-full"
            />
          </label>
        ))}
      </div>
    </fieldset>
  );
}
