#!/usr/bin/env bash
# What is missing before the build and the first start (docs/specs/preflight.md). It only looks: no install, no write, no service, no
# daemon, no network, no sudo. Every tool is looked for on PATH, so the answer is the one the build itself would get.
#   scripts/preflight.sh [--repo DIR]
# Exit status: 0 nothing the build needs is missing, 1 something is, 2 an argument it does not know.
set -uo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
while [ $# -gt 0 ]; do
  case "$1" in
    --repo) [ $# -ge 2 ] || { echo "preflight: --repo needs a folder" >&2; exit 2; }; repo="$2"; shift 2 ;;
    -h|--help) sed -n '2,5p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "preflight: no argument '$1'; the usage is: scripts/preflight.sh [--repo DIR]" >&2; exit 2 ;;
  esac
done
[ -d "$repo" ] || { echo "preflight: $repo is not a folder" >&2; exit 2; }

missing=0
notes=0
ok() { printf '  ok       %s\n' "$1"; }
miss() { printf '  missing  %s\n' "$1"; missing=$((missing + 1)); }
note() { printf '  note     %s\n' "$1"; notes=$((notes + 1)); }
has() { command -v "$1" >/dev/null 2>&1; }
# Only a version number is taken from what a tool prints: its output is data and puts no other text into the report (section 4).
version_of() { "$@" 2>/dev/null </dev/null | head -n 1 | grep -oE '[0-9]+(\.[0-9]+)+' | head -n 1; }
at_least() { [ "$(printf '%s\n%s\n' "$2" "$1" | sort -V | head -n 1)" = "$2" ]; } # at_least HAVE WANT
first_of() { local t; for t in "$@"; do has "$t" && { echo "$t"; return 0; }; done; return 1; }

echo "KAgent preflight: what the build and the first start need. Nothing is changed."
echo
echo "To build"

if has systemctl; then ok "systemd (systemctl)"; else miss "systemctl: KAgent needs systemd; systems without it are not supported"; fi

# rust-version of the workspace, read from the file (never written here).
want_rust="$(sed -n 's/^rust-version *= *"\([0-9][0-9.]*\)".*/\1/p' "$repo/Cargo.toml" 2>/dev/null | head -n 1)"
rust_tool() { # rust_tool NAME: on PATH with a version that is new enough, or the line that says what to do
  local name="$1" v dir=""
  if has "$name"; then
    v="$(version_of "$name" --version)"
    if [ -z "$v" ]; then miss "$name is on PATH but did not tell its version (rustup with no toolchain? run: rustup default stable)"
    elif [ -n "$want_rust" ] && ! at_least "$v" "$want_rust"; then miss "$name $v is older than the $want_rust this checkout needs (run: rustup update stable)"
    elif [ -n "$want_rust" ]; then ok "$name $v (needs $want_rust or newer)"
    else ok "$name $v"; fi
    return
  fi
  if [ -x "${HOME:-/nonexistent}/.cargo/bin/$name" ]; then dir="$HOME/.cargo/bin"
  else
    local d
    for d in "${HOME:-/nonexistent}"/.rustup/toolchains/stable-*/bin "${HOME:-/nonexistent}"/.rustup/toolchains/*/bin; do
      [ -x "$d/$name" ] && { dir="$d"; break; }
    done
  fi
  if [ -n "$dir" ]; then miss "$name is installed in $dir but that folder is not on PATH (add it: export PATH=\"$dir:\$PATH\")"
  else miss "$name: the Rust toolchain builds the daemon (stable, through rustup)"; fi
}
rust_tool cargo
rust_tool rustc

if c="$(first_of cc gcc clang)"; then ok "a C compiler ($c)"; else miss "a C compiler (cc, gcc or clang): the bundled SQLite and the ring crate compile C during the build"; fi
for t in node pnpm; do
  if has "$t"; then v="$(version_of "$t" --version)"; ok "$t${v:+ $v}"; else miss "$t: builds the window (web/)"; fi
done

echo
echo "For the first start"

if has git; then ok "git"; else note "git was not found: the build carries no commit, and scripts/install.sh refuses such a build"; fi
if has python3; then ok "python3"; else note "python3 was not found: scripts/install.sh and the gate need it"; fi

if b="$(first_of brave-browser brave google-chrome chromium chromium-browser microsoft-edge)"; then ok "a Chromium-family browser ($b): the window opens as an app"
elif b="$(first_of firefox xdg-open)"; then note "no Chromium-family browser: the page opens in a normal window ($b)"
else note "no browser was found: open the link kagentd prints by hand"; fi

if p="$(first_of apt-get dnf dnf5 pacman)"; then ok "a package manager ($p)"; else note "no apt, dnf or pacman: the package tools have nothing to work with"; fi

# The list is matched from a here-string, not a pipe: grep -q leaves early, and pipefail would read that as a failure.
if has busctl && names="$(busctl --user --no-pager --no-legend list 2>/dev/null </dev/null)" && [ -n "$names" ]; then
  if grep -q '^org\.freedesktop\.secrets\( \|$\)' <<<"$names"; then ok "a keyring (Secret Service)"
  else note "no keyring answers on the session bus: keys of providers are kept in the desktop keyring (Secret Service), so one is needed before a cloud key is saved"; fi
else note "the keyring could not be asked (busctl gave no answer): keys of providers are kept in the desktop keyring (Secret Service)"; fi

if has pw-record && has pw-play; then ok "pw-record and pw-play (voice in the daemon)"; else note "pw-record and pw-play were not both found: voice in the daemon needs them; voice in the page does not"; fi

desktop="${XDG_CURRENT_DESKTOP:-}"
case "$(printf '%s' "$desktop" | tr '[:lower:]' '[:upper:]')" in
  *KDE*) ok "the desktop is KDE Plasma, the tested one" ;;
  *GNOME*) note "the desktop is GNOME: supported, with limits (on Wayland, window control needs the Window Calls extension)" ;;
  "") note "no desktop is named (XDG_CURRENT_DESKTOP is empty): diagnostics, changes, watchers and voice work, with fewer window features" ;;
  *) note "the desktop is not KDE or GNOME: diagnostics, changes, watchers and voice work, with fewer window features" ;;
esac

echo
echo "This checkout"
if [ ! -x "$repo/target/release/kagentd" ]; then echo "  not built yet. Next: cargo build --release -p kagentd -p kagent-priv"
elif [ ! -f "$repo/web/dist/index.html" ]; then echo "  the daemon is built, the window is not. Next: (cd web && pnpm install && pnpm build)"
else echo "  the daemon and the window are built. Next: ./target/release/kagentd"; fi

echo
plural() { [ "$1" = 1 ] && echo "$1 $2" || echo "$1 $2s"; }
if [ "$missing" = 0 ]; then echo "Nothing the build needs is missing ($(plural "$notes" note))."; exit 0; fi
echo "$missing missing, $(plural "$notes" note). The build will not work until what is missing is there."
exit 1
