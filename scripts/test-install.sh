#!/usr/bin/env bash
# scripts/install.sh against a temporary HOME, a fake git checkout with fake programs, and stand-ins for systemctl, journalctl, curl,
# id and update-desktop-database first on PATH (docs/specs/install.md section 7). The real home, the real systemd and the real service
# are never touched: one check proves it by listing the real places before and after. No network, no root.
set -euo pipefail
repo="$(cd "$(dirname "$0")/.." && pwd)"
real_home="$HOME"
work="$(mktemp -d "${TMPDIR:-/tmp}/kagent-install.XXXXXX")"
cleanup() { rm -rf "$work"; }
trap cleanup EXIT
fail=0; total=0
check() { total=$((total + 1)); if eval "$2"; then echo "PASS $1"; else echo "FAIL $1"; fail=$((fail + 1)); fi; }

# What the install could touch in the real home, listed before and after.
watch() { find "$real_home/.config/systemd" "$real_home/.local/bin" "$real_home/.local/lib" "$real_home/.local/share/applications" "$real_home/.config/kagent" "$real_home/.local/share/kagent" -xdev -printf '%p %T@ %s %l\n' 2>/dev/null | sort | sha256sum; }
before="$(watch)"

home="$work/home"; fake="$work/fakerepo"; stubs="$work/stubs"; log="$work/log"
mkdir -p "$home" "$stubs" "$log"
stub() { printf '#!/bin/bash\n%s\n' "$2" > "$stubs/$1"; chmod +x "$stubs/$1"; }
stub systemctl 'echo "systemctl $*" >> "'"$log"'/systemctl"
case "$*" in
  *is-active*) [ -f "'"$work"'/active" ] ;;
  *"restart"*|*"enable --now"*) touch "'"$work"'/active" ;;
  *"disable --now"*) rm -f "'"$work"'/active" ;;
esac'
stub journalctl 'echo "the daemon said: it could not start"'
stub curl 'if [ -f "'"$work"'/down" ]; then echo 000; else echo 200; fi'
stub id '[ "${1:-}" = -u ] && echo "${FAKE_UID:-1000}" || /usr/bin/id "$@"'
stub update-desktop-database ''
export HOME="$home" XDG_CONFIG_HOME="$home/.config" XDG_DATA_HOME="$home/.local/share" PATH="$stubs:$PATH"
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t
export KAGENT_INSTALL_WAIT=2 KAGENT_PORT=17999
unset KAGENT_INSTALL_ROOT KAGENT_HOME
root="$home/.local/lib/kagent"; unit="$home/.config/systemd/user/kagentd.service"; install="$repo/scripts/install.sh"
sysctl_log() { if [ -f "$log/systemctl" ]; then cat "$log/systemctl"; fi; }

# --- the fake checkout: committed sources, then the "build" (files made after the commit)
mkdir -p "$fake/crates/kagentd/src/agent_api" "$fake/web/src" "$fake/integrations/kagent-for-agents" "$fake/scripts" "$fake/skills/one"
echo 'pub const API_VERSION: u32 = 1;' > "$fake/crates/kagentd/src/agent_api/wrap.rs"
echo 'Requires: KAgent with agent API version 1' > "$fake/integrations/kagent-for-agents/SKILL.md"
echo '[workspace]' > "$fake/Cargo.toml"; echo '' > "$fake/Cargo.lock"; echo 'x' > "$fake/web/src/a.ts"; echo 'skill' > "$fake/skills/one/SKILL.md"
cat > "$fake/scripts/desktop-integrate.sh" <<'DI'
#!/bin/bash
echo "desktop-integrate $* window=${KAGENT_WINDOW_BIN:-}" >> "$LOGDIR/desktop"
DI
chmod +x "$fake/scripts/desktop-integrate.sh"; export LOGDIR="$log"
git -C "$fake" init -q; git -C "$fake" add -A; git -C "$fake" commit -q -m one
build() { # build NAME: fake programs whose output carries NAME
  mkdir -p "$fake/target/release" "$fake/web/dist"
  printf '#!/bin/bash\n[ "${1:-}" = --version ] && echo "kagentd 0.0.3 %s"\n' "$1" > "$fake/target/release/kagentd"
  printf '#!/bin/bash\necho "kagent %s"\n' "$1" > "$fake/target/release/kagent"
  chmod +x "$fake/target/release/kagentd" "$fake/target/release/kagent"; echo "<html>$1</html>" > "$fake/web/dist/index.html"
}
commit() { echo "$1" >> "$fake/crates/kagentd/src/agent_api/wrap.rs"; git -C "$fake" add -A; git -C "$fake" commit -q -m "$1"; }
run() { "$install" --repo "$fake" "$@" 2>&1; }
# attempt ARGS: run the install and keep its output and its exit status, whatever it is
attempt() { if out="$(run "$@")"; then rc=0; else rc=$?; fi; }
id1() { git -C "$fake" rev-parse --short=12 HEAD; }

# 1. refusals before anything is written
FAKE_UID=0 attempt
check "root is refused, nothing is made" '[ "$rc" = 1 ] && [[ "$out" == *"run it as yourself"* ]] && [ ! -e "$root" ] && [ ! -e "$unit" ]'
attempt
check "no build: refused with what to build" '[ "$rc" = 1 ] && [[ "$out" == *"is missing: build"* ]] && [ ! -e "$root" ]'
build one
echo '// edit' >> "$fake/crates/kagentd/src/agent_api/wrap.rs"
attempt
check "uncommitted sources: refused" '[ "$rc" = 1 ] && [[ "$out" == *"uncommitted changes"* ]] && [ ! -e "$root" ]'
git -C "$fake" checkout -q -- crates; build one
touch -d '2001-01-01' "$fake/target/release/kagentd"
attempt
check "a binary older than its sources: refused as stale" '[ "$rc" = 1 ] && [[ "$out" == *"stale"* ]] && [ ! -e "$root" ]'
build one; touch -d '2001-01-01' "$fake/web/dist/index.html"
attempt
check "web files older than their sources: refused as stale" '[ "$rc" = 1 ] && [[ "$out" == *"web/src"* && "$out" == *"stale"* ]] && [ ! -e "$root" ]'
build one; echo 'Requires: KAgent with agent API version 9' > "$fake/integrations/kagent-for-agents/SKILL.md"; git -C "$fake" commit -q -am skill; build one
attempt
check "a skill for another apiVersion than the daemon's: refused" '[ "$rc" = 1 ] && [[ "$out" == *"agent API version 1"* && "$out" == *"not made together"* ]] && [ ! -e "$root" ]'
echo 'Requires: KAgent with agent API version 1' > "$fake/integrations/kagent-for-agents/SKILL.md"; git -C "$fake" commit -q -am skill1; build one

# 2. a dry run shows each step and changes nothing
out="$(run --dry-run)"
check "dry run prints the steps" '[[ "$out" == *"would: copy the programs"* && "$out" == *"would: write"* && "$out" == *"would: link"* && "$out" == *"would: menu entries"* ]]'
check "dry run changed nothing and called no writing systemctl" '[ ! -e "$root" ] && [ ! -e "$unit" ] && [ ! -e "$home/.local/bin" ] && ! sysctl_log | grep -q "enable\|restart\|daemon-reload" && [ ! -e "$log/desktop" ]'

# 3. a fresh install
out="$(run)"; first="$(id1)"
check "a fresh install makes the release, the links, the unit and starts the service" '[ -x "$root/releases/$first/bin/kagentd" ] && [ -f "$root/releases/$first/web/dist/index.html" ] && [ -f "$root/releases/$first/skills/one/SKILL.md" ] && [ -f "$root/releases/$first/install.json" ] && [ "$(readlink "$home/.local/bin/kagentd")" = "$root/releases/$first/bin/kagentd" ] && [ -f "$unit" ] && sysctl_log | grep -q "enable --now kagentd.service"'
check "the unit never names the build folder" '! grep -q "target/" "$unit" && grep -q "^ExecStart=$root/releases/$first/bin/kagentd serve" "$unit" && grep -q "^MemoryMax=4G" "$unit"'
check "the menu entries went through the script of the repo, with the release's window or none (never target/)" 'grep -q "desktop-integrate  window=/nonexistent/kagent-window" "$log/desktop" && ! grep -q "target/" "$log/desktop"'
check "it said the root helper is only printed" '[[ "$out" == *"sudo install"* && "$out" == *"not installed by this script"* ]]'
check "the state names the current release" 'grep -q "^current=$first$" "$root/state"'
out="$(run)"
check "the same build again changes nothing and says so" '[[ "$out" == *"exists and matches"* ]]'

# 4. a running service is not switched without --restart
commit two; build two; second="$(id1)"; cp "$unit" "$work/unit.before"
out="$(run)"
check "running service: the release is staged, the unit and links are not touched, and it says so" '[[ "$out" == *"is running"* && "$out" == *"nothing was switched"* ]] && [ -d "$root/releases/$second" ] && cmp -s "$unit" "$work/unit.before" && [ "$(readlink "$home/.local/bin/kagentd")" = "$root/releases/$first/bin/kagentd" ]'
check "the old release is untouched" '[ -x "$root/releases/$first/bin/kagentd" ] && grep -q one "$root/releases/$first/web/dist/index.html"'
out="$(run --restart)"
check "with --restart it switches: unit, links, restart, the old release kept as previous" '[ "$(readlink "$home/.local/bin/kagentd")" = "$root/releases/$second/bin/kagentd" ] && grep -q "releases/$second/" "$unit" && sysctl_log | grep -q "restart kagentd.service" && [ -d "$root/releases/$first" ] && grep -q "^previous=$first$" "$root/state"'

# 5. the new release does not answer: everything goes back
commit three; build three; third="$(id1)"; cp "$unit" "$work/unit.good"; touch "$work/down"
attempt --restart
check "no answer: the old unit and links are put back, the failure and the journal are shown, exit 1" '[ "$rc" = 1 ] && [[ "$out" == *"putting the old release back"* && "$out" == *"the daemon said"* ]] && cmp -s "$unit" "$work/unit.good" && [ "$(readlink "$home/.local/bin/kagentd")" = "$root/releases/$second/bin/kagentd" ] && grep -q "^current=$second$" "$root/state"'
check "and the service was restarted with the old release" 'sysctl_log | tail -3 | grep -q "restart kagentd.service"'
rm -f "$work/down"
# 6. the same commit with other contents is never overwritten
build changed
attempt --restart
check "the same commit built differently: refused, the release is not overwritten" '[ "$rc" = 1 ] && [[ "$out" == *"other contents than this build"* ]]'
build three

# 7. a real file in the way of a link is not replaced
rm -f "$home/.local/bin/kagent"; echo mine > "$home/.local/bin/kagent"; commit four; build four
attempt --restart
check "a file of the owner's where a link goes: refused, not replaced" '[ "$rc" = 1 ] && [[ "$out" == *"is not a link of this install"* ]] && [ "$(cat "$home/.local/bin/kagent")" = mine ]'
rm -f "$home/.local/bin/kagent"; ln -s "$root/releases/$second/bin/kagent" "$home/.local/bin/kagent"

# 8. uninstall leaves config and data
mkdir -p "$home/.config/kagent" "$home/.local/share/kagent"; echo t > "$home/.config/kagent/token"; echo d > "$home/.local/share/kagent/data.json"
out="$(run --uninstall --dry-run)"
check "uninstall dry run shows the steps and removes nothing" '[[ "$out" == *"would: remove $root"* ]] && [ -d "$root" ] && [ -f "$unit" ]'
out="$(run --uninstall)"
check "uninstall stops the service (named), removes unit, links and the release folder" '[[ "$out" == *"this stops it"* ]] && [ ! -e "$unit" ] && [ ! -e "$root" ] && [ ! -L "$home/.local/bin/kagentd" ] && [ ! -L "$home/.local/bin/kagent" ] && grep -q "desktop-integrate --uninstall" "$log/desktop"'
check "uninstall leaves config and data" '[ "$(cat "$home/.config/kagent/token")" = t ] && [ "$(cat "$home/.local/share/kagent/data.json")" = d ]'

# 9. the skill of this repository matches the constant of the daemon
api="$(sed -n 's/.*pub const API_VERSION: u32 = \([0-9]*\);.*/\1/p' "$repo/crates/kagentd/src/agent_api/wrap.rs")"
skill="$repo/integrations/kagent-for-agents/SKILL.md"; [ -d "$skill" ] && skill="$skill/SKILL.md"
check "the real skill names the daemon's apiVersion ($api) and tells an agent what to do when it differs" 'grep -q "agent API version $api\b" "$skill" && grep -q "may not fit" "$skill"'

# 10. nothing outside the temporary folder
after="$(watch)"
check "nothing of the real home was touched (systemd user folder, ~/.local/bin, lib, menu entries, kagent config and data)" '[ "$before" = "$after" ]'
check "no real systemctl was called: every call went to the stand-in" '[ -s "$log/systemctl" ]'
echo "$((total - fail))/$total checks"
[ "$fail" = 0 ]
