#!/usr/bin/env bash
# Install Hippocompass' self-updating per-user desktop client, launcher, icon.
#
# The client binary is installed via Rune's `--install-linux` unpacked layout
# (`~/.local/lib/hippocompass/bin/hippocompass` + `install.json`, matching the
# `rune-update` updater OpenCode Desktop ships). `hippocompass-launch` starts the
# local server if needed and execs that installed copy; desktop icons/launcher
# stay managed here (`--no-xdg` avoids colliding with the custom launcher entry).
set -euo pipefail

HERE="$(cd "$(dirname "$(readlink -f "$0")")" && pwd)"
ROOT="$(cd "$HERE/.." && pwd)"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
BIN_DIR="$HOME/.local/bin"
APP_DIR="$DATA_HOME/applications"
ICON_DIR="$DATA_HOME/icons/hicolor/scalable/apps"

CLIENT="${HIPPOCOMPASS_CLIENT_BIN:-}"
if [[ -z "$CLIENT" ]]; then
  for candidate in "$ROOT/target/release/hippocompass" "$ROOT/target/debug/hippocompass"; do
    if [[ -x "$candidate" ]]; then
      CLIENT="$candidate"
      break
    fi
  done
fi
if [[ -z "$CLIENT" || ! -x "$CLIENT" ]]; then
  echo "Hippocompass client not built. Run: (cd \"$ROOT\" && cargo build -p hippocompass-client)" >&2
  exit 1
fi

# `--install-linux` refuses to replace an install receipt from another
# channel (e.g. stable release -> local dev build). Remove only the installed
# client prefix and its symlink when switching channels; server data, DB,
# media, password and chat session live in ~/.local/share and are untouched.
CLIENT_CHANNEL="$("$CLIENT" --version 2>/dev/null | sed -n 's/.*(\([^()]*\))$/\1/p' | head -n1)"
INSTALL_PREFIX="$HOME/.local/lib/hippocompass"
if [[ -n "$CLIENT_CHANNEL" && -f "$INSTALL_PREFIX/install.json" ]]; then
  EXISTING_CHANNEL="$(sed -n 's/.*"channel"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$INSTALL_PREFIX/install.json" | head -n1)"
  if [[ -n "$EXISTING_CHANNEL" && "$EXISTING_CHANNEL" != "$CLIENT_CHANNEL" ]]; then
    echo "Switching client channel: $EXISTING_CHANNEL -> $CLIENT_CHANNEL"
    rm -rf "$INSTALL_PREFIX"
    rm -f "$HOME/.local/bin/hippocompass"
  fi
fi

"$CLIENT" --install-linux --no-xdg

mkdir -p "$BIN_DIR" "$APP_DIR" "$ICON_DIR"
chmod +x "$HERE/hippocompass-launch"
ln -sfn "$HERE/hippocompass-launch" "$BIN_DIR/hippocompass-launch"
sed "s|^Exec=hippocompass-launch$|Exec=$BIN_DIR/hippocompass-launch|" \
  "$HERE/hippocompass.desktop" >"$APP_DIR/hippocompass.desktop"
cp "$HERE/hippocompass.svg" "$ICON_DIR/hippocompass.svg"

if command -v desktop-file-validate >/dev/null 2>&1; then
  desktop-file-validate "$APP_DIR/hippocompass.desktop"
fi
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache "$DATA_HOME/icons/hicolor" >/dev/null 2>&1 || true
fi

echo "Installed: $APP_DIR/hippocompass.desktop"
echo "Command:   $BIN_DIR/hippocompass-launch"
echo "Client:    $HOME/.local/lib/hippocompass/bin/hippocompass (${CLIENT_CHANNEL:-unknown})"
echo "Icon:      $ICON_DIR/hippocompass.svg"
