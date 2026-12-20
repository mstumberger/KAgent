#!/usr/bin/env bash
# Open the KAgent presence overlay in a chrome-less browser window (no Tauri needed).
# Starts kagentd if it is not running. Usage: kagent-overlay.sh [--talk]
# The API token is on no command line (token-guard.md section 4.1): the bearer header goes to curl on standard
# input, and the window opens with a one-time ticket (30 s, one use) that the page exchanges for the token.
set -euo pipefail
cfg="${KAGENT_HOME:+$KAGENT_HOME/config}"; cfg="${cfg:-$HOME/.config/kagent}"
port="${KAGENT_PORT:-7878}"
api="http://127.0.0.1:$port"
repo="$(cd "$(dirname "$0")/.." && pwd)"
if ! (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null; then
  # The installed program first (scripts/install.sh links it into ~/.local/bin, which a menu's PATH often lacks): an install never
  # depends on the build folder. The build folder only when nothing is installed.
  bin="$HOME/.local/bin/kagentd"
  [ -x "$bin" ] || bin="$(command -v kagentd || echo "$repo/target/release/kagentd")"
  # A debug build honours the test seams of the audio and the lock (voice-audio.md section 4.1): it is never the fallback of this script
  # unless the owner says so.
  [ -x "$bin" ] || { if [ "${KAGENT_ALLOW_DEBUG_DAEMON:-}" = 1 ]; then bin="$repo/target/debug/kagentd"; fi; }
  [ -x "$bin" ] || { echo "kagent-overlay: no installed or release kagentd; set KAGENT_ALLOW_DEBUG_DAEMON=1 to use target/debug" >&2; exit 1; }
  nohup "$bin" serve >/dev/null 2>&1 &
  for _ in $(seq 40); do (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null && break; sleep 0.2; done
fi
# POST to the daemon with the bearer header read from standard input (`printf` is a shell builtin: no process).
post() { printf 'Authorization: Bearer %s\n' "$(cat "$cfg/token")" | curl -fsS -X POST -H @- "$api$1"; }
q="overlay"
if [ "${1:-}" = "--talk" ]; then
  # The microphone starts only by a one-time marker of the daemon (voice.md section 14.3).
  marker="$(post /api/voice/listen-marker | sed -n 's/.*"marker":"\([0-9a-f]*\)".*/\1/p')"
  [ -n "$marker" ] && q="overlay&listen=$marker"
fi
ticket="$(post /api/ui/ticket | sed -n 's/.*"ticket":"\([0-9a-f]*\)".*/\1/p')"
[ -n "$ticket" ] || { echo "kagent-overlay: the daemon gave no ticket" >&2; exit 1; }
url="$api/?$q#ticket=$ticket"
browser="$(command -v brave-browser || command -v brave || command -v google-chrome || command -v chromium || command -v chromium-browser || command -v microsoft-edge || true)"
if [ -n "$browser" ]; then
  exec "$browser" --app="$url" --window-size=380,560 --class=kagent-overlay
fi
# No Chromium-family browser (e.g. stock Fedora): a normal Firefox window works too.
exec firefox --new-window "$url"
