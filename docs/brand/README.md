# Copilot Brand Kit

The brand for **Copilot**, a lightweight, self-hosted chat app for the models you already pay for or run yourself.

The mark is a **speech bubble with a spark**: a white chat bubble for the conversation, with a four-point spark cut into it for the model answering, on a Copilot Blue tile. The SVG files in `logo/svg` are its only source: `make icons` writes every icon of the kit, the web app, and the Linux and Android apps from them.

## What's Inside

- `logo/svg` and `logo/png` (PNGs at 2x):
  - `copilot-icon`: the mark on the Blue tile. The main logo.
  - `copilot-icon-light`: a Blue bubble on a white tile with a Line edge, for places where a solid blue tile is too heavy.
  - `copilot-lockup`: icon plus wordmark. Use this wherever there is room. `-white` is for dark backgrounds; `-light-icon` pairs the light tile with the Ink wordmark.
  - `copilot-wordmark`: "Copilot" text only, Inter Bold, outlined. `-white` for dark backgrounds.
  - `copilot-monochrome`: the bubble in one colour with the spark knocked out, on a transparent background, for stamps and single-colour print. `-white` for dark backgrounds.
  - `copilot-favicon` (SVG only): a simplified mark (bigger bubble and spark) for 16 to 48 px.
  - `copilot-maskable` (SVG only): full-bleed Blue square with the mark inside the safe zone.
  - `copilot-android-foreground`, `-background`, `-monochrome` (SVG only): the layers of Android's launcher icon. The monochrome one is for themed icons, which Android tints.
- `icons`: `favicon.ico` (16 to 256), `favicon.svg`, `icon-16` to `icon-1024` PNGs, `apple-touch-icon-180.png`, `android-chrome-192.png`, `android-chrome-512.png`, `maskable-512.png`.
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

After a change to a mark, regenerate the icons and look at the changed files:

```bash
make icons
```

`scripts/icons.sh` runs the Tauri CLI of the workspace, and `scripts/icons.json` names the Android layers. The PNG files in `logo/png` and the banner are exported by hand, since they hold outlined text and other sizes.

Repo social preview: Settings, General, Social preview, upload `social/banner-1280x640.png`.

## Icon Sizes

| Size | File | Notes |
| --- | --- | --- |
| 16, 32, 48 | `icon-16/32/48.png`, `favicon.ico` | Built from the simplified favicon mark |
| 64 to 1024 | `icon-64` … `icon-1024.png` | Full mark on the rounded Blue tile |
| 180 | `apple-touch-icon-180.png` | Square, the system rounds the corners |
| 192, 512 | `android-chrome-*.png` | Rounded tile |
| 512 | `maskable-512.png` | Square; keep the mark inside the centre 80% circle |

Below 24 px always use the favicon mark; the spark gets too thin to read.

## Colors

The logo has colors of its own, which never change with the theme or the accent:

| Name | Hex | Use |
| --- | --- | --- |
| Blue | #2457D6 | Icon tile and spark |
| Ink | #111318 | Wordmark, monochrome mark |
| White | #FFFFFF | Speech bubble |

The app uses these (contrast on its canvas in brackets):

| Token | Light | Dark | Use |
| --- | --- | --- | --- |
| `canvas` | #FFFFFF | #0F1B33 | Page background |
| `surface` | #FAF6EE | #16243F | Sidebar and panels |
| `raised` | #F3EDE2 | #1F3050 | Raised and hovered areas |
| `line` | #E6DED0 | #2C3E63 | Dividers |
| `fg` | #16213A (16.0:1) | #F1F5FD (15.7:1) | Text |
| `muted` | #55617A (6.2:1) | #A6B3CC (8.1:1) | Secondary text |
| `accent` | #2F5FD6 (5.6:1) | #8CB4FF (8.2:1) | Links and buttons, until the user picks another accent |
| `danger` | #B42318 (6.6:1) | #FF8A80 (7.5:1) | Errors |
| `warn` | #8F5106 (6.3:1) | #F5C26B (10.5:1) | Warnings |
| `ok` | #16794C (5.4:1) | #6EE7B7 (11.3:1) | Success |
| `attention` | #F29A1F (2.2:1) | #F5C26B (10.5:1) | Marks and dots, never text |

Every text color is 4.5:1 or more on canvas and surface (WCAG AA). A test of the web app compares `colors/copilot-tokens.css` with its stylesheet.

## Typography

- Headings: **Outfit**. Body: **Inter** (Regular 400 and Medium 500), with `"Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif` as fallbacks. Wordmark: Inter Bold 700.

Both fonts are free (SIL Open Font License) and bundled with the web app, so nothing loads from another server. The logo SVGs have text converted to outlines.

## Illustrations

unDraw illustrations are recolored to Blue by the `/undraw-illustrations` skill (`.claude/skills/undraw-illustrations`).

## Usage Rules

- Keep clear space around the logo equal to the spark's width (about a fifth of the tile).
- Don't recolour the bubble or spark, flip the bubble's tail, rotate the mark or add shadows and gradients.
- The spark always sits inside the bubble; never show it on its own as the logo.
- On photos or busy backgrounds use the icon on its tile, not the bare mark.
- Don't pair the mark with other companies' AI logos or sparkle icons.

## Trademark

The Copilot logo™ is a trademark of this project. The repository's license does not cover it or the image files in this folder, and nobody may use them for another project. See [TRADEMARKS.md](../../TRADEMARKS.md).
