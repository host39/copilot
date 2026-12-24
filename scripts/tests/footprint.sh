#!/usr/bin/env bash
# Footprint budgets: each check prints what it measured, adds it to the CI run
# summary, and fails when a size passes its budget. The budgets sit a little above the sizes
# measured when they were set, so growth needs a deliberate change to this file.
#
#   bash scripts/tests/footprint.sh binaries target/release  # the release `server` and `migrate`
#   bash scripts/tests/footprint.sh web apps/web/dist         # gzip of the JS and CSS index.html loads
#   bash scripts/tests/footprint.sh image copilot:local       # the Copilot image
#
# The CI jobs run it after their builds: binaries in the Rust job, web in the lint job, and the
# image in image.yml.
set -euo pipefail

# Budgets in bytes, tightened at P6.3: server 22,271,536 and migrate 5,209,888 (the stripped
# release profile CI builds), first load 152,771 gzip, and the image 19,028,360 as
# `docker image inspect` reports it on the runner, where it equals the compressed layers (other
# Docker setups report other numbers for the same image). The server budget rose to 26 MiB with
# sharing (issue #12): the server measured 25,205,504 bytes, 39 KB over the old 24 MiB. The image
# budget rose to 23 MB with memories, search, specialists, and plugins: together about 1 MB of
# code, 22,206,636 bytes. The web budget rose from 170 KB to 180 KB with their screens, 176,500
# bytes: the screens load on demand, but their icons and response schemas are in shared chunks.
# The server budget rose to 30 MiB and the image budget to 25 MB with the RSAuth that signs in
# with OPAQUE: its curves, and the routes of second factors, sign-up, access tokens, and the
# vault, which it has no feature to leave out; 30,429,504 and 24,241,876 bytes. They rose to
# 32 MiB and 26 MB with the reader of PDF and Word files (ADR-012), about 2.6 MB of code;
# 33,040,976 bytes. They rose to 39 MiB and 31 MB with the pictures of scanned pages (ADR-012):
# drawing any PDF page takes about 6.9 MB of code and tables; 39,945,984 bytes. The server budget
# rose to 40 MiB with encrypted accounts (ADR-013): their routes and rows, and the RSAuth that
# shares between them, which it has no feature to leave out; 41,628,464 bytes. The web budget rose
# to 184 KB with them, 180,131 bytes: whether an account can be read here is asked before anything
# else, and the rest of their code loads on demand. The server budget rose to 41 MiB with plugins
# that run on the user's device (ADR-014), about 155 KB of code; 41,965,480 bytes. It rose
# to 42 MiB with notes and lasting threads (ADR-017), about 1.1 MB of code since then with the
# assistants; 43,048,888 bytes.
SERVER_MAX=$((42 * 1024 * 1024))
MIGRATE_MAX=$((6 * 1024 * 1024))
WEB_FIRST_LOAD_MAX=$((184 * 1000))
IMAGE_MAX=$((31 * 1000 * 1000))

rows=()
failed=0

# Records one measurement against its budget.
check() {
  local name="$1" bytes="$2" max="$3" verdict="ok"
  if ((bytes > max)); then
    verdict="over budget"
    failed=1
    echo "::error::$name is $bytes bytes, over its budget of $max (scripts/tests/footprint.sh)"
  fi
  echo "$name: $bytes bytes (budget $max, $verdict)"
  rows+=("| $name | $bytes | $max | $verdict |")
}

binaries() {
  local dir="$1"
  check "server binary" "$(stat -c %s "$dir/server")" "$SERVER_MAX"
  check "migrate binary" "$(stat -c %s "$dir/migrate")" "$MIGRATE_MAX"
}

# The scripts and stylesheets index.html loads before anything renders, gzip -9 each, as a
# browser would receive them compressed.
web() {
  local dist="$1" total=0 path bytes
  local assets
  assets="$(grep -oE '(src|href)="/[^"]+\.(js|css)"' "$dist/index.html" | sed -E 's/^(src|href)="\///; s/"$//')"
  [[ -n "$assets" ]] || {
    echo "::error::no scripts or stylesheets found in $dist/index.html"
    exit 1
  }
  while IFS= read -r path; do
    bytes="$(gzip -9c "$dist/$path" | wc -c)"
    echo "  $path: $bytes bytes gzip"
    total=$((total + bytes))
  done <<<"$assets"
  check "web first load (gzip)" "$total" "$WEB_FIRST_LOAD_MAX"
}

image() {
  check "image" "$(docker image inspect -f '{{.Size}}' "$1")" "$IMAGE_MAX"
}

case "${1:-}" in
  binaries) binaries "${2:?the folder with the release binaries}" ;;
  web) web "${2:?the web build folder}" ;;
  image) image "${2:?the image name}" ;;
  *)
    echo "usage: bash scripts/tests/footprint.sh binaries|web|image <path or image>" >&2
    exit 2
    ;;
esac

if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
  {
    echo "| Footprint | Bytes | Budget | Result |"
    echo "| --- | --- | --- | --- |"
    printf '%s\n' "${rows[@]}"
  } >>"$GITHUB_STEP_SUMMARY"
fi
exit "$failed"
