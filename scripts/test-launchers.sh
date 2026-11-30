#!/usr/bin/env bash
# The launchers put the API token on no command line (token-guard.md section 4.1, shell.md section 10.4), and
# desktop-integrate.sh updates an older installation in place. Everything runs against a temporary HOME and
# KAGENT_HOME, with stand-in programs on a PATH that holds no real browser, daemon, curl or desktop tool: no
# window opens, nothing of the real session is touched, no network.
set -euo pipefail
repo="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/kagent-launchers.XXXXXX")"
listener=""
cleanup() { [ -n "$listener" ] && kill "$listener" 2>/dev/null; wait 2>/dev/null || true; rm -rf "$work"; }
trap cleanup EXIT

TOKEN="5eC12e7a00000000000000000000000000000000000000000000000000c0ffee"
TICKET="0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
PORT=18977
CLOSED=18978
fail=0
check() { if eval "$2"; then echo "PASS $1"; else echo "FAIL $1"; fail=$((fail + 1)); fi; }

# The tools the scripts need, and nothing else: a real browser, daemon or desktop tool cannot be found.
tools="$work/tools"; stubs="$work/stubs"; log="$work/log"; mkdir -p "$tools" "$stubs" "$log"
for t in bash cat sed seq sleep nohup mkdir dirname head tr; do ln -s "$(command -v "$t")" "$tools/$t"; done
# Every stand-in writes its name and arguments (one per line) to the log; curl also what it read on standard input.
stub() {
  cat > "$stubs/$1" <<EOF
#!$(command -v bash)
{ echo "== $1"; printf '%s\n' "\$@"; } >> "$log/argv"
$2
EOF
  chmod +x "$stubs/$1"
}
stub curl 'cat >> "'"$log"'/stdin"; case "${*: -1}" in */api/ui/ticket) echo "{\"expiresInSecs\":30,\"ticket\":\"'"$TICKET"'\"}";; */api/voice/listen-marker) echo "{\"marker\":\"ab12\"}";; esac'
for p in brave-browser firefox xdg-open update-desktop-database kquitapp6 gsettings kagentd; do stub "$p" ""; done
PATH_STUBS="$stubs:$tools"

# A listener on the test port, so the overlay script sees "the daemon runs" and starts none.
python3 -c 'import socket, sys, time
s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); s.bind(("127.0.0.1", int(sys.argv[1]))); s.listen(8)
time.sleep(60)' "$PORT" &
listener=$!
for _ in $(seq 50); do (exec 3<>"/dev/tcp/127.0.0.1/$PORT") 2>/dev/null && break; sleep 0.1; done

home="$work/home"; kh="$work/kagent-home"
mkdir -p "$home/.local/share/applications" "$kh/config"
printf '%s' "$TOKEN" > "$kh/config/token"
# An installation made by the old script: the menu entry opened the page with the token in xdg-open's arguments.
cat > "$home/.local/share/applications/kagent.desktop" <<'DESK'
[Desktop Entry]
Type=Application
Name=KAgent
Exec=sh -c 'xdg-open "http://127.0.0.1:7878/#token=\$(cat \$HOME/.config/kagent/token)"'
DESK

# ---- desktop-integrate.sh on KDE, twice
run_integrate() { env -i HOME="$home" PATH="$PATH_STUBS" XDG_CURRENT_DESKTOP="$1" bash "$repo/scripts/desktop-integrate.sh" > "$log/integrate.out" 2>&1; }
run_integrate KDE
apps="$home/.local/share/applications"
check "KDE: the menu entry runs kagent-open.sh" 'grep -qx "Exec=$repo/scripts/kagent-open.sh" "$apps/kagent.desktop"'
check "KDE: the older entry with the token is replaced" '! grep -rq "token" "$apps" "$home/.local/share/krunner"'
check "KDE: the KRunner plugin is installed" '[ -f "$home/.local/share/krunner/dbusplugins/kagent.desktop" ]'
check "KDE: KRunner is asked to reload (a stand-in)" 'grep -qx "== kquitapp6" "$log/argv"'
first="$(cat "$apps"/*.desktop "$home/.local/share/krunner/dbusplugins/kagent.desktop")"
run_integrate KDE
check "KDE: a second run changes nothing (idempotent)" '[ "$first" = "$(cat "$apps"/*.desktop "$home/.local/share/krunner/dbusplugins/kagent.desktop")" ]'
check "KDE: only the two menu entries" '[ "$(ls "$apps" | tr "\n" " ")" = "kagent-talk.desktop kagent.desktop " ]'
home2="$work/home2"; mkdir -p "$home2"
env -i HOME="$home2" PATH="$PATH_STUBS" XDG_CURRENT_DESKTOP=XFCE bash "$repo/scripts/desktop-integrate.sh" > "$log/integrate2.out" 2>&1
check "another desktop: the menu entries, no KRunner plugin" '[ -f "$home2/.local/share/applications/kagent.desktop" ] && [ ! -d "$home2/.local/share/krunner" ]'

# ---- kagent-overlay.sh --talk
: > "$log/argv"; : > "$log/stdin"
env -i HOME="$home" PATH="$PATH_STUBS" KAGENT_HOME="$kh" KAGENT_PORT="$PORT" bash "$repo/scripts/kagent-overlay.sh" --talk > "$log/overlay.out" 2>&1
check "overlay: no argument of any program holds the token" '! grep -q "$TOKEN" "$log/argv"'
check "overlay: the bearer header went to curl on standard input, twice" '[ "$(grep -c "^Authorization: Bearer $TOKEN\$" "$log/stdin")" = 2 ] && grep -qx -- "-H" "$log/argv" && grep -qx "@-" "$log/argv"'
check "overlay: the browser opens the window with the ticket and the marker" 'grep -qx -- "--app=http://127.0.0.1:$PORT/?overlay&listen=ab12#ticket=$TICKET" "$log/argv"'
check "overlay: no kagentd was started (the daemon runs)" '! grep -qx "== kagentd" "$log/argv"'

# ---- kagent-overlay.sh with no Chromium-family browser: Firefox
rm "$stubs/brave-browser"; : > "$log/argv"; : > "$log/stdin"
env -i HOME="$home" PATH="$PATH_STUBS" KAGENT_HOME="$kh" KAGENT_PORT="$PORT" bash "$repo/scripts/kagent-overlay.sh" > "$log/overlay2.out" 2>&1
check "overlay in Firefox: the ticket, no token" 'grep -qx "== firefox" "$log/argv" && grep -qx "http://127.0.0.1:$PORT/?overlay#ticket=$TICKET" "$log/argv" && ! grep -q "$TOKEN" "$log/argv"'

# ---- kagent-open.sh
: > "$log/argv"; : > "$log/stdin"
env -i HOME="$home" PATH="$PATH_STUBS" KAGENT_HOME="$kh" KAGENT_PORT="$PORT" bash "$repo/scripts/kagent-open.sh" > "$log/open.out" 2>&1
check "open: it asks the daemon to show its window, full" 'grep -qx "http://127.0.0.1:$PORT/api/ui/window" "$log/argv" && grep -qx "{\"mode\":\"full\"}" "$log/argv"'
check "open: the token is in no argument, the header on standard input" '! grep -q "$TOKEN" "$log/argv" && grep -qx "Authorization: Bearer $TOKEN" "$log/stdin"'
status=0
env -i HOME="$home" PATH="$PATH_STUBS" KAGENT_HOME="$kh" KAGENT_PORT="$CLOSED" bash "$repo/scripts/kagent-open.sh" > "$log/open2.out" 2>&1 || status=$?
check "open: with no daemon it says so and fails" '[ "$status" = 1 ] && grep -q "kagentd is not running" "$log/open2.out"'

total=$(grep -c '^check "' "$0")
echo "LAUNCHERS $([ "$fail" = 0 ] && echo OK || echo FAILED): $((total - fail))/$total checks"
[ "$fail" = 0 ]
