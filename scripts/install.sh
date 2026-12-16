#!/usr/bin/env bash
# Put an already built KAgent release into your home folder, so the service never runs from the build folder (docs/specs/install.md).
# No root, no download, no build, no package. Run it as yourself.
#
#   scripts/install.sh [--dry-run] [--restart] [--force] [--with-window] [--repo DIR]   install or update
#   scripts/install.sh --uninstall [--dry-run]                                         remove it again (config and data stay)
#
# Everything is checked first and changed second: after any failure, an interrupt (Ctrl+C) included, the state is exactly the one
# before. --dry-run prints every step as "would: ..." and changes nothing. A running service is switched only with --restart, and
# only when KAgent says it is idle (--force when it cannot be asked).
set -euo pipefail
umask 022

repo="$(cd "$(dirname "$0")/.." && pwd)"
dry=0; restart=0; force=0; uninstall=0; with_window=0
while [ $# -gt 0 ]; do
  case "$1" in
    --dry-run) dry=1 ;;
    --restart) restart=1 ;;
    --force) force=1 ;;
    --with-window) with_window=1 ;;
    --uninstall) uninstall=1 ;;
    --repo) shift; repo="$(cd "${1:?--repo needs a folder}" && pwd)" ;;
    -h|--help) sed -n 2,10p "$0"; exit 0 ;;
    *) echo "unknown option: $1 (see --help)" >&2; exit 2 ;;
  esac
  shift
done

say() { echo "$*"; }
die() { echo "refused: $*" >&2; exit 1; }
step() { local words="$1"; shift; if [ "$dry" = 1 ]; then say "would: $words"; else say "do: $words"; "$@"; fi; }

[ "$(id -u)" != 0 ] || die "run it as yourself: this script puts files in your home, never in the system"
[ -n "${HOME:-}" ] || die "HOME is not set"

root="${KAGENT_INSTALL_ROOT:-$HOME/.local/lib/kagent}"; root="${root%/}"
bindir="$HOME/.local/bin"
unitdir="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
unit="$unitdir/kagentd.service"
lockfile="${XDG_STATE_HOME:-$HOME/.local/state}/kagent-install.lock"
port="${KAGENT_PORT:-7878}"
wait_s="${KAGENT_INSTALL_WAIT:-20}"
cfg="${KAGENT_HOME:+$KAGENT_HOME/config}"; cfg="${cfg:-${XDG_CONFIG_HOME:-$HOME/.config}/kagent}"
marker="$root/.kagent-install"
state="$root/state"
txn=0; snap=0; created_release=0; made_original=0; made_lock=0; staged_tmp=""; bk=""; made_dirs=()

sctl() { systemctl --user "$@" 9>&-; }  # the lock (fd 9) is not handed on to what systemctl starts
running() { sctl is-active --quiet kagentd.service 2>/dev/null; }
enabled() { sctl is-enabled --quiet kagentd.service 2>/dev/null; }
ours() { [ -L "$1" ] && case "$(readlink "$1")" in "$root"/*) true ;; *) false ;; esac; }
value() { if [ -f "$state" ]; then sed -n "s/^$1=//p" "$state" | head -1; fi; }

# ------------------------------------------------------------------------------------------------------ guarded remove and move
# Every rm and mv of this script goes through these: a path inside the install folder, the unit folder, the links folder or the lock
# folder, with no "..", never the folder itself, never a folder.
allowed() {
  case "$1" in *"/../"*|*/..|*$'\n'*) return 1 ;; esac
  case "$1" in "$root"/?*|"$unitdir"/?*|"$bindir"/?*|"$(dirname "$lockfile")"/?*) return 0 ;; *) return 1 ;; esac
}
rmf() { local p; for p in "$@"; do allowed "$p" || die "internal: will not remove $p (outside the places of this install)"; if [ -d "$p" ] && [ ! -L "$p" ]; then die "internal: $p is a folder"; fi; rm -f -- "$p"; done; }
mvf() { allowed "$1" && allowed "$2" || die "internal: will not move $1 to $2"; mv -f -- "$1" "$2"; }
rmd() { allowed "$1" || die "internal: will not remove $1"; rmdir -- "$1"; }

# mkd DIR: make the folder and every missing parent, and remember which ones were new, so that a failure can take them away again.
mkd() {
  local d="$1" missing=()
  while [ ! -d "$d" ] && [ "$d" != / ]; do missing=("$d" "${missing[@]}"); d="$(dirname "$d")"; done
  if [ "${#missing[@]}" -gt 0 ]; then mkdir -p -- "${missing[${#missing[@]}-1]}"; made_dirs+=("${missing[@]}"); fi
}

validate_root() {
  case "$root" in /*) ;; *) die "KAGENT_INSTALL_ROOT must be an absolute folder, not $root" ;; esac
  [[ "$root" =~ ^/[A-Za-z0-9_./+-]+$ ]] || die "the install folder may hold only letters, digits and _ . / + - (a unit file cannot carry other characters safely): $root"
  case "$root" in *"/../"*|*"/./"*|*/..|*/.|*//*) die "the install folder has a . or .. or // part: $root" ;; esac
  [ "$(basename "$root")" = kagent ] || die "the install folder must be named kagent (KAGENT_INSTALL_ROOT=$root)"
  case "$HOME/" in "$root"/*) die "$root is your home folder or a parent of it" ;; esac
  [ ! -L "$root" ] || die "$root is a symlink"
  [ "$(realpath -m -- "$root")" = "$root" ] || die "$root goes through a symlink; name the real folder"
  if [ -e "$root" ]; then
    [ -d "$root" ] || die "$root is not a folder"
    if [ ! -f "$marker" ] && [ -n "$(ls -A "$root")" ]; then die "$root exists and is not an install of this script (no marker file $marker)"; fi
  fi
}

helper_note() {
  say ""
  say "The root helper (kagent-priv) is not installed by this script. If you want it or its update, run these yourself:"
  say "  git -C $repo status --porcelain crates/kagent-priv Cargo.lock    # must print nothing"
  say "  cargo build --release -p kagent-priv"
  say "  sudo install -o root -g root -m 0755 target/release/kagent-priv /usr/local/libexec/kagent-priv"
  if [ -x /usr/local/libexec/kagent-priv ]; then say "A helper is installed at /usr/local/libexec/kagent-priv."; else say "No helper is installed at /usr/local/libexec/kagent-priv."; fi
}

# ------------------------------------------------------------------------------------------------------ releases and their lists
rel_ok() { [[ "$1" =~ ^[0-9a-f]{12}$ ]]; }
# The list of a release: one line per file or folder ("F path" or "D path"), written when the release is made. It is the only thing
# that is removed of a release; a file that is not on it stays and is said.
remove_release() {
  local id="$1" d="$root/releases/$1" l="$root/manifest/$1.list" kind p left
  rel_ok "$id" || die "internal: $id is not a release name"
  if [ ! -f "$l" ]; then say "release $id has no list: $d is left for you to look at"; return 0; fi
  while read -r kind p; do
    case "$p" in ""|/*|*..*) die "internal: bad path in $l: $p" ;; esac
    if [ "$kind" = F ]; then rmf "$d/$p"; fi
  done < "$l"
  while read -r kind p; do
    if [ "$kind" = D ]; then if [ -d "$d/$p" ]; then rmd "$d/$p" 2>/dev/null || say "left in place (not made by this install): $d/$p"; fi; fi
  done < <(grep '^D ' "$l" | sort -r)
  if [ -d "$d" ]; then
    left="$(ls -A "$d")"
    if [ -z "$left" ]; then rmd "$d"; rmf "$l"; else say "left in place (not made by this install): $d"; fi
  else rmf "$l"; fi
}
tree_sum() { if [ -d "$1" ]; then (cd "$1" && find . -type f -print0 | sort -z | xargs -0 -r sha256sum) | sha256sum | cut -d' ' -f1; else echo none; fi; }
file_sum() { if [ -f "$1" ]; then sha256sum "$1" | cut -d' ' -f1; else echo none; fi; }
# One number for what a release holds: the programs, the web files, the skills, the agent skill (and the window program when given).
content_of() { { echo "kagentd $(file_sum "$1")"; echo "kagent $(file_sum "$2")"; echo "web $(tree_sum "$3")"; echo "skills $(tree_sum "$4")"; echo "skill $(file_sum "$5")"; echo "window $(file_sum "${6:-/nonexistent}")"; } | sha256sum | cut -d' ' -f1; }
make_list() { (cd "$1" && find . -mindepth 1 \( -type d -printf 'D %P\n' -o -printf 'F %P\n' \) | sort); }

# ------------------------------------------------------------------------------------------------------ the daemon, asked
token_header() { local t; t="$(tr -d '[:space:]' < "$cfg/token" 2>/dev/null)" || return 1; [ -n "$t" ] || return 1; printf 'Authorization: Bearer %s\n' "$t"; }
# The token goes to curl on standard input: it is on no command line and in no output.
ask() { token_header | curl -s --max-time 3 --connect-timeout 2 -H @- "http://127.0.0.1:$port$1" 2>/dev/null; }
holds_port() { # does process $1 listen on $port?
  local hex inodes i fd; hex="$(printf '%04X' "$port")"
  inodes="$(awk -v p=":$hex" '$2 ~ p"$" && $4 == "0A" { print $10 }' /proc/net/tcp /proc/net/tcp6 2>/dev/null)"
  for i in $inodes; do for fd in /proc/"$1"/fd/*; do if [ "$(readlink "$fd" 2>/dev/null)" = "socket:[$i]" ]; then return 0; fi; done; done
  return 1
}
# "answers" means: the process of the unit (MainPID) holds the port and the daemon reports the commit of this release.
answers() {
  local pid reply got
  pid="$(sctl show -p MainPID --value kagentd.service 2>/dev/null)" || return 1
  case "$pid" in ""|0|*[!0-9]*) return 1 ;; esac
  holds_port "$pid" || return 1
  reply="$(ask /api/state)" || return 1
  got="$(printf '%s' "$reply" | grep -o '"buildCommit":"[0-9a-f]*"' | head -1 | cut -d'"' -f4)"
  [ -n "$got" ] && [ "$got" = "$id" ]
}
wait_for_answer() { local i; for i in $(seq 1 "$wait_s"); do if answers; then return 0; fi; sleep 1; done; return 1; }
idle_check() { # refuse a switch while KAgent works; when it cannot be asked, --force
  local reply
  if reply="$(ask /api/state)" && [ -n "$reply" ] && printf '%s' "$reply" | grep -q '"running":'; then
    printf '%s' "$reply" | grep -o '"running":\[[^]]*\]' | head -1 | grep -q '"running":\[\]' || die "KAgent is busy: a turn is running. Switching restarts it. Try again when it is idle."
    printf '%s' "$reply" | grep -o '"pendingApprovals":\[[^]]*\]' | head -1 | grep -q '"pendingApprovals":\[\]' || die "KAgent is busy: an approval is open. Switching restarts it. Answer it, or try again when it is idle."
    say "KAgent says it is idle."
  elif [ "$force" = 1 ]; then
    say "KAgent could not be asked whether it is idle; --force was given, going on."
  else
    die "KAgent could not be asked whether it is idle (no token, no answer or no daemon on port $port). Look at it yourself, then run again with --force."
  fi
}

# ------------------------------------------------------------------------------------------------------ uninstall
if [ "$uninstall" = 1 ]; then
  validate_root
  [ -f "$marker" ] || { say "Nothing is installed in $root."; exit 0; }
  say "Uninstall (config and data stay: ~/.config/kagent, ~/.local/share/kagent, the agent token files)."
  if running; then say "kagentd is running: this stops it."; fi
  restore_unit() {
    if [ -f "$root/unit.original" ]; then cp -p -- "$root/unit.original" "$unit.new"; mvf "$unit.new" "$unit"; say "your original unit is back in $unit (the service is stopped; start it with systemctl --user start kagentd)"
    else rmf "$unit"; fi
  }
  stop_service() { sctl stop kagentd.service || say "the service could not be stopped (is it installed?)"; sctl disable kagentd.service || say "the service could not be disabled"; }
  step "stop and disable kagentd.service" stop_service
  step "put the unit back as it was before the first install ($unit)" restore_unit
  step "systemctl --user daemon-reload" sctl daemon-reload
  unlink_ours() { local l; for l in kagentd kagent; do if ours "$bindir/$l"; then rmf "$bindir/$l"; fi; done; }
  step "remove the links $bindir/kagentd and $bindir/kagent when they are links of this install" unlink_ours
  if [ -x "$repo/scripts/desktop-integrate.sh" ]; then step "remove the menu entries (desktop-integrate.sh --uninstall)" "$repo/scripts/desktop-integrate.sh" --uninstall; fi
  drop_releases() { local l; for l in "$root"/manifest/*.list; do if [ -f "$l" ]; then remove_release "$(basename "$l" .list)"; fi; done; }
  step "remove each release by its list" drop_releases
  drop_rest() {
    rmf "$state" "$root/unit.original" "$root/unit.none" "$marker" "$lockfile"
    if [ -d "$root/releases" ]; then rmd "$root/releases" 2>/dev/null || say "left in place: $root/releases"; fi
    if [ -d "$root/manifest" ]; then rmd "$root/manifest" 2>/dev/null || say "left in place: $root/manifest"; fi
    rmdir -- "$root" 2>/dev/null || say "left in place (not made by this install): $root"
  }
  step "remove the records of this install, and the folder when it is empty" drop_rest
  say "Left as it is: config, data, the token files."
  exit 0
fi

# ------------------------------------------------------------------------------------------------------ checks (nothing is changed)
validate_root
cd "$repo"
kd="$repo/target/release/kagentd"; kc="$repo/target/release/kagent"; web="$repo/web/dist"
[ -x "$kd" ] || die "$kd is missing: build it (cargo build --release -p kagentd) and run this again"
[ -x "$kc" ] || die "$kc is missing: build it (cargo build --release -p kagentd) and run this again"
[ -f "$web/index.html" ] || die "$web/index.html is missing: build the web files (pnpm build in web/) and run this again"
git -C "$repo" rev-parse --git-dir >/dev/null 2>&1 || die "$repo is not a git checkout: the parts can only be matched to a commit there"
id="$(git -C "$repo" rev-parse --short=12 HEAD)"
rel_ok "$id" || die "unexpected commit name $id"
# The commit and the dirty flag the programs and the web files name (build.rs, web/stamp.mjs) must be this checkout's HEAD, clean.
for prog in "$kd" "$kc"; do
  v="$("$prog" --version 2>&1)" || die "$prog does not run (--version failed)"
  case "$v" in *" commit $id clean"*) ;; *" commit "*" dirty"*) die "$prog was built from uncommitted changes ($v): commit, build again, then install (deploys go from version control)" ;; *" commit "*) die "$prog was built from another commit than $id ($v): build again" ;; *) die "$prog does not name its commit ($v): it is an old build, build again" ;; esac
done
[ -f "$web/build.json" ] || die "$web/build.json is missing: the web files were built without the stamp, build them again (pnpm build in web/)"
grep -q "\"commit\": *\"$id\"" "$web/build.json" || die "the web files were built from another commit than $id: build them again"
grep -q '"dirty": *false' "$web/build.json" || die "the web files were built from uncommitted changes: commit, build them again, then install"
# What is copied from the checkout itself must be exactly what is committed.
if [ -n "$(git -C "$repo" status --porcelain -- skills integrations/kagent-for-agents)" ]; then die "uncommitted changes in skills/ or integrations/kagent-for-agents/: commit them first"; fi
skill="$repo/integrations/kagent-for-agents/SKILL.md"
[ -d "$skill" ] && skill="$skill/SKILL.md"   # in this repository the skill folder is named SKILL.md
api="$(sed -n 's/.*pub const API_VERSION: u32 = \([0-9]*\);.*/\1/p' "$repo/crates/kagentd/src/agent_api/wrap.rs" 2>/dev/null | head -1)"
[ -n "$api" ] && [ -f "$skill" ] && grep -q "agent API version $api\b" "$skill" || die "the skill does not name agent API version ${api:-?}: the pieces were not made together"
window=""
if [ "$with_window" = 1 ]; then
  window="$repo/window/target/release/kagent-window"
  [ -x "$window" ] || die "--with-window: $window is missing"
  say "The window program has no stamp of its commit: it is copied as it is (--with-window)."
fi
# Nothing that is copied may be a link: a link could point out of the folder.
for d in "$web" "$repo/skills"; do
  if [ -d "$d" ] && [ -n "$(find "$d" -type l -print -quit)" ]; then die "$d holds a link ($(find "$d" -type l -print -quit)): a release holds no links"; fi
done
if [ -n "$(find "$web" "$repo/skills" -name '*
*' -print -quit 2>/dev/null)" ]; then die "a file name with a line break in web/dist or skills"; fi
rel="$root/releases/$id"
[[ "$rel" =~ ^/[A-Za-z0-9_./+-]+$ ]] || die "the release path has characters a unit file cannot carry safely: $rel"
content="$(content_of "$kd" "$kc" "$web" "$repo/skills" "$skill" "$window")"
# An existing release must be this build in every file, and hold nothing else.
reuse=0
if [ -e "$rel" ]; then
  [ -f "$rel/.kagent-release" ] && [ -f "$root/manifest/$id.list" ] || die "$rel exists and was not made by this script"
  [ "$(content_of "$rel/bin/kagentd" "$rel/bin/kagent" "$rel/web/dist" "$rel/skills" "$rel/integrations/kagent-for-agents/SKILL.md" "$([ -n "$window" ] && echo "$rel/bin/kagent-window")")" = "$content" ] || die "$rel exists with other contents than this build (a different build of the same commit): remove it with --uninstall, or build again"
  [ "$(make_list "$rel")" = "$(cat "$root/manifest/$id.list")" ] || die "$rel holds files that are not in its list: something changed it"
  reuse=1
fi
# The unit and the links: all checked before anything is written.
if [ -L "$unit" ]; then die "$unit is a symlink: the script will not write through it. Make it a plain file, then run again."; fi
if [ -f "$unit" ]; then
  [ "$(grep -c '^ExecStart=' "$unit")" = 1 ] || die "$unit does not have exactly one ExecStart= line: edit it by hand"
fi
if [ -d "$unit.d" ] && grep -qs '^\(ExecStart\|WorkingDirectory\)=' "$unit.d"/*.conf; then die "a drop-in in $unit.d sets ExecStart= or WorkingDirectory=: it would override the switch. Remove that line first."; fi
for l in kagentd kagent; do
  if [ -e "$bindir/$l" ] || [ -L "$bindir/$l" ]; then ours "$bindir/$l" || die "$bindir/$l exists and is not a link of this install: move it away yourself"; fi
done
was_running=0; if running; then was_running=1; fi
was_enabled=0; if enabled; then was_enabled=1; fi
prev="$(value current)"; if [ "$prev" = "$id" ]; then prev="$(value previous)"; fi
if [ "$was_running" = 1 ] && [ "$restart" = 1 ]; then idle_check; fi
say "Installing commit $id from $repo into $rel"

# ------------------------------------------------------------------------------------------------------ the plan
if [ "$dry" = 1 ]; then
  if [ "$reuse" = 1 ]; then say "would: keep the release $rel (it is this build)"; else say "would: copy the programs, the web files, the skills and the agent skill into $rel"; fi
  if [ "$was_running" = 1 ] && [ "$restart" != 1 ]; then
    say "would: stop here: kagentd is running, so nothing is switched without --restart"
  else
    say "would: save your unit once as $root/unit.original (or note that there was none)"
    say "would: write $unit (ExecStart=$rel/bin/kagentd serve)"
    say "would: link $bindir/kagentd and $bindir/kagent into $rel/bin"
    say "would: record the current release $id (previous: ${prev:-none})"
    say "would: systemctl --user daemon-reload"
    say "would: $( if [ "$was_running" = 1 ]; then echo restart; else echo 'enable and start'; fi ) kagentd.service, then wait up to ${wait_s}s for the process of the unit to hold port $port and report commit $id; if not, put everything back"
    say "would: menu entries through scripts/desktop-integrate.sh"
    say "would: remove releases other than the current and the previous (by their lists)"
  fi
  say "would: nothing else; this was a dry run"
  helper_note
  exit 0
fi

# ------------------------------------------------------------------------------------------------------ changes, in a transaction
mkd "$(dirname "$lockfile")"
if [ ! -e "$lockfile" ]; then made_lock=1; fi
exec 9>"$lockfile"
flock -n 9 || die "another install is running (lock $lockfile)"

cleanup_stage() { if [ -n "$staged_tmp" ] && [ -d "$staged_tmp" ]; then case "$staged_tmp" in "$root"/releases/.stage-????????????) rm -rf -- "$staged_tmp" ;; esac; fi; }
rollback() {
  set +e
  say "Something failed or was interrupted: putting everything back as it was."
  local name t i
  if [ "$snap" = 1 ]; then
    if [ -f "$bk/unit" ]; then cp -p -- "$bk/unit" "$unit"; else rm -f -- "$unit"; fi
    for name in kagentd kagent; do
      t="$(sed -n "s/^$name\t//p" "$bk/links")"
      if [ -n "$t" ] && [ "$t" != NONE ]; then ln -sfn -- "$t" "$bindir/$name"; elif ours "$bindir/$name"; then rm -f -- "$bindir/$name"; fi
    done
    if [ -f "$bk/state" ]; then cp -p -- "$bk/state" "$state"; else rm -f -- "$state"; fi
    sctl daemon-reload || say "daemon-reload failed"
    if [ "$was_running" = 1 ]; then sctl restart kagentd.service || say "the old service could not be restarted: look at systemctl --user status kagentd"
    else sctl stop kagentd.service || say "the new service could not be stopped"; fi
    if [ "$was_enabled" = 1 ]; then sctl enable kagentd.service || say "could not enable"; else sctl disable kagentd.service || say "could not disable"; fi
    if [ "$made_original" = 1 ]; then rm -f -- "$root/unit.original" "$root/unit.none"; fi
    rm -rf -- "$bk"
  fi
  rm -f -- "$root/manifest/$id.list.new"
  if [ "$created_release" = 1 ]; then remove_release "$id"; fi
  if [ "$made_lock" = 1 ]; then rm -f -- "$lockfile"; fi
  if [ ${#made_dirs[@]} -gt 0 ]; then
    if [[ " ${made_dirs[*]} " == *" $root "* ]]; then rm -f -- "$marker"; fi
    for ((i=${#made_dirs[@]}-1; i>=0; i--)); do rmdir -- "${made_dirs[i]}" 2>/dev/null; done
  fi
  say "Everything is as it was before this run."
}
on_exit() {
  local rc=$?
  trap - EXIT INT TERM HUP
  cleanup_stage
  if [ "$txn" = 1 ]; then
    txn=0
    journalctl --user -u kagentd -n 20 --no-pager 2>&1 | sed 's/^/  journal: /'
    rollback
  fi
  exit "$rc"
}
trap on_exit EXIT
trap 'exit 130' INT
trap 'exit 143' TERM HUP

txn=1
mkd "$root"; mkd "$root/releases"; mkd "$root/manifest"; mkd "$bindir"; mkd "$unitdir"
if [ ! -f "$marker" ]; then echo "kagent-install 1" > "$marker"; fi

# the release: made beside the running one, never over it
if [ "$reuse" = 1 ]; then
  say "$rel exists and is this build."
else
  say "do: copy the programs, the web files, the skills and the agent skill into $rel"
  staged_tmp="$root/releases/.stage-$id"
  rm -rf -- "$staged_tmp"
  mkdir -p "$staged_tmp/bin" "$staged_tmp/web" "$staged_tmp/integrations/kagent-for-agents"
  cp -p -- "$kd" "$staged_tmp/bin/kagentd"; cp -p -- "$kc" "$staged_tmp/bin/kagent"
  if [ -n "$window" ]; then cp -p -- "$window" "$staged_tmp/bin/kagent-window"; fi
  cp -rP -- "$web" "$staged_tmp/web/dist"
  if [ -d "$repo/skills" ]; then cp -rP -- "$repo/skills" "$staged_tmp/skills"; fi
  cp -p -- "$skill" "$staged_tmp/integrations/kagent-for-agents/SKILL.md"
  echo "kagent-release 1" > "$staged_tmp/.kagent-release"
  printf '{"commit":"%s","content":"%s","apiVersion":%s}\n' "$(git -C "$repo" rev-parse HEAD)" "$content" "$api" > "$staged_tmp/install.json"
  chmod -R go-w -- "$staged_tmp"
  make_list "$staged_tmp" > "$root/manifest/$id.list.new"
  mv -- "$staged_tmp" "$rel"; staged_tmp=""
  mv -- "$root/manifest/$id.list.new" "$root/manifest/$id.list"
  created_release=1
fi

if [ "$was_running" = 1 ] && [ "$restart" != 1 ]; then
  txn=0; created_release=0
  old="$(sed -n 's/^ExecStart=//p' "$unit" 2>/dev/null | head -1)"
  say ""
  say "kagentd is running (${old:-from an unknown place}). Switching it to $id restarts it, so nothing was switched."
  say "The release is in place. When KAgent is idle, switch with:"
  say "  $repo/scripts/install.sh --restart"
  helper_note
  exit 0
fi

bk="$root/.txn"
rm -rf -- "$bk"; mkdir -p "$bk"
if [ -f "$unit" ]; then cp -p -- "$unit" "$bk/unit"; fi
if [ -f "$state" ]; then cp -p -- "$state" "$bk/state"; fi
: > "$bk/links"
for name in kagentd kagent; do if ours "$bindir/$name"; then printf '%s\t%s\n' "$name" "$(readlink "$bindir/$name")" >> "$bk/links"; else printf '%s\tNONE\n' "$name" >> "$bk/links"; fi; done
snap=1
# Your own unit is saved once, the first time, and never replaced.
if [ ! -f "$root/unit.original" ] && [ ! -f "$root/unit.none" ]; then
  made_original=1
  if [ -f "$unit" ]; then cp -p -- "$unit" "$root/unit.original"; else : > "$root/unit.none"; fi
fi

write_unit() {
  local line out="$unit.new"
  if [ -f "$unit" ]; then
    : > "$out"
    while IFS= read -r line || [ -n "$line" ]; do
      case "$line" in
        ExecStart=*) printf 'ExecStart=%s/bin/kagentd serve\n' "$rel" >> "$out" ;;
        WorkingDirectory=*) printf 'WorkingDirectory=%s\n' "$rel" >> "$out" ;;
        *) printf '%s\n' "$line" >> "$out" ;;
      esac
    done < "$unit"
  else
    cat > "$out" <<UNIT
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
  fi
  mvf "$out" "$unit"
}
say "do: link $bindir/kagentd and $bindir/kagent into $rel/bin"
ln -sfn -- "$rel/bin/kagentd" "$bindir/kagentd"; ln -sfn -- "$rel/bin/kagent" "$bindir/kagent"
say "do: record the current release $id (previous: ${prev:-none})"
printf 'current=%s\nprevious=%s\n' "$id" "$prev" > "$state"
say "do: write $unit (ExecStart=$rel/bin/kagentd serve)"
write_unit
sctl daemon-reload
if [ "$was_running" = 1 ]; then say "do: restart kagentd.service"; sctl restart kagentd.service
else say "do: enable and start kagentd.service"; sctl enable kagentd.service; sctl start kagentd.service; fi
wait_for_answer || die "kagentd did not come up as commit $id (the process of the unit must hold port $port and report that commit) within ${wait_s}s"
say "kagentd answers on port $port as commit $id."
txn=0; snap=0
rm -rf -- "$bk"; bk=""

# ------------------------------------------------------------------------------------------------------ the rest (the install is done)
win_bin=/nonexistent/kagent-window; if [ -n "$window" ]; then win_bin="$rel/bin/kagent-window"; fi
if [ -x "$repo/scripts/desktop-integrate.sh" ]; then
  say "do: menu entries through scripts/desktop-integrate.sh"
  KAGENT_WINDOW_BIN="$win_bin" "$repo/scripts/desktop-integrate.sh" || say "the menu entries were not made (the install itself is done)"
fi
say "do: remove releases other than the current and the previous (by their lists)"
for l in "$root"/manifest/*.list; do
  [ -f "$l" ] || continue
  r="$(basename "$l" .list)"
  case "$r" in "$id"|"$prev") continue ;; esac
  if grep -q "/releases/$r/" "$unit" 2>/dev/null; then continue; fi
  remove_release "$r"
done
say ""
say "Installed commit $id. Open KAgent from the menu, or: $rel/bin/kagent status"
say "Commands: $bindir/kagentd and $bindir/kagent (is $bindir in your PATH?)."
helper_note
