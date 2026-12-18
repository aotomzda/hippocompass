#!/usr/bin/env bash
# Install Hippocompass' per-user desktop launcher (Rune desktop client), icon,
# and launcher command.
set -euo pipefail

HERE="$(cd "$(dirname "$(readlink -f "$0")")" && pwd)"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
BIN_DIR="$HOME/.local/bin"
APP_DIR="$DATA_HOME/applications"
ICON_DIR="$DATA_HOME/icons/hicolor/scalable/apps"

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
echo "Icon:      $ICON_DIR/hippocompass.svg"
