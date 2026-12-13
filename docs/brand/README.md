# Copilot Brand Kit

The brand for **Copilot**, a lightweight, self-hosted chat app for the models you already pay for or run yourself.

The mark is a **speech bubble with a spark**: a white chat bubble for the conversation, with a four-point spark cut into it for the model answering, on a Copilot Blue tile. It is the app's existing icon (`apps/web/public/icons/icon.svg`), redrawn here as the single source for every variant.

## What's Inside

- `logo/svg` and `logo/png` (PNGs at 2x):
  - `copilot-icon`: the mark on the Blue tile. The main logo.
  - `copilot-icon-light`: a Blue bubble on a white tile with a Line edge, for places where a solid blue tile is too heavy.
  - `copilot-lockup`: icon plus wordmark. Use this wherever there is room. `-white` is for dark backgrounds; `-light-icon` pairs the light tile with the Ink wordmark.
  - `copilot-wordmark`: "Copilot" text only, Inter Bold, outlined. `-white` for dark backgrounds.
  - `copilot-monochrome`: the bubble in one colour with the spark knocked out, on a transparent background, for stamps and single-colour print. `-white` for dark backgrounds.
  - `copilot-favicon` (SVG only): a simplified mark (bigger bubble and spark) for 16 to 48 px.
  - `copilot-maskable` (SVG only): full-bleed Blue square with the mark inside the safe zone.
- `icons`: `favicon.ico` (16, 32, 48), `favicon.svg`, `icon-16` to `icon-1024` PNGs, `apple-touch-icon-180.png`, `android-chrome-192.png`, `android-chrome-512.png`, `maskable-512.png`.
- `social`: `github-avatar-500.png` and `banner-1280x640` (repo social preview).
- `colors`: `copilot-tokens.css` (CSS variables with light and dark values, the same as `apps/web/src/assets/styles/main.css`) and `tokens.json`.

## Quick Use

Website `<head>`:

```html
<link rel="icon" href="/favicon.ico" sizes="any">
<link rel="icon" href="/favicon.svg" type="image/svg+xml">
<link rel="apple-touch-icon" href="/apple-touch-icon-180.png">
<link rel="manifest" href="/manifest.webmanifest">
```

Web manifest icons:

```json
"icons": [
  { "src": "/android-chrome-192.png", "sizes": "192x192", "type": "image/png" },
  { "src": "/android-chrome-512.png", "sizes": "512x512", "type": "image/png" },
  { "src": "/maskable-512.png", "sizes": "512x512", "type": "image/png", "purpose": "maskable" }
]
```

Repo social preview: Settings, General, Social preview, upload `social/banner-1280x640.png`.

## Icon Sizes

| Size | File | Notes |
| --- | --- | --- |
| 16, 32, 48 | `icon-16/32/48.png`, `favicon.ico` | Built from the simplified favicon mark |
| 64 to 1024 | `icon-64` … `icon-1024.png` | Full mark on the rounded Blue tile |
| 180 | `apple-touch-icon-180.png` | Square, iOS rounds the corners |
| 192, 512 | `android-chrome-*.png` | Rounded tile |
| 512 | `maskable-512.png` | Square; keep the mark inside the centre 80% circle |

Below 24 px always use the favicon mark; the spark gets too thin to read.

## Colors

| Name | Hex | Use |
| --- | --- | --- |
| Blue | #2457D6 | Icon tile and spark; accent text and buttons on light (6.2:1 on white) |
| Sky | #7AA5FF | Accent on dark (6.9:1 on Night) |
| Ink | #111318 | Wordmark, monochrome mark, body text (18.6:1 on white) |
| White | #FFFFFF | Speech bubble; light canvas |
| Surface | #F7F7F8 | Light surface; banner background |
| Line | #E3E5E9 | Dividers; edge of the light tile |
| Muted | #596070 | Secondary text on light (6.3:1 on white) |
| Night | #1C1D20 | Dark canvas |

Status colors, light and dark: danger #B42318 / #FF8A80, warn #A15C07 / #F5C26B, ok #067647 / #5FD3A0. Every text color is 4.5:1 or more on its canvas (WCAG AA); the ratios are in `colors/copilot-tokens.css`.

## Typography

- Headings, body and the wordmark: **Inter** (Bold 700 for the wordmark, Regular 400 and Medium 500 for text), with `"Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif` as fallbacks.

Inter is free on Google Fonts. The logo SVGs have text converted to outlines.

## Illustrations

unDraw illustrations are recolored to Blue by the `/undraw-illustrations` skill (`.claude/skills/undraw-illustrations`).

## Usage Rules

- Keep clear space around the logo equal to the spark's width (about a fifth of the tile).
- Don't recolour the bubble or spark, flip the bubble's tail, rotate the mark or add shadows and gradients.
- The spark always sits inside the bubble; never show it on its own as the logo.
- On photos or busy backgrounds use the icon on its tile, not the bare mark.
- Don't pair the mark with other companies' AI logos or sparkle icons.
