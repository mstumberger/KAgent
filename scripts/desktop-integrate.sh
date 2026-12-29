#!/usr/bin/env bash
# Owner-run (no sudo): add "KAgent" and "KAgent Talk" to the app menu on any desktop,
# plus the desktop-specific parts: KDE gets the KRunner plugin, GNOME gets a
# push-to-talk shortcut (Super+Alt+Space) and the Window Calls hint.
# Run it again to update an older installation: the entries are rewritten in place (the menu entry
# "KAgent" no longer carries the API token on its command line: token-guard.md section 4.1).
#
#   scripts/desktop-integrate.sh              install (and update)
#   scripts/desktop-integrate.sh --uninstall  remove everything this script installed
#
# KAgent's own window (shell.md section 10.14): when the program `kagent-window` exists (KAGENT_WINDOW_BIN, else
# window/target/release/kagent-window, else on the PATH) it is linked into ~/.local/bin (where the daemon looks), and its menu entry
# and icon are installed. No sudo: only the owner's own folders.
set -euo pipefail
repo="$(cd "$(dirname "$0")/.." && pwd)"
apps="$HOME/.local/share/applications"
bindir="$HOME/.local/bin"
icondir="$HOME/.local/share/icons/hicolor/512x512/apps"
icons="$repo/assets/icons"
runners="$HOME/.local/share/krunner/dbusplugins"

# A program's path as `Exec=` wants it: in double quotes, so a folder with a space stays one argument. Inside them " ` $ and \ get a
# backslash, each backslash is then doubled (the entry's own string escape), and % is doubled (it starts a field code).
exec_path() {
  local s="$1" bs='\'
  s="${s//"$bs"/"$bs$bs"}"; s="${s//\"/"$bs\""}"; s="${s//\`/"$bs\`"}"; s="${s//\$/"$bs\$"}"
  s="${s//"$bs"/"$bs$bs"}"; s="${s//%/%%}"
  printf '"%s"' "$s"
}
# The same path for a GNOME shortcut: a shell word in single quotes, with the rest of the command, as a GVariant string.
gnome_command() {
  local s="$1" bs='\' q="'"
  s="'${s//"$q"/"$q$bs$q$q"}'${2:+ $2}"
  s="${s//"$bs"/"$bs$bs"}"; s="${s//\"/"$bs\""}"
  printf '"%s"' "$s"
}

# The menu shows the entries at once; without the program, or when it fails, at the next login.
refresh_menu() {
  if ! command -v update-desktop-database >/dev/null || ! update-desktop-database "$apps" 2>/dev/null; then
    echo "The menu entries show at your next login."
  fi
}

if [[ "${1:-}" == "--uninstall" ]]; then
  # Only what this script made: the entries, the icon, the KRunner plugin, and the link when it is a link (a real file stays).
  rm -f "$apps/kagent.desktop" "$apps/kagent-talk.desktop" "$apps/kagent-window.desktop" "$icondir/kagent.png" "$runners/kagent.desktop"
  [[ -L "$bindir/kagent-window" ]] && rm -f "$bindir/kagent-window"
  refresh_menu
  echo "Removed the KAgent menu entries, the icon, the KRunner plugin and the kagent-window link."
  echo "A GNOME push-to-talk shortcut, if you made one, is in Settings -> Keyboard -> Custom Shortcuts."
  exit 0
fi
mkdir -p "$apps"
cat > "$apps/kagent-talk.desktop" <<DESK
[Desktop Entry]
Type=Application
Name=KAgent Talk
Comment=Open the KAgent overlay and start talking
Exec=$(exec_path "$repo/scripts/kagent-overlay.sh") --talk
Icon=$icons/icon.png
Categories=Utility;
DESK
cat > "$apps/kagent.desktop" <<DESK
[Desktop Entry]
Type=Application
Name=KAgent
Comment=Local system agent
Exec=$(exec_path "$repo/scripts/kagent-open.sh")
Icon=$icons/icon.png
Categories=System;Utility;
DESK
# KAgent's own window: the program, when it exists.
host="${KAGENT_WINDOW_BIN:-}"
if [[ -z "$host" ]]; then
  host="$repo/window/target/release/kagent-window"
  [[ -f "$host" ]] || host="$(command -v kagent-window)" || host=""
fi
if [[ -n "$host" && -f "$host" && -x "$host" ]]; then
  mkdir -p "$bindir" "$icondir"
  host="$(cd "$(dirname "$host")" && pwd)/$(basename "$host")"
  if [[ "$host" != "$bindir/kagent-window" ]]; then ln -sfn "$host" "$bindir/kagent-window"; fi
  cp "$icons/icon.png" "$icondir/kagent.png"
  cat > "$apps/kagent-window.desktop" <<DESK
[Desktop Entry]
Type=Application
Name=KAgent window
Comment=Show KAgent's window (the program chosen in Settings -> Desktop and apps -> Window)
Exec=$(exec_path "$repo/scripts/kagent-open.sh")
Icon=kagent
Categories=System;Utility;
DESK
  echo "KAgent's own window: linked $bindir/kagent-window, added the menu entry and the icon. Choose it in Settings -> Desktop and apps -> Window."
else
  rm -f "$apps/kagent-window.desktop"
  echo "KAgent's own window is not built (see docs/WINDOW.md); the Brave window stays."
fi
refresh_menu
desktop="${XDG_CURRENT_DESKTOP:-}"
echo "Added KAgent and KAgent Talk to the app menu."
case "${desktop,,}" in
  *gnome*|*unity*)
    # Custom shortcut: append to the existing list, never replace it.
    base=/org/gnome/settings-daemon/plugins/media-keys
    path="$base/custom-keybindings/kagent-talk/"
    list=$(gsettings get org.gnome.settings-daemon.plugins.media-keys custom-keybindings)
    if [[ "$list" != *"kagent-talk"* ]]; then
      if [[ "$list" == "@as []" || "$list" == "[]" ]]; then new="['$path']"; else new="${list%]}, '$path']"; fi
      gsettings set org.gnome.settings-daemon.plugins.media-keys custom-keybindings "$new"
    fi
    schema="org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:$path"
    gsettings set "$schema" name "KAgent Talk"
    gsettings set "$schema" command "$(gnome_command "$repo/scripts/kagent-overlay.sh" --talk)"
    # The binding is in assets/integration-hotkeys.txt, which the daemon reads too: the `input` tool refuses the same keys.
    binding=$(awk '$1 == "gnome" { print $2 }' "$repo/assets/integration-hotkeys.txt")
    gsettings set "$schema" binding "${binding:-<Super><Alt>space}"
    echo "GNOME: Super+Alt+Space starts talking (change it in Settings -> Keyboard -> Custom Shortcuts)."
    if [[ "${XDG_SESSION_TYPE:-}" == "wayland" ]]; then
      echo "GNOME Wayland: for window control install the 'Window Calls' extension: https://extensions.gnome.org/extension/4724/window-calls/"
    fi
    exit 0
    ;;
  *kde*|*plasma*) ;;
  *)
    echo "Bind a key to 'KAgent Talk' in your desktop's keyboard settings for push-to-talk."
    exit 0
    ;;
esac
# KDE: KRunner plugin (Alt+Space "ka <question>"): served by kagentd on D-Bus.
mkdir -p "$runners"
cat > "$runners/kagent.desktop" <<DESK
[Desktop Entry]
Name=KAgent
Comment=Ask KAgent: type "ka <question>", "ka doctor", "ka stop"
Icon=audio-input-microphone
Type=Service
X-KDE-ServiceTypes=Plasma/Runner
X-KDE-PluginInfo-Name=kagent
X-KDE-PluginInfo-Version=0.1
X-KDE-PluginInfo-License=MIT
X-KDE-PluginInfo-EnabledByDefault=true
X-Plasma-API=DBus
X-Plasma-DBusRunner-Service=org.kagent.KRunner
X-Plasma-DBusRunner-Path=/runner
DESK
kquitapp6 krunner 2>/dev/null || true
echo "KDE: added the KRunner plugin (Alt+Space: ka <question>)."
kde_key=$(awk '$1 == "kde" { print $2 }' "$repo/assets/integration-hotkeys.txt")
echo "Bind a key to 'KAgent Talk' in System Settings -> Shortcuts for push-to-talk (${kde_key:-Meta+Alt+Space} is the one KAgent's input tool never presses for a model)."
