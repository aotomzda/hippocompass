#!/usr/bin/env bash
# Install the local Kokoro TTS runtime for Hippocompass: a Python 3.13 venv with
# kokoro-onnx plus the Kokoro v1.0 ONNX model and voices. Idempotent. Network
# access is needed only here; the service runs offline once installed.
set -euo pipefail

SELF="$(readlink -f "$0")"
ROOT="$(cd "$(dirname "$SELF")/.." && pwd)"

DATA="${HIPPOCOMPASS_KOKORO_DATA_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/hippocompass/kokoro}"
VENV="$DATA/venv"
PYTHON="$VENV/bin/python"
MODELS="$DATA/models"
MODEL="$MODELS/kokoro-v1.0.onnx"
VOICES="$MODELS/voices-v1.0.bin"
MODEL_BASE_URL="https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0"
KOKORO_ONNX_SPEC="kokoro-onnx==0.6.1"
MODEL_SHA256="7d5df8ecf7d4b1878015a32686053fd0eebe2bc377234608764cc0ef3636a6c5"
VOICES_SHA256="bca610b8308e8d99f32e6fe4197e7ec01679264efed0cac9140fe9c29f1fbf7d"

if ! command -v uv >/dev/null 2>&1; then
  echo "kokoro-setup: 'uv' is required but was not found in PATH." >&2
  echo "kokoro-setup: install uv (https://docs.astral.sh/uv/getting-started/installation/) and re-run $0" >&2
  exit 1
fi
if ! command -v sha256sum >/dev/null 2>&1; then
  echo "kokoro-setup: 'sha256sum' (coreutils) is required but was not found in PATH." >&2
  exit 1
fi

mkdir -p "$DATA" "$MODELS"

if [[ ! -x "$PYTHON" ]]; then
  echo "kokoro-setup: creating Python 3.13 venv at $VENV"
  uv venv --python 3.13 --clear "$VENV"
fi

echo "kokoro-setup: installing/refreshing $KOKORO_ONNX_SPEC in $VENV"
uv pip install --python "$PYTHON" "$KOKORO_ONNX_SPEC"

sha256_matches() {
  local expected="$1"
  local file="$2"
  printf '%s  %s\n' "$expected" "$file" | sha256sum -c --status - 2>/dev/null
}

download_model() {
  local name="$1"
  local expected="$2"
  local dest="$MODELS/$name"
  if [[ -s "$dest" ]]; then
    if sha256_matches "$expected" "$dest"; then
      echo "kokoro-setup: model file already present and verified: $dest"
      return 0
    fi
    echo "kokoro-setup: existing $dest failed SHA-256 verification; re-downloading" >&2
    rm -f "$dest"
  fi
  local part="$dest.part"
  echo "kokoro-setup: downloading $name -> $dest"
  if ! curl -fSL --retry 3 --retry-delay 2 -o "$part" "$MODEL_BASE_URL/$name"; then
    rm -f "$part"
    echo "kokoro-setup: failed to download $MODEL_BASE_URL/$name" >&2
    exit 1
  fi
  if ! sha256_matches "$expected" "$part"; then
    rm -f "$part"
    echo "kokoro-setup: SHA-256 mismatch for downloaded $name (expected $expected); removed $part" >&2
    exit 1
  fi
  mv -f "$part" "$dest"
  echo "kokoro-setup: verified $name (sha256 $expected)"
}

download_model kokoro-v1.0.onnx "$MODEL_SHA256"
download_model voices-v1.0.bin "$VOICES_SHA256"

# Quick sanity check that the venv can import the runtime and see the files.
"$PYTHON" - "$MODEL" "$VOICES" <<'PY'
import sys
import kokoro_onnx
from pathlib import Path

for path in sys.argv[1:]:
    p = Path(path)
    if not p.is_file() or p.stat().st_size == 0:
        raise SystemExit(f"kokoro-setup: missing or empty runtime file: {p}")
print(f"kokoro-setup: runtime OK (kokoro_onnx {getattr(kokoro_onnx, '__version__', 'installed')})")
PY

echo "kokoro-setup: Kokoro TTS runtime ready"
echo "  data dir:    $DATA"
echo "  venv:        $VENV"
echo "  model:       $MODEL"
echo "  voices:      $VOICES"
echo "  run service: $ROOT/packaging/kokoro-tts --host 127.0.0.1 --port 8880"
echo "  endpoint:    http://127.0.0.1:8880/v1/audio/speech (health: /v1/health)"
echo "  launcher auto-start: $ROOT/packaging/hippocompass-launch starts the service"
echo "  automatically when nothing is healthy at HIPPOCOMPASS_KOKORO_URL"
