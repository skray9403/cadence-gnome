#!/usr/bin/env bash
set -euo pipefail

PREFIX="${HOME}/.local"
BIN_DIR="${PREFIX}/bin"
APP_DIR="${PREFIX}/share/applications"
ICON_DIR="${PREFIX}/share/icons/hicolor/scalable/apps"
META_DIR="${PREFIX}/share/metainfo"

mkdir -p "${BIN_DIR}" "${APP_DIR}" "${ICON_DIR}" "${META_DIR}"

if [ -f "./cadence-music" ]; then
  BIN_SRC="./cadence-music"
elif [ -f "./target/release/cadence-music" ]; then
  BIN_SRC="./target/release/cadence-music"
else
  echo "Building cadence-music in release mode..."
  cargo build --release -p cadence-gnome
  BIN_SRC="./target/release/cadence-music"
fi

install -m 755 "${BIN_SRC}" "${BIN_DIR}/cadence-music"
install -m 644 data/io.github.cadence_music.App.desktop "${APP_DIR}/io.github.cadence_music.App.desktop"
install -m 644 data/io.github.cadence_music.App.metainfo.xml "${META_DIR}/io.github.cadence_music.App.metainfo.xml"
install -m 644 data/icons/hicolor/scalable/apps/io.github.cadence_music.App.svg "${ICON_DIR}/io.github.cadence_music.App.svg"

command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "${APP_DIR}" || true
command -v gtk4-update-icon-cache >/dev/null 2>&1 && gtk4-update-icon-cache -f -t "${PREFIX}/share/icons/hicolor" || true

echo "Installed Cadence Music to ${BIN_DIR}/cadence-music"
