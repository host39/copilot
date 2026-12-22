#!/usr/bin/env bash
# Builds the program that reads documents (packages/documents) and puts it where the APK takes
# native code from. Android starts programs only from there, and only files named lib*.so.
#
# Usage: bash scripts/reader.sh [aarch64|x86_64]   (needs NDK_HOME; tauri:build and tauri:dev run it)
set -euo pipefail

APP="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ARCH="${1:-aarch64}"
TARGET="$ARCH-linux-android"
case "$ARCH" in
  aarch64) ABI=arm64-v8a ;;
  x86_64) ABI=x86_64 ;;
  *)
    echo "apk.reader.unknown-architecture $ARCH" >&2
    exit 2
    ;;
esac

export CARGO_TARGET_DIR="$APP/../../target/tauri"
tools="${NDK_HOME:?set it to the folder of the Android NDK}/toolchains/llvm/prebuilt/linux-x86_64/bin"
linker="CARGO_TARGET_$(echo "$TARGET" | tr 'a-z-' 'A-Z_')_LINKER"
# 24 is the minSdk of the app.
export "$linker=$tools/${TARGET}24-clang"

cargo build --release --locked --manifest-path "$APP/../../Cargo.toml" \
  --package copilot-documents --bin copilot-reader --target "$TARGET"
install -D -m 755 "$CARGO_TARGET_DIR/$TARGET/release/copilot-reader" \
  "$APP/gen/android/app/src/main/jniLibs/$ABI/libreader.so"
