#!/usr/bin/env bash
# Build a Linux client release artifact and the `latest.json` manifest consumed
# by the Rune self-updater (`GitHubReleasesFeed` -> `releases/latest/download/latest.json`).
#
# Usage: packaging/build-client-release.sh <version> [out-dir]
# Env:   NOTES="release notes" SEQUENCE=<monotonic integer> HIPPOCOMPASS_CLIENT_BIN=<override binary>
set -euo pipefail

VERSION="${1:-${VERSION:-}}"
OUT_DIR="${2:-${OUT_DIR:-dist}}"
if [[ -z "$VERSION" ]]; then
  echo "usage: $0 <version> [out-dir]" >&2
  exit 2
fi

if [[ ! "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+([.-][0-9A-Za-z.-]+)?$ ]]; then
  echo "invalid release version: $VERSION (expected semver like 0.2.0)" >&2
  exit 2
fi

if [[ "$(uname -s)" != "Linux" ]]; then
  echo "client releases are currently built on Linux" >&2
  exit 1
fi

case "$(uname -m)" in
  x86_64) ARCH="x64" ;;
  aarch64|arm64) ARCH="arm64" ;;
  *)
    echo "unsupported Linux architecture: $(uname -m)" >&2
    exit 1
    ;;
esac

ROOT="$(cd "$(dirname "$(readlink -f "$0")")/.." && pwd)"
cd "$ROOT"
mkdir -p "$OUT_DIR"

if [[ -n "${HIPPOCOMPASS_CLIENT_BIN:-}" ]]; then
  BIN="$HIPPOCOMPASS_CLIENT_BIN"
else
  HIPPOCOMPASS_VERSION="$VERSION" HIPPOCOMPASS_BUILD_CHANNEL=stable \
    cargo build --release -p hippocompass-client
  BIN="$ROOT/target/release/hippocompass"
fi
if [[ ! -x "$BIN" ]]; then
  echo "client binary not found or not executable: $BIN" >&2
  exit 1
fi

# A release binary must report exactly the version/channel the updater probes.
REPORTED="$("$BIN" --version)"
EXPECTED="hippocompass $VERSION (stable)"
if [[ "$REPORTED" != "$EXPECTED" ]]; then
  echo "release binary reports '$REPORTED', expected '$EXPECTED'" >&2
  exit 1
fi

STAGING="$(mktemp -d "${TMPDIR:-/tmp}/hippocompass-release.XXXXXX")"
trap 'rm -rf "$STAGING"' EXIT
mkdir -p "$STAGING/bin"
cp "$BIN" "$STAGING/bin/hippocompass"
chmod 0755 "$STAGING/bin/hippocompass"

ARCHIVE_NAME="hippocompass-${VERSION}-linux-${ARCH}.tar.zst"
ARCHIVE_PATH="$OUT_DIR/$ARCHIVE_NAME"
case "$(uname -m)" in
  x86_64) TARGET_KEY="linux-x64-zst" ;;
  aarch64|arm64) TARGET_KEY="linux-arm64-zst" ;;
esac

command -v zstd >/dev/null 2>&1 || { echo "zstd is required to package releases" >&2; exit 1; }
tar --zstd --owner=0 --group=0 --numeric-owner -cf "$ARCHIVE_PATH" -C "$STAGING" bin

SIZE="$(stat -c%s "$ARCHIVE_PATH")"
SHA256="$(sha256sum "$ARCHIVE_PATH" | awk '{print $1}')"
SEQUENCE="${SEQUENCE:-${GITHUB_RUN_NUMBER:-1}}"
NOTES="${NOTES:-Hippocompass $VERSION}"

VERSION="$VERSION" \
ARCHIVE_NAME="$ARCHIVE_NAME" \
TARGET_KEY="$TARGET_KEY" \
SIZE="$SIZE" \
SHA256="$SHA256" \
SEQUENCE="$SEQUENCE" \
NOTES="$NOTES" \
python3 - "$OUT_DIR/latest.json" <<'PY'
import json, os, sys
manifest = {
    "schema": 1,
    "app": "hippocompass",
    "artifact": "client",
    "channel": "stable",
    "sequence": int(os.environ["SEQUENCE"]),
    "release": {
        "version": os.environ["VERSION"],
        "notes": os.environ["NOTES"],
        "rollout_percent": 100,
        "required": False,
        "targets": {
            os.environ["TARGET_KEY"]: {
                "url": os.environ["ARCHIVE_NAME"],
                "size": int(os.environ["SIZE"]),
                "sha256": os.environ["SHA256"],
            }
        },
    },
}
with open(sys.argv[1], "w", encoding="utf-8") as f:
    json.dump(manifest, f, indent=2)
    f.write("\n")
PY

echo "Archive:  $ARCHIVE_PATH ($SIZE bytes, sha256 $SHA256)"
echo "Manifest: $OUT_DIR/latest.json"
