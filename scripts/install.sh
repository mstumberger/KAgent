#!/usr/bin/env bash
# Put an already built KAgent release into your home folder, so the service never runs from the build folder (docs/specs/install.md).
# No root, no download, no build, no package. Run it as yourself.
#
#   scripts/install.sh [--dry-run] [--restart] [--repo DIR]   install or update
#   scripts/install.sh --uninstall [--dry-run]                remove it again (config and data stay)
#
# --dry-run prints every step as "would: ..." and changes nothing. A running service is never switched without --restart.
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
dry=0; restart=0; uninstall=0
while [ $# -gt 0 ]; do
  case "$1" in
    --dry-run) dry=1 ;;
    --restart) restart=1 ;;
    --uninstall) uninstall=1 ;;
    --repo) shift; repo="$(cd "${1:?--repo needs a folder}" && pwd)" ;;
    -h|--help) sed -n 2,9p "$0"; exit 0 ;;
    *) echo "unknown option: $1 (see --help)" >&2; exit 2 ;;
  esac
  shift
done

die() { echo "refused: $*" >&2; exit 1; }
say() { echo "$*"; }
# step "words" command...: the command runs, or with --dry-run only the words are shown.
step() { local words="$1"; shift; if [ "$dry" = 1 ]; then say "would: $words"; else say "do: $words"; "$@"; fi; }

[ "$(id -u)" != 0 ] || die "run it as yourself: this script puts files in your home, never in the system"
[ -n "${HOME:-}" ] || die "HOME is not set"

root="${KAGENT_INSTALL_ROOT:-$HOME/.local/lib/kagent}"
bindir="$HOME/.local/bin"
unitdir="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
unit="$unitdir/kagentd.service"
port="${KAGENT_PORT:-7878}"
wait_s="${KAGENT_INSTALL_WAIT:-20}"
state="$root/state"

sctl() { systemctl --user "$@"; }
running() { sctl is-active --quiet kagentd.service 2>/dev/null; }
ours() { [ -L "$1" ] && case "$(readlink "$1")" in "$root"/*) true ;; *) false ;; esac; }
answers() { local c; c="$(curl -s -o /dev/null -w '%{http_code}' "http://127.0.0.1:$port/" 2>/dev/null)" || c=000; [ "$c" != 000 ]; }
wait_for_answer() { local i; for i in $(seq 1 "$wait_s"); do answers && return 0; sleep 1; done; return 1; }
value() { if [ -f "$state" ]; then sed -n "s/^$1=//p" "$state" | head -1; fi; }

helper_note() {
  say ""
  say "The root helper (kagent-priv) is not installed by this script. If you want it or its update, run these yourself:"
  say "  git -C $repo status --porcelain crates/kagent-priv Cargo.lock    # must print nothing"
  say "  cargo build --release -p kagent-priv"
  say "  sudo install -o root -g root -m 0755 target/release/kagent-priv /usr/local/libexec/kagent-priv"
  if [ -x /usr/local/libexec/kagent-priv ]; then say "A helper is installed at /usr/local/libexec/kagent-priv."; else say "No helper is installed at /usr/local/libexec/kagent-priv."; fi
}

# ---------------------------------------------------------------------------------------------------------------- uninstall
if [ "$uninstall" = 1 ]; then
  say "Uninstall (config and data stay: ~/.config/kagent, ~/.local/share/kagent, the agent token files)."
  if running; then say "kagentd is running: this stops it."; fi
  stop_service() { sctl disable --now kagentd.service || say "the service could not be disabled (is it installed?)"; }
  step "stop and disable kagentd.service" stop_service
  step "remove $unit" rm -f "$unit"
  step "systemctl --user daemon-reload" sctl daemon-reload
  for l in kagentd kagent kagent-window; do
    if ours "$bindir/$l"; then step "remove the link $bindir/$l" rm -f "$bindir/$l"; fi
  done
  if [ -x "$repo/scripts/desktop-integrate.sh" ]; then step "remove the menu entries (desktop-integrate.sh --uninstall)" "$repo/scripts/desktop-integrate.sh" --uninstall; fi
  step "remove $root" rm -rf "$root"
  say "Left as it is: config, data, the token files."
  exit 0
fi

# ---------------------------------------------------------------------------------------------------------------- checks
cd "$repo"
kd="$repo/target/release/kagentd"; kc="$repo/target/release/kagent"; web="$repo/web/dist"
[ -x "$kd" ] || die "$kd is missing: build it (cargo build --release -p kagentd) and run this again"
[ -x "$kc" ] || die "$kc is missing: build it (cargo build --release -p kagentd) and run this again"
[ -f "$web/index.html" ] || die "$web/index.html is missing: build the web files (pnpm build in web/) and run this again"
"$kd" --version >/dev/null 2>&1 || die "$kd does not run"
git -C "$repo" rev-parse --git-dir >/dev/null 2>&1 || die "$repo is not a git checkout: the parts can only be matched to a commit there"
if [ -n "$(git -C "$repo" status --porcelain --untracked-files=no -- crates Cargo.toml Cargo.lock web/src web/package.json web/pnpm-lock.yaml)" ]; then
  die "uncommitted changes in what the build is made from (crates, Cargo.*, web/src): commit them, build again, then install (deploys go from version control)"
fi
newer() { [ "$(stat -c %Y "$1")" -ge "$2" ]; }
rust_ct="$(git -C "$repo" log -1 --format=%ct -- crates Cargo.toml Cargo.lock)"
web_ct="$(git -C "$repo" log -1 --format=%ct -- web/src web/package.json web/pnpm-lock.yaml)"
newer "$kd" "${rust_ct:-0}" || die "$kd is older than the last commit that changed crates/ (stale): build again"
newer "$kc" "${rust_ct:-0}" || die "$kc is older than the last commit that changed crates/ (stale): build again"
newer "$web/index.html" "${web_ct:-0}" || die "$web/index.html is older than the last commit that changed web/src (stale): build the web files again"
api="$(sed -n 's/.*pub const API_VERSION: u32 = \([0-9]*\);.*/\1/p' "$repo/crates/kagentd/src/agent_api/wrap.rs" 2>/dev/null | head -1)"
skill="$repo/integrations/kagent-for-agents/SKILL.md"
[ -d "$skill" ] && skill="$skill/SKILL.md"   # in this repository the skill folder is named SKILL.md
[ -n "$api" ] && [ -f "$skill" ] && grep -q "agent API version $api\b" "$skill" || die "the skill does not name agent API version ${api:-?}: the pieces were not made together"
id="$(git -C "$repo" rev-parse --short=12 HEAD)"
rel="$root/releases/$id"
say "Installing commit $id from $repo into $rel"

# ---------------------------------------------------------------------------------------------------------------- stage
hash_of() { sha256sum "$1" | cut -d' ' -f1; }
stage() {
  local tmp="$root/releases/.stage-$id"
  mkdir -p "$root/releases"
  rm -rf "$tmp"; mkdir -p "$tmp/bin" "$tmp/web" "$tmp/integrations/kagent-for-agents"
  cp -p "$kd" "$tmp/bin/kagentd"; cp -p "$kc" "$tmp/bin/kagent"
  [ -x "$repo/window/target/release/kagent-window" ] && cp -p "$repo/window/target/release/kagent-window" "$tmp/bin/kagent-window"
  cp -r "$web" "$tmp/web/dist"
  [ -d "$repo/skills" ] && cp -r "$repo/skills" "$tmp/skills"
  cp -p "$skill" "$tmp/integrations/kagent-for-agents/SKILL.md"
  printf '{"commit":"%s","kagentd":"%s","kagent":"%s","web":"%s","apiVersion":%s}\n' "$(git -C "$repo" rev-parse HEAD)" "$(hash_of "$tmp/bin/kagentd")" "$(hash_of "$tmp/bin/kagent")" "$(hash_of "$tmp/web/dist/index.html")" "$api" > "$tmp/install.json"
  mv "$tmp" "$rel"
}
if [ -d "$rel" ]; then
  # A release is never changed once it is made: the same commit must hold the same programs.
  grep -q "\"kagentd\":\"$(hash_of "$kd")\"" "$rel/install.json" 2>/dev/null || die "$rel exists with other contents than this build: a different build of the same commit; remove $rel yourself or build again"
  say "$rel exists and matches this build."
else
  step "copy the programs, the web files, the skills and the agent skill into $rel" stage
fi

# ---------------------------------------------------------------------------------------------------------------- running service
if running && [ "$restart" != 1 ]; then
  old="$(sed -n 's/^ExecStart=//p' "$unit" 2>/dev/null | head -1)"
  say ""
  say "kagentd is running (${old:-from an unknown place}). Switching it to $id restarts it, so nothing was switched."
  say "The release is in place. When KAgent is idle, switch with:"
  say "  $repo/scripts/install.sh --restart"
  helper_note
  exit 0
fi
if running; then say "kagentd is running: it is restarted by the switch (--restart was given)."; fi

# ---------------------------------------------------------------------------------------------------------------- the switch
unit_text() {
  cat <<UNIT
# Managed by kagentd (settings.startup.autostart). The ExecStart and WorkingDirectory lines follow the binary; the rest is yours.
[Unit]
Description=KAgent system agent daemon
After=graphical-session.target pipewire.service
PartOf=graphical-session.target

[Service]
WorkingDirectory=$rel
ExecStart=$rel/bin/kagentd serve
Restart=on-failure
RestartSec=3
MemoryHigh=1G
MemoryMax=4G
CPUWeight=80
TasksMax=4096

[Install]
WantedBy=graphical-session.target
UNIT
}
write_unit() {
  mkdir -p "$unitdir"
  if [ -f "$unit" ]; then
    cp -p "$unit" "$root/unit.previous"
    sed -e "s|^WorkingDirectory=.*|WorkingDirectory=$rel|" -e "s|^ExecStart=.*|ExecStart=$rel/bin/kagentd serve|" "$unit" > "$unit.new"
  else
    rm -f "$root/unit.previous"
    unit_text > "$unit.new"
  fi
  mv "$unit.new" "$unit"
}
link() { # link NAME TARGET: only a link that is ours, or none
  local l="$bindir/$1"
  if [ -e "$l" ] || [ -L "$l" ]; then ours "$l" || die "$l exists and is not a link of this install: move it away yourself"; fi
  ln -sfn "$2" "$l"
}
record() { printf 'current=%s\nprevious=%s\n' "$id" "${1:-}" > "$state"; }
prev="$(value current)"
[ "$prev" = "$id" ] && prev="$(value previous)"
if [ "$dry" = 0 ]; then mkdir -p "$root" "$bindir"; fi
had_unit=0; [ -f "$unit" ] && had_unit=1
step "write $unit (ExecStart=$rel/bin/kagentd serve; the old unit is kept as $root/unit.previous)" write_unit
links() { link kagentd "$rel/bin/kagentd"; link kagent "$rel/bin/kagent"; }
step "link $bindir/kagentd and $bindir/kagent into $rel/bin" links
step "record the current release $id (previous: ${prev:-none})" record "$prev"
step "systemctl --user daemon-reload" sctl daemon-reload

rollback() {
  say "kagentd did not answer on port $port within ${wait_s}s: putting the old release back."
  if [ -f "$root/unit.previous" ]; then cp -p "$root/unit.previous" "$unit"; elif [ "$had_unit" = 0 ]; then rm -f "$unit"; fi
  if [ -n "$prev" ] && [ -d "$root/releases/$prev" ]; then
    ln -sfn "$root/releases/$prev/bin/kagentd" "$bindir/kagentd"; ln -sfn "$root/releases/$prev/bin/kagent" "$bindir/kagent"
    printf 'current=%s\nprevious=\n' "$prev" > "$state"
  fi
  sctl daemon-reload || say "daemon-reload failed"
  if [ "$had_unit" = 1 ]; then sctl restart kagentd.service || say "the old release could not be restarted: look at systemctl --user status kagentd"; else sctl disable --now kagentd.service || say "the service could not be disabled"; fi
  say "Old release restored. The new release stays in $rel for a look. The daemon said:"
  journalctl --user -u kagentd -n 20 --no-pager 2>&1 || say "(no journal available)"
  exit 1
}
if [ "$dry" = 1 ]; then
  say "would: $( running && echo restart || echo 'enable and start' ) kagentd.service and wait up to ${wait_s}s for an answer on port $port; if none comes, put the old unit and links back"
else
  if running; then say "do: restart kagentd.service"; sctl restart kagentd.service; else say "do: enable and start kagentd.service"; sctl enable --now kagentd.service; fi
  wait_for_answer || rollback
  say "kagentd answers on port $port."
fi

# ---------------------------------------------------------------------------------------------------------------- the rest
window="$rel/bin/kagent-window"; [ -x "$window" ] || window=/nonexistent/kagent-window
if [ -x "$repo/scripts/desktop-integrate.sh" ]; then
  step "menu entries through scripts/desktop-integrate.sh (the window program, when there is one, is the release's copy)" env KAGENT_WINDOW_BIN="$window" "$repo/scripts/desktop-integrate.sh" || say "the menu entries were not made (the install itself is done)"
fi
prune() {
  local keep_a="$id" keep_b="$prev" d
  for d in "$root"/releases/*/; do
    d="${d%/}"; [ -d "$d" ] || continue
    case "$(basename "$d")" in "$keep_a"|"$keep_b") continue ;; esac
    grep -q "$d/" "$unit" 2>/dev/null && continue
    rm -rf "$d"
  done
}
step "remove releases other than the current and the previous" prune
say ""
say "Installed commit $id. Open KAgent from the menu, or: $rel/bin/kagent status"
say "Commands: $bindir/kagentd and $bindir/kagent (is $bindir in your PATH?)."
helper_note
