#!/usr/bin/env bash
# Mount an extension directory and capture a headless render.
# Usage: scripts/dev/render-extension.sh <extension-dir> [out.png]
set -euo pipefail
EXT_DIR="${1:?usage: render-extension.sh <extension-dir> [out.png]}"
OUT="${2:-/tmp/extension-render.png}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
if [[ -x "$ROOT/hippocompass" ]]; then
  "$ROOT/hippocompass" --extensions "$EXT_DIR" --headless-render "$OUT" --frames 10
else
  (cd "$ROOT" && blood run --release -- --extensions "$EXT_DIR" --headless-render "$OUT" --frames 10)
fi
echo "rendered: $OUT"
