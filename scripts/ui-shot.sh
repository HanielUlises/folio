#!/bin/sh
# Screenshot Folio's UI without touching your real library or stealing input.
#
#   scripts/ui-shot.sh OUT.png [DELAY] [-- folio args…]
#
# Runs the debug build (`cargo build` in src-tauri first) with throwaway data,
# cache and config folders, captures the window after DELAY seconds (default
# 4) and exits. In this mode the app ignores all keyboard and mouse input, so
# the capture is deterministic. Useful variables:
#   FOLIO_DATA=path/to/folio-data.json   start from this library
#   FOLIO_MOBILE=1                        phone layout in a phone-sized window
#   FOLIO_BUILTIN_PICKER=1                Folio's own file browser
set -e
OUT=$(realpath -m "$1"); shift
DELAY=${1:-4}; [ $# -gt 0 ] && shift
[ "$1" = "--" ] && shift
ROOT=$(cd "$(dirname "$0")/.." && pwd)
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/data/com.folio.pdf" "$TMP/cache" "$TMP/config"
[ -n "$FOLIO_DATA" ] && cp "$FOLIO_DATA" "$TMP/data/com.folio.pdf/folio-data.json"
XDG_DATA_HOME="$TMP/data" XDG_CACHE_HOME="$TMP/cache" XDG_CONFIG_HOME="$TMP/config" \
FOLIO_SCREENSHOT="$OUT" FOLIO_SCREENSHOT_DELAY="$DELAY" \
    timeout 90 "$ROOT/src-tauri/target/debug/folio" "$@" >/dev/null 2>&1 || true
[ -f "$OUT" ] && echo "$OUT" || { echo "no screenshot written" >&2; exit 1; }
