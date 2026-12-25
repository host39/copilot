# Copilot Brand Kit

The brand for **Copilot**, a lightweight, self-hosted chat app for the models you already pay for or run yourself.

The mark is a **braided ring**: two strands, ink and red, woven around each other in three waves. It stands on its own, with no box behind it. A box is used only where a platform needs a solid icon.

## What's Inside

- `logo/svg` and `logo/png`:
  - `copilot-mark`: the bare ring. The main logo on light backgrounds. `-white` (white and red) is for dark backgrounds.
  - `copilot-lockup`: ring plus wordmark. Use this wherever there is room. `-white` for dark backgrounds; `-light-icon` puts the ring on a white tile.
  - `copilot-wordmark`: "Copilot" text only, Inter Bold, outlined. `-white` for dark backgrounds.
  - `copilot-monochrome`: the ring in one colour, on a transparent background. `-white` for dark backgrounds.
  - `copilot-icon`: the ring on a white rounded tile, for app icons. `-light` adds a thin edge; `-dark` is on an ink tile.
  - `copilot-favicon` (SVG only): thicker strands for 16 to 48 px. It turns the ink strand white in dark mode.
  - `copilot-maskable` (SVG only): full-bleed white square with the ring inside the safe zone.
  - `copilot-android-foreground`, `-background`, `-monochrome` (SVG only): the layers of Android's launcher icon.
- `icons`: `favicon.ico`, `favicon.svg`, `icon-16` to `icon-1024` PNGs, `apple-touch-icon-180.png`, `android-chrome-192.png`, `android-chrome-512.png`, `maskable-512.png`.
  `favicon.svg` follows dark mode. `favicon.ico` and `icon-16/32/48.png` are for light backgrounds; `favicon-dark.ico` and `icon-dark-16/32/48.png` are for dark ones.
- `social`: `github-avatar-500.png` and `banner-1280x640` (repo social preview).
- `colors`: `copilot-tokens.css` and `tokens.json`.

## In This Repo

The SVG files in `logo/svg` are the source of every icon. After a change to one, run `make icons` and look at the changed files. It rewrites the icons of the kit, the web app, and the Linux and Android apps. The dark favicons, `logo/png` and the images in `social` are exported by hand.

Repo social preview: Settings, General, Social preview, upload `social/banner-1280x640.png`.

The interface colours (canvas, surface, accent and the rest) are in `colors/copilot-tokens.css`, the same as in the web app's stylesheet. A test compares them.

## Quick Use

```html
<link rel="icon" href="/favicon.ico" sizes="any">
<link rel="icon" href="/favicon.svg" type="image/svg+xml">
<link rel="apple-touch-icon" href="/apple-touch-icon-180.png">
<link rel="manifest" href="/manifest.webmanifest">
```

## Colours

| Name | Hex | Use |
| --- | --- | --- |
| Ink | #1A1A1A | First strand, wordmark |
| Red | #E5383B | Second strand |
| White | #FFFFFF | Ink strand and wordmark on dark, icon tiles |

## Typography

Headings are **Outfit**, body text is **Inter**. The wordmark is Inter Bold. The logo SVGs have text converted to outlines.

## Usage Rules

- Use the bare ring. Don't put a box behind it, except for app icons.
- Keep clear space around it of at least one strand's width.
- Don't recolour the strands, rotate the ring, or add shadows and gradients.
- On dark backgrounds always use the white and red version. The ink strand must never sit on a dark background.
- Use the ink and red version whenever colour is available; one colour is a last resort.
- Don't pair the mark with other companies' AI logos or sparkle icons.

## Trademark

The Copilot logo™ is a trademark of this project. The repository's license does not cover it or the image files in this folder, and nobody may use them for another project. See [TRADEMARKS.md](../../TRADEMARKS.md).
