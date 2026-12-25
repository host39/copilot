#!/usr/bin/env bash
# Writes every icon of the brand kit, the web app, and the apps from the SVG files in
# docs/brand/logo/svg, with the Tauri CLI of the workspace: `make icons`.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../../.."
svg="$PWD/docs/brand/logo/svg"
kit="$PWD/docs/brand/icons"
web="$PWD/apps/web/public/icons"
native="$PWD/packages/native/icons"
res="$PWD/apps/apk/gen/android/app/src/main/res"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

tauri_icon() {
  pnpm --silent --filter @copilot/apk exec tauri icon "$@" >"$work/log" 2>&1 || {
    cat "$work/log" >&2
    return 1
  }
}

# png <mark> <size> <file>...: the mark as a square PNG.
png() {
  local mark="$1" size="$2"
  shift 2
  tauri_icon "$svg/copilot-$mark.svg" --png "$size" --output "$work/png"
  for file in "$@"; do cp "$work/png/${size}x${size}.png" "$file"; done
}

# The apps: desktop icons, and the layers and older launcher icons of Android.
tauri_icon "$PWD/docs/brand/scripts/icons.json" --output "$work/apps"
cp "$work"/apps/{32x32,64x64,128x128,128x128@2x,icon}.png "$work"/apps/icon.{ico,icns} "$native/"
cp -R "$work"/apps/android/mipmap-* "$res/"

# The kit. Below 64 pixels the favicon's thicker strands stay readable.
for size in 16 32 48; do png favicon "$size" "$kit/icon-$size.png"; done
for size in 64 128 256 1024; do png icon "$size" "$kit/icon-$size.png"; done
png icon 192 "$kit/android-chrome-192.png" "$web/icon-192.png"
png icon 512 "$kit/icon-512.png" "$kit/android-chrome-512.png" "$web/icon-512.png"
png maskable 180 "$kit/apple-touch-icon-180.png" "$web/apple-touch-icon.png"
png maskable 512 "$kit/maskable-512.png" "$web/maskable-512.png"
tauri_icon "$svg/copilot-favicon.svg" --output "$work/favicon"
cp "$work/favicon/icon.ico" "$kit/favicon.ico"
cp "$svg/copilot-favicon.svg" "$kit/favicon.svg"
cp "$svg/copilot-icon.svg" "$web/icon.svg"
