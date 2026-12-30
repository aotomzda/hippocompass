#!/usr/bin/env bash
# Mount a single extension directory (init.js/init.ts) or parent extensions root and capture a headless render.
# Usage: scripts/dev/render-extension.sh <extension-dir-or-root> [out.png]
set -euo pipefail
EXT_DIR_ARG="${1:?usage: render-extension.sh <extension-dir-or-root> [out.png]}"
if [[ ! -d "$EXT_DIR_ARG" ]]; then
  echo "error: directory not found: $EXT_DIR_ARG" >&2
  exit 1
fi
EXT_DIR="$(cd "$EXT_DIR_ARG" && pwd)"
if [[ -n "${2:-}" ]]; then
  OUT_DIR="$(cd "$(dirname "$2")" && pwd)"
  OUT="$OUT_DIR/$(basename "$2")"
else
  OUT="$(mktemp /tmp/extension-render-XXXXXX.png)"
fi
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
if [[ -f "$EXT_DIR/init.js" || -f "$EXT_DIR/init.ts" ]]; then
  FLAG="--tool"
else
  FLAG="--extensions"
fi
if [[ -x "$ROOT/hippocompass" ]]; then
  "$ROOT/hippocompass" "$FLAG" "$EXT_DIR" --headless-render "$OUT" --frames 10
else
  (cd "$ROOT" && blood run --release -- "$FLAG" "$EXT_DIR" --headless-render "$OUT" --frames 10)
fi
echo "rendered: $OUT"
