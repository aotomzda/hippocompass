#!/usr/bin/env bash
# Install (or refresh) the per-user development desktop entry for Hippocompass.
# No sudo, no system-wide changes, and no changes to stable entries.
set -euo pipefail

die() {
  echo "install-dev-desktop.sh: $1" >&2
  exit "${2:-1}"
}

SELF="$(readlink -f "${BASH_SOURCE[0]}")"
HERE="$(cd "$(dirname "$SELF")" && pwd)"
ROOT="$(cd "$HERE/.." && pwd)"

[[ -n "${HOME:-}" ]] || die "HOME is not set"
[[ -f "$ROOT/package.blood" && -f "$ROOT/workspace.blood" ]] || \
  die "cannot locate the Hippocompass Blood source checkout from $SELF"

TEMPLATE="$HERE/hippocompass-dev.desktop"
LAUNCH_SRC="$HERE/hippocompass-dev-launch"
ICON_SRC="$HERE/hippocompass.svg"
for file in "$TEMPLATE" "$LAUNCH_SRC" "$ICON_SRC"; do
  [[ -f "$file" ]] || die "missing required file: $file"
done

DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
BIN_DIR="$HOME/.local/bin"
APP_DIR="$DATA_HOME/applications"
ICON_DIR="$DATA_HOME/icons/hicolor/scalable/apps"
DESKTOP_OUT="$APP_DIR/hippocompass-dev.desktop"
LAUNCH_LINK="$BIN_DIR/hippocompass-dev-launch"
ICON_OUT="$ICON_DIR/hippocompass.svg"

if [[ "$BIN_DIR" == *$'\n'* || "$BIN_DIR" == *$'\r'* || "$LAUNCH_LINK" == *$'\n'* || "$LAUNCH_LINK" == *$'\r'* ]]; then
  die "refusing to write a desktop entry with a newline in the launcher path"
fi

# GLib-based launchers reject '%' in Exec paths (even escaped as '%%'), so
# refuse such a launcher path instead of installing an unusable entry.
if [[ "$BIN_DIR" == *%* || "$LAUNCH_LINK" == *%* ]]; then
  die "launcher path contains '%', which GLib-based desktop launchers cannot load from Exec: $LAUNCH_LINK (use a HOME path without '%', or run packaging/hippocompass-dev-launch directly)"
fi

VALIDATOR=""
if command -v desktop-file-validate >/dev/null 2>&1; then
  VALIDATOR="$(command -v desktop-file-validate)"
fi

if [[ -n "$VALIDATOR" ]] && ! "$VALIDATOR" "$TEMPLATE"; then
  die "source desktop entry failed validation: $TEMPLATE"
fi

# Quote and escape the Exec argument per the desktop entry spec when needed.
exec_line_value() {
  local value="$1"
  local safe='^[A-Za-z0-9_./+-]+$'
  if [[ "$value" =~ $safe ]]; then
    printf '%s' "$value"
    return 0
  fi
  local out="" ch i
  for ((i = 0; i < ${#value}; i++)); do
    ch="${value:i:1}"
    case "$ch" in
      '\') out+='\\\\' ;;
      '"') out+='\\"' ;;
      '`') out+='\\`' ;;
      '$') out+='\\$' ;;
      *) out+="$ch" ;;
    esac
  done
  printf '"%s"' "$out"
}

exec_value="$(exec_line_value "$LAUNCH_LINK")"

mkdir -p "$BIN_DIR" "$APP_DIR" "$ICON_DIR"

if ! chmod +x "$LAUNCH_SRC"; then
  die "failed to mark launcher executable: $LAUNCH_SRC"
fi

tmp_desktop=""
tmp_icon=""
cleanup() {
  [[ -z "$tmp_desktop" ]] || rm -f "$tmp_desktop"
  [[ -z "$tmp_icon" ]] || rm -f "$tmp_icon"
}
trap cleanup EXIT

tmp_desktop="$(mktemp --suffix=.desktop "$APP_DIR/.hippocompass-dev.XXXXXX")"
while IFS= read -r line || [[ -n "$line" ]]; do
  if [[ "$line" == Exec=* ]]; then
    printf 'Exec=%s\n' "$exec_value"
  else
    printf '%s\n' "$line"
  fi
done <"$TEMPLATE" >"$tmp_desktop"

if [[ -n "$VALIDATOR" ]] && ! "$VALIDATOR" "$tmp_desktop"; then
  die "generated desktop entry failed validation"
fi

if ! ln -sfn "$LAUNCH_SRC" "$LAUNCH_LINK"; then
  die "failed to create launcher symlink: $LAUNCH_LINK"
fi

tmp_icon="$(mktemp "$ICON_DIR/.hippocompass.svg.XXXXXX")"
cp "$ICON_SRC" "$tmp_icon"
chmod 0644 "$tmp_icon"
mv -f "$tmp_icon" "$ICON_OUT"
tmp_icon=""

chmod 0644 "$tmp_desktop"
if ! mv -f "$tmp_desktop" "$DESKTOP_OUT"; then
  die "failed to install desktop entry: $DESKTOP_OUT"
fi
tmp_desktop=""

if [[ -n "$VALIDATOR" ]] && ! "$VALIDATOR" "$DESKTOP_OUT"; then
  die "installed desktop entry failed validation: $DESKTOP_OUT"
fi

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache "$DATA_HOME/icons/hicolor" >/dev/null 2>&1 || true
fi

echo "Installed desktop entry: $DESKTOP_OUT"
echo "Launcher symlink: $LAUNCH_LINK -> $LAUNCH_SRC"
echo "Repository root: $ROOT"
echo "Launch from the app menu: Hippocompass Dev"
echo "Or run: $LAUNCH_LINK"
