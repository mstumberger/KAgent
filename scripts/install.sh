#!/usr/bin/env bash
# Put an already built KAgent release into your home folder, so the service never runs from the build folder (docs/specs/install.md).
# No root, no download, no build, no package. Run it as yourself.
#
#   scripts/install.sh [--dry-run] [--restart] [--force] [--with-window] [--with-apk FILE] [--repo DIR]   install or update
#   scripts/install.sh --uninstall [--dry-run] [--force]                               remove it again (config and data stay)
#
# Everything is checked first and changed second. A switch is recorded on disk before it starts: a failure or an interrupt puts it
# back at once, and a run that was killed is put back (or finished) by the next run. --dry-run prints every step as "would: ..." and
# changes nothing. A running service is switched only with --restart, and only when KAgent says it is idle (--force when it cannot be asked).
set -euo pipefail
umask 022

repo="$(cd "$(dirname "$0")/.." && pwd)"
dry=0; restart=0; force=0; uninstall=0; with_window=0; apk=""
while [ $# -gt 0 ]; do
  case "$1" in
    --dry-run) dry=1 ;;
    --restart) restart=1 ;;
    --force) force=1 ;;
    --with-window) with_window=1 ;;
    --with-apk) shift; apk="$(realpath -ms -- "${1:?--with-apk needs a file}")" ;;
    --uninstall) uninstall=1 ;;
    --repo) shift; repo="$(cd "${1:?--repo needs a folder}" && pwd)" ;;
    -h|--help) sed -n 2,11p "$0"; exit 0 ;;
    *) echo "unknown option: $1 (see --help)" >&2; exit 2 ;;
  esac
  shift
done
. "$(dirname "$0")/install-lib.sh"
. "$(dirname "$0")/install-units.sh"

[ "$(id -u)" != 0 ] || die "run it as yourself: this script puts files in your home, never in the system"
[ -n "${HOME:-}" ] || die "HOME is not set"

root="${KAGENT_INSTALL_ROOT:-$HOME/.local/lib/kagent}"; root="${root%/}"
bindir="$HOME/.local/bin"
unitdir="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"; unitdir="${unitdir%/}"
unit="$unitdir/kagentd.service"; gw_unit="$unitdir/kagent-gateway.service"
lockfile="${XDG_STATE_HOME:-$HOME/.local/state}/kagent-install.lock"
port="${KAGENT_PORT:-7878}"
wait_s="${KAGENT_INSTALL_WAIT:-20}"
cfg="${KAGENT_HOME:+$KAGENT_HOME/config}"; cfg="${cfg:-${XDG_CONFIG_HOME:-$HOME/.config}/kagent}"
marker="$root/.kagent-install"
state="$root/state"
id=""; rel=""; staged=""
txn=0; switching=0; created_release=0; made_list=0; made_marker=0; made_lock=0; made_dirs=()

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
take_lock() {
  mkd "$(dirname "$lockfile")"
  if [ ! -e "$lockfile" ]; then made_lock=1; fi
  exec 9>"$lockfile"
  flock -n 9 || { made_lock=0; die "another install is running (lock $lockfile)"; }
}
# What a killed run left: written-beside files, a copy, an unfinished record (nothing was changed after it), a finished record that was
# not yet removed, and a switch that was cut off (put back from its record before anything else happens).
recover() {
  local l s
  for l in $labels; do rmf "$(path_of "$l").kagent-new"; done
  rmf "$state.kagent-new" "$marker.kagent-new"
  for s in "$root"/manifest/*.kagent-new; do if [ -e "$s" ]; then rmf "$s"; fi; done
  for s in "$root"/releases/.stage-*; do if [ -d "$s" ]; then say "removing the copy of a cut-off run: $s"; rm_tree "$s"; fi; done
  for s in "$root"/releases/*; do
    l="$(basename "$s")"
    if rel_ok "$l" && [ -d "$s" ] && [ ! -L "$s" ] && [ ! -f "$root/manifest/$l.list" ] && [ -f "$s/.kagent-release" ] && ! in_use "$l"; then
      say "removing a release of a cut-off run that has no list: $s"; rm_tree "$s"
    fi
  done
  if [ -d "$root/.txn.new" ]; then say "removing the unfinished record of a cut-off run (nothing was changed after it was begun)"; drop_record "$root/.txn.new"; fi
  drop_record "$root/.txn-done"
  if [ -d "$root/.txn" ]; then
    record_ok "$root/.txn" || die "$root/.txn, the record of a cut-off run, is not whole: look at it yourself (nothing was changed)"
    say "A run was cut off in the middle of a switch: putting back what it changed (its record is $root/.txn)."
    if running; then
      if [ "$uninstall" = 0 ] && [ "$restart" != 1 ]; then die "kagentd is running and putting back the cut-off switch restarts it: run again with --restart when KAgent is idle"; fi
      idle_check "Putting back the cut-off switch restarts it."
    fi
    switching=1
    if ! put_back "$root/.txn"; then die "not everything of the cut-off run could be put back; its record stays in $root/.txn: run this again"; fi
    switching=0
    drop_record "$root/.txn"
  fi
}

# ------------------------------------------------------------------------------------------------------ uninstall
if [ "$uninstall" = 1 ]; then
  validate_root
  if [ ! -f "$marker" ]; then
    # A run killed before its marker leaves at most an empty install folder and the lock file: both go.
    if [ "$dry" = 0 ] && { [ -d "$root" ] || [ -e "$lockfile" ]; }; then
      take_lock
      if [ -d "$root" ] && [ -z "$(ls -A "$root")" ]; then rmdir -- "$root"; fi
      rmf "$lockfile"
    fi
    say "Nothing is installed in $root."; exit 0
  fi
  say "Uninstall (config and data stay: ~/.config/kagent, ~/.local/share/kagent, the agent token files)."
  if [ "$dry" = 1 ]; then
    if [ -d "$root/.txn" ]; then say "would: put back the switch of a cut-off run (its record $root/.txn)"; fi
    if [ -d "$root/original" ]; then
      say "would: stop kagentd.service and kagent-gateway.service, put back the unit, the links and the menu entries as they were before the first install ($root/original)"
      say "would: enable or disable and start or leave stopped kagentd.service, as it was then"
    else say "would: leave the unit, the links, the menu and the service alone (this script never switched them)"; fi
    say "would: remove each release by its list"
    say "would: remove the records of this install, and the folder when it is empty"
    exit 0
  fi
  trap 'exit 130' INT; trap 'exit 143' TERM HUP
  take_lock
  # Before anything: the owner's program that the saved unit starts must still be there, or it is put back without a start.
  nostart=0
  if [ -f "$root/original/unit.file" ]; then
    prog="$(program_of "$root/original/unit.file")"
    if [ -n "$prog" ] && [ ! -x "$prog" ]; then say "Your original unit starts $prog, which no longer exists: the unit is put back, but the service is neither started nor enabled."; nostart=1; fi
  fi
  # The service is asked only when uninstall will touch it: a switch to put back, or the record of the owner's service.
  if running && { [ -d "$root/original" ] || [ -d "$root/.txn" ]; }; then idle_check "Uninstall stops it."; fi
  recover
  if [ -d "$root/original" ]; then
    record_ok "$root/original" || die "$root/original, the record of your service before the first install, is not whole: look at it yourself"
    if running; then say "kagentd is running: this stops it."; fi
    put_back "$root/original" "$nostart" || die "not everything could be put back; run --uninstall again (the record $root/original stays)"
    point "the record of the owner's service is done"
    mvdir "$root/original" "$root/original.gone"
    if [ "$nostart" = 1 ]; then say "Your unit, the links and the menu entries are as they were before the first install; the service is stopped and disabled, as said above."; else say "Your unit, the links, the menu entries and the service are as they were before the first install."; fi
  elif [ ! -d "$root/original.gone" ]; then
    say "This script never switched your service: the unit, the links, the menu and the service are left as they are."
  fi
  for l in "$root"/manifest/*.list; do if [ -f "$l" ]; then point "remove release $(basename "$l" .list)"; remove_release "$(basename "$l" .list)"; fi; done
  point "remove the records"
  drop_record "$root/original.gone"
  drop_wrote
  rmf "$state"
  for d in "$root/releases" "$root/manifest"; do if [ -d "$d" ]; then rmd "$d" 2>/dev/null || say "left in place: $d"; fi; done
  if [ -z "$(ls -A "$root" | grep -vx '.kagent-install')" ]; then rmf "$marker"; rmdir -- "$root"; else say "left in place (not made by this install): $root"; fi
  rmf "$lockfile"
  say "Left as it is: config, data, the token files. Of remote access: $cfg/gateway/, gateway-key.json and remote-devices.json stay too."
  say "While KAgent runs, Settings -> Remote access -> Revoke the Gateway key makes that key worthless."
  exit 0
fi

# ------------------------------------------------------------------------------------------------------ checks (nothing is changed)
validate_root
cd "$repo"
kd="$repo/target/release/kagentd"; kc="$repo/target/release/kagent"; kg="$repo/target/release/kagent-gateway"; web="$repo/web/dist"
[ -x "$kd" ] || die "$kd is missing: build it (cargo build --release -p kagentd) and run this again"
[ -x "$kc" ] || die "$kc is missing: build it (cargo build --release -p kagentd) and run this again"
[ -x "$kg" ] || die "$kg is missing: build it (cargo build --release -p kagent-gateway) and run this again"
[ -f "$web/index.html" ] || die "$web/index.html is missing: build the web files (pnpm build in web/) and run this again"
command -v python3 >/dev/null 2>&1 || die "python3 is needed: it reads KAgent's answers"
git -C "$repo" rev-parse --git-dir >/dev/null 2>&1 || die "$repo is not a git checkout: the parts can only be matched to a commit there"
id="$(git -C "$repo" rev-parse --short=12 HEAD)"
rel_ok "$id" || die "unexpected commit name $id"
# The commit and the dirty flag the programs and the web files name (build.rs, web/stamp.mjs) must be this checkout's HEAD, clean.
version_ok() {
  local v; v="$("$1" --version 2>&1)" || die "$1 does not run (--version failed)"
  case "$v" in *" commit $id clean"*) ;; *" commit "*" dirty"*) die "$1 was built from uncommitted changes ($v): commit, build again, then install (deploys go from version control)" ;; *" commit "*) die "$1 was built from another commit than $id ($v): build again" ;; *) die "$1 does not name its commit ($v): it is an old build, build again" ;; esac
}
version_ok "$kd"; version_ok "$kc"; version_ok "$kg"
[ -f "$web/build.json" ] || die "$web/build.json is missing: the web files were built without the stamp, build them again (pnpm build in web/)"
grep -q "\"commit\": *\"$id\"" "$web/build.json" || die "the web files were built from another commit than $id: build them again"
grep -q '"dirty": *false' "$web/build.json" || die "the web files were built from uncommitted changes: commit, build them again, then install"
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
sidecar=""
if [ -n "$apk" ]; then sidecar="${apk%.apk}.json"; apk_ok "$apk" "$sidecar" "$(git -C "$repo" rev-parse HEAD)"; fi
for d in "$web" "$repo/skills"; do
  if [ -d "$d" ] && [ -n "$(find "$d" -type l -print -quit)" ]; then die "$d holds a link ($(find "$d" -type l -print -quit)): a release holds no links"; fi
done
if [ -n "$(find "$web" "$repo/skills" -name '*
*' -print -quit 2>/dev/null)" ]; then die "a file name with a line break in web/dist or skills"; fi
rel="$root/releases/$id"
[[ "$rel" =~ ^/[A-Za-z0-9_./+-]+$ ]] || die "the release path has characters a unit file cannot carry safely: $rel"
content="$(content_of "$kd" "$kc" "$web" "$repo/skills" "$skill" "$window" "$kg" "$apk" "$sidecar")"
check_links() {
  local l
  for l in kagentd kagent; do
    if [ -e "$bindir/$l" ] || [ -L "$bindir/$l" ]; then ours "$bindir/$l" || die "$bindir/$l exists and is not a link of this install: move it away yourself"; fi
  done
}
# An existing release must be this build in every file, and hold nothing that is not in its list.
check_release() {
  reuse=0
  if [ -e "$rel" ] && [ -f "$root/manifest/$id.list" ]; then
    [ -f "$rel/.kagent-release" ] || die "$rel exists and was not made by this script"
    if [ -n "$apk" ] && [ ! -f "$rel/apk/kagent.apk" ]; then die "$rel was installed without the app, and a release is not changed later: install the app together with the programs of the next commit"; fi
    [ "$(content_of "$rel/bin/kagentd" "$rel/bin/kagent" "$rel/web/dist" "$rel/skills" "$rel/integrations/kagent-for-agents/SKILL.md" "$([ -n "$window" ] && echo "$rel/bin/kagent-window")" "$rel/bin/kagent-gateway" "${apk:+$rel/apk/kagent.apk}" "${apk:+$rel/apk/kagent.json}")" = "$content" ] || die "$rel exists with other contents than this build (a different build of the same commit): remove it with --uninstall, or build again"
    [ "$(make_list "$rel")" = "$(cat "$root/manifest/$id.list")" ] || die "$rel holds files that are not in its list: something changed it"
    reuse=1
  elif [ -e "$rel" ] && [ ! -f "$rel/.kagent-release" ]; then die "$rel exists and was not made by this script"
  fi
}
check_unit; check_gateway_unit; check_links; check_paths; check_release
if [ -d "$root/original.gone" ]; then die "an uninstall was cut off: finish it first with $repo/scripts/install.sh --uninstall"; fi

# ------------------------------------------------------------------------------------------------------ the plan
if [ "$dry" = 1 ]; then
  was_running=0; if running; then was_running=1; fi
  if [ -d "$root/.txn" ]; then say "would: put back the switch of a cut-off run first (its record $root/.txn)"; fi
  if [ "$reuse" = 1 ]; then say "would: keep the release $rel (it is this build)"; else say "would: copy the programs, the web files, the skills and the agent skill into $rel, ask the copied programs for their commit, write its list, then move it into place"; fi
  if [ -n "$apk" ]; then say "would: offer the app $apk to the paired phones (in the release as apk/kagent.apk)"; fi
  if [ "$was_running" = 1 ] && [ "$restart" != 1 ]; then
    say "would: stop here: kagentd is running, so nothing is switched without --restart"
  else
    say "would: record the units, the links, the menu entries and the service in $root/.txn (and save your unit once as $root/original at the first good switch)"
    say "would: link $bindir/kagentd and $bindir/kagent into $rel/bin"
    say "would: write $unit (ExecStart=$exec_pre$rel/bin/kagentd$exec_rest)"
    say "would: write $gw_unit (the Gateway of remote access; it is never enabled or started here, and restarted only when it runs)"
    say "would: systemctl --user daemon-reload, then $( if [ "$was_running" = 1 ]; then echo restart; else echo 'enable and start'; fi ) kagentd.service, then wait up to ${wait_s}s for the process of the unit to hold port $port and report commit $id; if not, put everything back"
    say "would: menu entries through scripts/desktop-integrate.sh"
    say "would: remove releases other than the current and the previous (by their lists)"
  fi
  say "would: nothing else; this was a dry run"
  helper_note
  exit 0
fi

# ------------------------------------------------------------------------------------------------------ changes
on_exit() {
  local rc=$?
  trap - EXIT INT TERM HUP
  set +e
  if [ "$txn" = 1 ]; then
    txn=0
    if [ "$rc" != 0 ]; then say "Something failed or was interrupted: putting back what this run changed."; fi
    if [ -n "$staged" ] && [ -d "$staged" ]; then rm_tree "$staged"; fi
    if [ "$switching" = 1 ] && [ -d "$root/.txn" ]; then
      journalctl --user -u kagentd -n 20 --no-pager 2>&1 | sed 's/^/  journal: /'
      if put_back "$root/.txn"; then drop_record "$root/.txn"; else say "Not everything could be put back: the record stays in $root/.txn, and the next run of this script finishes it."; fi
    fi
    if [ "$made_list" = 1 ] && [ ! -e "$rel" ]; then rmf "$root/manifest/$id.list"; fi
    if [ "$created_release" = 1 ] && [ ! -d "$root/.txn" ]; then remove_release "$id"; fi
    for ((i=${#made_dirs[@]}-1; i>=0; i--)); do
      if [ "${made_dirs[i]}" = "$root" ] && [ "$made_marker" = 1 ] && [ -z "$(ls -A "$root" | grep -vx '.kagent-install')" ]; then rmf "$marker"; fi
      rmdir -- "${made_dirs[i]}" 2>/dev/null
    done
    if [ "$made_lock" = 1 ]; then rmf "$lockfile"; fi
    if [ ! -d "$root/.txn" ] && [ "$rc" != 0 ]; then say "Everything this run changed is as it was before."; fi
  fi
  exit "$rc"
}
trap on_exit EXIT
trap 'exit 130' INT
trap 'exit 143' TERM HUP
txn=1
take_lock
recover
# The checks again, on what the recovery left.
check_unit; check_gateway_unit; check_links; check_paths; check_release
was_running=0; if running; then was_running=1; fi
was_enabled=0; if enabled; then was_enabled=1; fi
gw_was_running=0; if gw_running; then gw_was_running=1; fi
gw_was_enabled=0; if gw_enabled; then gw_was_enabled=1; fi
prev="$(value current)"; if [ "$prev" = "$id" ]; then prev="$(value previous)"; fi
if [ "$was_running" = 1 ] && [ "$restart" = 1 ]; then idle_check "Switching restarts it."; fi
say "Installing commit $id from $repo into $rel"

# the marker first: a folder of this script is never left without it (an empty one is no install, and uninstall removes it)
point "make the install folder"
mkd "$root"
if [ ! -f "$marker" ]; then point "the marker"; put "$marker" < <(echo "kagent-install 1"); made_marker=1; fi
point "make the folders"
mkd "$root/releases"; mkd "$root/manifest"; mkd "$bindir"; mkd "$unitdir"

# the release: copied beside the running one, asked again, its list written, then moved into place by one rename
if [ "$reuse" = 1 ]; then
  say "$rel exists and is this build."
else
  say "do: copy the programs, the web files, the skills and the agent skill into $rel"
  point "copy"
  staged="$root/releases/.stage-$id"
  mkdir -p "$staged/bin" "$staged/web" "$staged/integrations/kagent-for-agents"
  cp -p -- "$kd" "$staged/bin/kagentd"; cp -p -- "$kc" "$staged/bin/kagent"; cp -p -- "$kg" "$staged/bin/kagent-gateway"
  if [ -n "$window" ]; then cp -p -- "$window" "$staged/bin/kagent-window"; fi
  if [ -n "$apk" ]; then mkdir -- "$staged/apk"; cp -- "$apk" "$staged/apk/kagent.apk"; cp -- "$sidecar" "$staged/apk/kagent.json"; fi
  cp -rP -- "$web" "$staged/web/dist"
  if [ -d "$repo/skills" ]; then cp -rP -- "$repo/skills" "$staged/skills"; fi
  cp -p -- "$skill" "$staged/integrations/kagent-for-agents/SKILL.md"
  echo "kagent-release 1" > "$staged/.kagent-release"
  printf '{"commit":"%s","content":"%s","apiVersion":%s}\n' "$(git -C "$repo" rev-parse HEAD)" "$content" "$api" > "$staged/install.json"
  chmod -R go-w -- "$staged"
  for prog in kagentd kagent kagent-gateway; do
    v="$("$staged/bin/$prog" --version 2>&1)" || die "the copy $staged/bin/$prog does not run"
    case "$v" in *" commit $id clean"*) ;; *) die "the copy $staged/bin/$prog names another build than the checkout ($v): nothing was switched" ;; esac
  done
  [ "$(content_of "$staged/bin/kagentd" "$staged/bin/kagent" "$staged/web/dist" "$staged/skills" "$staged/integrations/kagent-for-agents/SKILL.md" "$([ -n "$window" ] && echo "$staged/bin/kagent-window")" "$staged/bin/kagent-gateway" "${apk:+$staged/apk/kagent.apk}" "${apk:+$staged/apk/kagent.json}")" = "$content" ] || die "the copy differs from the build (a file changed while it was copied): run again"
  if [ -n "$apk" ]; then apk_ok "$staged/apk/kagent.apk" "$staged/apk/kagent.json" "$(git -C "$repo" rev-parse HEAD)"; fi
  point "the list"
  put "$root/manifest/$id.list" < <(make_list "$staged"); made_list=1
  point "move the release into place"
  mvdir "$staged" "$rel"; staged=""; created_release=1
fi

if [ "$was_running" = 1 ] && [ "$restart" != 1 ]; then
  txn=0
  old="$(sed -n 's/^ExecStart=//p' "$unit" 2>/dev/null | head -1)"
  say ""
  say "kagentd is running (${old:-from an unknown place}). Switching it to $id restarts it, so nothing was switched."
  say "The release is in place. When KAgent is idle, switch with:"
  say "  $repo/scripts/install.sh --restart"
  helper_note
  exit 0
fi

# the record of the switch: complete before the first change, by one rename
point "begin the record"
mkdir -p -- "$root/.txn.new"
snap_into "$root/.txn.new"
point "the record"
switching=1
mvdir "$root/.txn.new" "$root/.txn"

say "do: link $bindir/kagentd and $bindir/kagent into $rel/bin"
point "link kagentd"; note_link "$root/.txn" bin-kagentd "$rel/bin/kagentd"; ln_put "$rel/bin/kagentd" "$bindir/kagentd"
point "link kagent"; note_link "$root/.txn" bin-kagent "$rel/bin/kagent"; ln_put "$rel/bin/kagent" "$bindir/kagent"
say "do: record the current release $id (previous: ${prev:-none})"
point "the state"; put "$state" < <(printf 'current=%s\nprevious=%s\n' "$id" "$prev")
say "do: write $unit (ExecStart=$exec_pre$rel/bin/kagentd$exec_rest)"
point "the unit"; put "$root/.txn/unit.wrote-file" < <(unit_text); cp_put "$root/.txn/unit.wrote-file" "$unit"
if [ -e "$gw_unit" ]; then say "do: write $gw_unit (the Gateway of remote access: enabled or not, running or not, as it is)"; else say "do: write $gw_unit (the Gateway of remote access: neither enabled nor started)"; fi
point "the Gateway unit"; put "$root/.txn/gateway-unit.wrote-file" < <(gateway_unit_text); cp_put "$root/.txn/gateway-unit.wrote-file" "$gw_unit"
point "daemon-reload"; sctl daemon-reload
if [ "$was_running" = 1 ]; then say "do: restart kagentd.service"; point "restart"; sctl restart kagentd.service
else say "do: enable and start kagentd.service"; point "enable"; sctl enable kagentd.service; point "start"; sctl start kagentd.service; fi
wait_for_answer || die "kagentd did not come up as commit $id (the process of the unit must hold port $port and report that commit) within ${wait_s}s"
say "kagentd answers on port $port as commit $id."
if [ "$gw_was_running" = 1 ]; then say "do: restart kagent-gateway.service (it was running)"; point "restart the Gateway"; sctl restart kagent-gateway.service; fi
# the switch is done: the record becomes the saved original (the first time) or goes
point "commit"
save_wrote
if [ -d "$root/original" ]; then
  mvdir "$root/.txn" "$root/.txn-done"; switching=0; txn=0; created_release=0
  drop_record "$root/.txn-done"
else
  mvdir "$root/.txn" "$root/original"; switching=0; txn=0; created_release=0
  say "Your unit, links, menu entries and service as they were are saved in $root/original: --uninstall puts them back."
fi

# ------------------------------------------------------------------------------------------------------ the rest (the install is done)
win_bin=/nonexistent/kagent-window; if [ -n "$window" ]; then win_bin="$rel/bin/kagent-window"; fi
if [ -x "$repo/scripts/desktop-integrate.sh" ]; then
  say "do: menu entries through scripts/desktop-integrate.sh"
  point "menu entries"
  KAGENT_WINDOW_BIN="$win_bin" "$repo/scripts/desktop-integrate.sh" || say "the menu entries were not made (the install itself is done)"
  for l in app-kagent app-kagent-talk app-kagent-window icon-kagent runner-kagent bin-kagent-window; do note_now "$root/wrote" "$l"; done
fi
say "do: remove releases other than the current and the previous (by their lists)"
for l in "$root"/manifest/*.list; do
  [ -f "$l" ] || continue
  r="$(basename "$l" .list)"
  case "$r" in "$id"|"$prev") continue ;; esac
  point "remove release $r"
  remove_release "$r"
done
say ""
say "Installed commit $id. Open KAgent from the menu, or: $rel/bin/kagent status"
say "Commands: $bindir/kagentd and $bindir/kagent (is $bindir in your PATH?)."
say "The service, the commands and the menu entries no longer use $repo/target/release: it may be deleted (cargo clean) whenever you like."
say "Keep the checkout itself: the menu entries run its scripts/ and show its icons. --uninstall puts back your old unit; it starts again only"
say "if the program it names is still there (it is said, and left stopped, when it is not)."
if case "$(readlink -- "$bindir/kagent-window" 2>/dev/null)" in "$repo"/window/target/*) true ;; *) false ;; esac; then
  say "Note: $bindir/kagent-window links into $repo/window/target/release (made by desktop-integrate.sh earlier): keep that build, or install with --with-window."
fi
helper_note
