#!/usr/bin/env bash
# The System Interface icon set from ONE master (brand.md section 6): the mark unchanged,
# centred on an Ink tile with a 12% margin. Inkscape renders the PNGs; nothing is installed
# by this script. Run from anywhere:
#
#   scripts/make-icons.sh
#
# It writes app/src-tauri/icons/{32x32,128x128,icon}.png, the Plasma widget's icon
# (plasmoid/org.kde.kagent.voice/contents/icons/) and web/public/favicon.svg. The old icon
# set is kept in app/src-tauri/icons/kagent-legacy/ on the first run.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
master="$root/scripts/icons/si-mark-tile.svg"
inkscape="${INKSCAPE:-/snap/bin/inkscape}"
icons="$root/app/src-tauri/icons"
legacy="$icons/kagent-legacy"

if [ ! -x "$inkscape" ]; then
  echo "Inkscape not found at $inkscape. Install it or set INKSCAPE to its path." >&2
  exit 1
fi
if [ ! -f "$master" ]; then
  echo "The master $master is missing." >&2
  exit 1
fi

# Keep the old set once, before the first overwrite.
if [ ! -d "$legacy" ]; then
  mkdir -p "$legacy"
  for f in 32x32.png 128x128.png icon.png; do
    if [ -f "$icons/$f" ]; then
      cp -p "$icons/$f" "$legacy/$f"
    fi
  done
fi

png() {
  local size="$1" out="$2"
  "$inkscape" "$master" \
    --export-type=png \
    --export-filename="$out" \
    --export-width="$size" \
    --export-height="$size" \
    --export-area-page
}

png 32 "$icons/32x32.png"
png 128 "$icons/128x128.png"
png 512 "$icons/icon.png"

# The Plasma widget's icon and the tab icon are the same tile as a file.
mkdir -p "$root/plasmoid/org.kde.kagent.voice/contents/icons"
cp "$master" "$root/plasmoid/org.kde.kagent.voice/contents/icons/org.kde.kagent.voice.svg"
cp "$master" "$root/web/public/favicon.svg"

echo "icons written from $master"
