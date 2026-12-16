#!/usr/bin/env bash
# scripts/install.sh against a temporary HOME, a fake git checkout with fake programs, a fake daemon (a small python server on a test
# port that answers like /api/state), and stand-ins for systemctl, journalctl and id first on a PATH that holds NO real systemctl
# (docs/specs/install.md section 7). The real home, the real systemd and the real service are never touched: one check lists the real
# places before and after, one proves that the real systemctl was never reachable. No network beyond 127.0.0.1, no root.
set -euo pipefail
repo="$(cd "$(dirname "$0")/.." && pwd)"
real_home="$HOME"
work="$(mktemp -d "${TMPDIR:-/tmp}/kagent-install.XXXXXX")"
fail=0; total=0
cleanup() {
  if [ -f "$work/daemon.pid" ]; then if ! kill "$(cat "$work/daemon.pid")" 2>/dev/null; then echo "(the fake daemon had already stopped)"; fi; fi
  rm -rf "$work"
}
trap cleanup EXIT
check() { total=$((total + 1)); if eval "$2"; then echo "PASS $1"; else echo "FAIL $1"; echo "${out:-}" | head -8 | sed "s/^/    | /"; fail=$((fail + 1)); fi; }

# What the install could touch in the real home, listed before and after.
watch() { find "$real_home/.config/systemd" "$real_home/.config/autostart" "$real_home/.local/bin" "$real_home/.local/lib" "$real_home/.local/state" "$real_home/.local/share/applications" "$real_home/.local/share/icons" "$real_home/.config/kagent" "$real_home/.local/share/kagent" -xdev -printf '%p %T@ %s %l\n' 2>/dev/null | sort | sha256sum; }
before="$(watch)"

home="$work/home"; fake="$work/fakerepo"; stubs="$work/stubs"; tools="$work/tools"; log="$work/log"
mkdir -p "$home/.config/kagent" "$stubs" "$tools" "$log"
echo tok123 > "$home/.config/kagent/token"; chmod 600 "$home/.config/kagent/token"
# A PATH of the tools the script needs and the stand-ins: a real systemctl or journalctl cannot be found.
for t in bash sh cat cp mv rm rmdir mkdir ln readlink realpath dirname basename ls stat date seq sleep git curl flock chmod printf touch tee env python3 kill wc mktemp tail head sed grep awk find sort xargs sha256sum cut tr cmp diff uname tty true false; do
  p="$(command -v "$t" 2>/dev/null)" && ln -sf "$p" "$tools/$t"
done
cat > "$work/fakedaemon.py" <<'PY'
import http.server, re, sys, os
port, unit, tokfile, work = int(sys.argv[1]), sys.argv[2], sys.argv[3], sys.argv[4]
m = re.search(r"releases/([0-9a-f]{12})/", open(unit).read())
commit = m.group(1) if m else "oldoldoldold"
if m and os.path.exists(work + "/wrongcommit") and open(work + "/wrongcommit").read().strip() == m.group(1): commit = "ffffffffffff"
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        tok = open(tokfile).read().strip()
        if self.headers.get("Authorization") != "Bearer " + tok:
            self.send_response(401); self.end_headers(); return
        busy = os.path.exists(work + "/busy")
        body = '{"buildCommit":"%s","running":%s,"pendingApprovals":[],"version":"0.0.3"}' % (commit, '["s1"]' if busy else "[]")
        self.send_response(200); self.send_header("Content-Type", "application/json"); self.end_headers(); self.wfile.write(body.encode())
    def log_message(self, *a): pass
http.server.HTTPServer(("127.0.0.1", port), H).serve_forever()
PY
cat > "$stubs/systemctl" <<STUB
#!/bin/bash
w="$work"
echo "systemctl \$*" >> "$log/systemctl"
start_daemon() {
  if [ -f "\$w/daemon.pid" ]; then kill "\$(cat "\$w/daemon.pid")" 2>/dev/null; rm -f "\$w/daemon.pid"; fi
  if [ -f "\$w/down" ] && grep -q "releases/\$(cat "\$w/down")/" "$home/.config/systemd/user/kagentd.service"; then return 0; fi
  python3 "\$w/fakedaemon.py" "\$KAGENT_PORT" "$home/.config/systemd/user/kagentd.service" "$home/.config/kagent/token" "\$w" >/dev/null 2>&1 9>&- &
  echo \$! > "\$w/daemon.pid"
  for _ in \$(seq 1 50); do (exec 3<>/dev/tcp/127.0.0.1/\$KAGENT_PORT) 2>/dev/null && return 0; sleep 0.1; done
}
case " \$* " in
  *" is-active "*) [ -f "\$w/active" ] ;;
  *" is-enabled "*) [ -f "\$w/enabled" ] ;;
  *" show "*) if [ -f "\$w/mainpid_override" ]; then cat "\$w/mainpid_override"; elif [ -f "\$w/daemon.pid" ]; then cat "\$w/daemon.pid"; else echo 0; fi ;;
  *" restart "*|*" start "*)
    if [ -f "\$w/hang" ]; then touch "\$w/hanging"; sleep 2; fi
    touch "\$w/active"; start_daemon ;;
  *" enable "*) touch "\$w/enabled" ;;
  *" disable "*) rm -f "\$w/enabled" ;;
  *" stop "*) if [ -f "\$w/daemon.pid" ]; then kill "\$(cat "\$w/daemon.pid")" 2>/dev/null; rm -f "\$w/daemon.pid"; fi; rm -f "\$w/active" ;;
esac
STUB
chmod +x "$stubs/systemctl"
printf '#!/bin/bash\necho "the daemon said: it could not start"\n' > "$stubs/journalctl"; chmod +x "$stubs/journalctl"
printf '#!/bin/bash\n[ "${1:-}" = -u ] && echo "${FAKE_UID:-1000}" || /usr/bin/id "$@"\n' > "$stubs/id"; chmod +x "$stubs/id"
printf '#!/bin/bash\nexit 0\n' > "$stubs/update-desktop-database"; chmod +x "$stubs/update-desktop-database"
export HOME="$home" XDG_CONFIG_HOME="$home/.config" XDG_DATA_HOME="$home/.local/share" XDG_STATE_HOME="$home/.local/state" PATH="$stubs:$tools"
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t
export KAGENT_INSTALL_WAIT=2 KAGENT_PORT=17999
unset KAGENT_INSTALL_ROOT KAGENT_HOME
root="$home/.local/lib/kagent"; unit="$home/.config/systemd/user/kagentd.service"; install="${KAGENT_TEST_INSTALL:-$repo/scripts/install.sh}"
sysctl_log() { if [ -f "$log/systemctl" ]; then cat "$log/systemctl"; fi; }

# --- the fake checkout: committed sources, then the "build" (files made after the commit, naming the commit they were built from)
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
id1() { git -C "$fake" rev-parse --short=12 HEAD; }
build() { # build NAME [STATE]: fake programs whose --version names the HEAD commit and STATE (clean or dirty)
  local h st="${2:-clean}"; h="$(id1)"
  mkdir -p "$fake/target/release" "$fake/web/dist"
  printf '#!/bin/bash\n[ "${1:-}" = --version ] && echo "kagentd 0.0.3 commit %s %s %s"\n' "$h" "$st" "$1" > "$fake/target/release/kagentd"
  printf '#!/bin/bash\n[ "${1:-}" = --version ] && echo "kagent 0.0.3 commit %s %s %s"\n' "$h" "$st" "$1" > "$fake/target/release/kagent"
  chmod +x "$fake/target/release/kagentd" "$fake/target/release/kagent"; echo "<html>$1</html>" > "$fake/web/dist/index.html"
  printf '{"commit": "%s", "dirty": %s}\n' "$h" "$([ "$st" = clean ] && echo false || echo true)" > "$fake/web/dist/build.json"
}
commit() { echo "$1" >> "$fake/crates/kagentd/src/agent_api/wrap.rs"; git -C "$fake" add -A; git -C "$fake" commit -q -m "$1"; }
run() { "$install" --repo "$fake" "$@" 2>&1; }
# attempt ARGS: run the install and keep its output and its exit status, whatever it is
attempt() { if out="$(run "$@")"; then rc=0; else rc=$?; fi; }
state_of() { echo "unit=$(cat "$unit" 2>/dev/null | sha256sum) links=$(readlink "$home/.local/bin/kagentd" 2>/dev/null) $(readlink "$home/.local/bin/kagent" 2>/dev/null) state=$(cat "$root/state" 2>/dev/null) active=$([ -f "$work/active" ] && echo y || echo n)"; }

# 1. refusals before anything is written
FAKE_UID=0 attempt
check "root is refused, nothing is made" '[ "$rc" = 1 ] && [[ "$out" == *"run it as yourself"* ]] && [ ! -e "$root" ] && [ ! -e "$unit" ]'
attempt
check "no build: refused with what to build" '[ "$rc" = 1 ] && [[ "$out" == *"is missing: build"* ]] && [ ! -e "$root" ]'
build one dirty
attempt
check "a program built from uncommitted changes (its --version says so): refused" '[ "$rc" = 1 ] && [[ "$out" == *"uncommitted changes"* ]] && [ ! -e "$root" ]'
build one; commit moved
attempt
check "a program built from another commit than HEAD: refused, with no help of file times" '[ "$rc" = 1 ] && [[ "$out" == *"another commit"* ]] && [ ! -e "$root" ]'
build one; printf '#!/bin/bash\necho "kagentd 0.0.3"\n' > "$fake/target/release/kagentd"
attempt
check "a build that does not name its commit (an old build): refused" '[ "$rc" = 1 ] && [[ "$out" == *"does not name its commit"* ]] && [ ! -e "$root" ]'
build one; rm "$fake/web/dist/build.json"
attempt
check "web files without a stamp: refused" '[ "$rc" = 1 ] && [[ "$out" == *"build.json is missing"* ]] && [ ! -e "$root" ]'
build one; sed -i 's/"commit": "[0-9a-f]*"/"commit": "ffffffffffff"/' "$fake/web/dist/build.json"
attempt
check "web files built from another commit: refused" '[ "$rc" = 1 ] && [[ "$out" == *"web files were built from another commit"* ]] && [ ! -e "$root" ]'
build one; echo 'Requires: KAgent with agent API version 9' > "$fake/integrations/kagent-for-agents/SKILL.md"; git -C "$fake" commit -q -am skill; build one
attempt
check "a skill for another apiVersion than the daemon's: refused" '[ "$rc" = 1 ] && [[ "$out" == *"not made together"* ]] && [ ! -e "$root" ]'
echo 'Requires: KAgent with agent API version 1' > "$fake/integrations/kagent-for-agents/SKILL.md"; git -C "$fake" commit -q -am skill1; build one
echo 'changed' >> "$fake/skills/one/SKILL.md"
attempt
check "skills that differ from the commit: refused" '[ "$rc" = 1 ] && [[ "$out" == *"uncommitted changes in skills"* ]] && [ ! -e "$root" ]'
git -C "$fake" checkout -q -- skills
ln -s /etc/hostname "$fake/web/dist/leak"
attempt
check "a link inside the web files: refused" '[ "$rc" = 1 ] && [[ "$out" == *"holds a link"* ]] && [ ! -e "$root" ]'
rm "$fake/web/dist/leak"

# 2. a dry run shows each step and changes nothing
out="$(run --dry-run)"
check "dry run prints the steps" '[[ "$out" == *"would: copy the programs"* && "$out" == *"would: write"* && "$out" == *"would: link"* && "$out" == *"would: menu entries"* && "$out" == *"would: save your unit once"* ]]'
check "dry run changed nothing and called no writing systemctl" '[ ! -e "$root" ] && [ ! -e "$unit" ] && [ ! -e "$home/.local/bin" ] && [ ! -e "$home/.local/state" ] && ! sysctl_log | grep -q "enable kagentd\|restart\|daemon-reload\|start kagentd" && [ ! -e "$log/desktop" ]'

# 3. a fresh install
attempt; first="$(id1)"
check "a fresh install makes the release, the links, the unit, the marker and the lists, and the daemon is the new one" '[ "$rc" = 0 ] && [ -x "$root/releases/$first/bin/kagentd" ] && [ -f "$root/releases/$first/web/dist/index.html" ] && [ -f "$root/releases/$first/skills/one/SKILL.md" ] && [ -f "$root/releases/$first/install.json" ] && [ -f "$root/.kagent-install" ] && [ -f "$root/releases/$first/.kagent-release" ] && [ -f "$root/manifest/$first.list" ] && [ "$(readlink "$home/.local/bin/kagentd")" = "$root/releases/$first/bin/kagentd" ] && [ -f "$unit" ] && [ -f "$root/unit.none" ]'
check "the release is not writable by group or others" '[ -z "$(find "$root/releases/$first" -perm /022 -print -quit)" ]'
check "the unit never names the build folder and keeps the limits" '! grep -q "target/" "$unit" && grep -q "^ExecStart=$root/releases/$first/bin/kagentd serve" "$unit" && grep -q "^MemoryMax=4G" "$unit"'
check "the menu entries went through the script of the repo, with no window program (never target/)" 'grep -q "desktop-integrate  window=/nonexistent/kagent-window" "$log/desktop" && ! grep -q "target/" "$log/desktop"'
check "the token is in no output" '[[ "$out" != *tok123* ]]'
check "it said the root helper is only printed" '[[ "$out" == *"sudo install"* && "$out" == *"not installed by this script"* ]]'
attempt
check "the same build again changes nothing and says so" '[ "$rc" = 0 ] && [[ "$out" == *"is this build"* ]]'
echo stray > "$root/releases/$first/stray.txt"
attempt
check "a release with a file that is not in its list: refused" '[ "$rc" = 1 ] && [[ "$out" == *"not in its list"* ]]'
rm "$root/releases/$first/stray.txt"

# 4. a running service is not switched without --restart, and not while KAgent works
commit two; build two; second="$(id1)"; was="$(state_of)"
attempt
check "running service: the release is staged, nothing else is touched, and it says so" '[ "$rc" = 0 ] && [[ "$out" == *"nothing was switched"* ]] && [ -d "$root/releases/$second" ] && [ "$was" = "$(state_of)" ]'
touch "$work/busy"; attempt --restart
check "--restart while a turn runs: refused with a plain message, nothing changed" '[ "$rc" = 1 ] && [[ "$out" == *"KAgent is busy"* ]] && [ "$was" = "$(state_of)" ]'
rm "$work/busy"; mv "$home/.config/kagent/token" "$work/token.away"; attempt --restart
check "--restart when KAgent cannot be asked: refused, --force is named, nothing changed" '[ "$rc" = 1 ] && [[ "$out" == *"--force"* ]] && [ "$was" = "$(state_of)" ]'
mv "$work/token.away" "$home/.config/kagent/token"
attempt --restart
check "with --restart and idle it switches: unit, links, restart, the old release kept as previous" '[ "$rc" = 0 ] && [ "$(readlink "$home/.local/bin/kagentd")" = "$root/releases/$second/bin/kagentd" ] && grep -q "releases/$second/" "$unit" && sysctl_log | grep -q "restart kagentd.service" && [ -d "$root/releases/$first" ] && grep -q "^previous=$first$" "$root/state"'

# 5. the new release does not come up as it should: everything goes back, and the new release is gone
commit three; build three; third="$(id1)"; was="$(state_of)"; echo "$third" > "$work/down"
attempt --restart
check "no daemon: unit, links, state and the running service are as before, the failure and the journal are shown, exit 1" '[ "$rc" = 1 ] && [[ "$out" == *"did not come up"* && "$out" == *"the daemon said"* ]] && [ "$was" = "$(state_of)" ] && [ ! -e "$root/releases/$third" ] && [ ! -e "$root/manifest/$third.list" ]'
rm "$work/down"; echo "$third" > "$work/wrongcommit"
attempt --restart
check "a daemon that reports another commit: put back" '[ "$rc" = 1 ] && [ "$was" = "$(state_of)" ] && [ ! -e "$root/releases/$third" ]'
rm "$work/wrongcommit"; echo "$$" > "$work/mainpid_override"
attempt --restart
check "any answer on the port from a process that is not the unit's: not accepted, put back" '[ "$rc" = 1 ] && [ "$was" = "$(state_of)" ] && [ ! -e "$root/releases/$third" ]'
rm "$work/mainpid_override"
attempt --restart
check "a re-run after those failures succeeds" '[ "$rc" = 0 ] && [ "$(readlink "$home/.local/bin/kagentd")" = "$root/releases/$third/bin/kagentd" ]'

# 6. checks come before changes: a file of the owner's where a link goes leaves everything as it was, the unit too
commit four; build four; was="$(state_of)"; cp -p "$unit" "$work/unit.pre6"
rm -f "$home/.local/bin/kagent"; echo mine > "$home/.local/bin/kagent"
attempt --restart
check "a file of the owner's where a link goes: refused before anything, the unit and the links as before, the file kept" '[ "$rc" = 1 ] && [[ "$out" == *"is not a link of this install"* ]] && [ "$(cat "$home/.local/bin/kagent")" = mine ] && cmp -s "$unit" "$work/unit.pre6" && [ ! -e "$root/releases/$(id1)" ]'
rm -f "$home/.local/bin/kagent"; ln -s "$root/releases/$third/bin/kagent" "$home/.local/bin/kagent"

# 7. units that cannot be switched safely are refused before any change
cp -p "$unit" "$work/unit.keep"; was="$(state_of)"
mkdir -p "$unit.d"; printf '[Service]\nExecStart=/somewhere/else\n' > "$unit.d/x.conf"
attempt --restart
check "a drop-in that sets ExecStart: refused, nothing changed" '[ "$rc" = 1 ] && [[ "$out" == *"drop-in"* ]] && [ "$was" = "$(state_of)" ]'
printf '[Service]\nMemoryMax=3G\n' > "$unit.d/x.conf"
attempt --restart
check "a drop-in with limits only is fine" '[ "$rc" = 0 ] && [ "$(readlink "$home/.local/bin/kagentd")" = "$root/releases/$(id1)/bin/kagentd" ]'
rm -rf "$unit.d"
commit five; build five; was="$(state_of)"; mv "$unit" "$work/real.service"; ln -s "$work/real.service" "$unit"
attempt --restart
check "a unit that is a symlink: refused, nothing changed" '[ "$rc" = 1 ] && [[ "$out" == *"is a symlink"* ]] && [ -L "$unit" ]'
rm "$unit"; mv "$work/real.service" "$unit"
KAGENT_INSTALL_ROOT="$home/.local/lib/my kagent" attempt --dry-run
check "an install folder with a space, & or %: refused" '[ "$rc" = 1 ] && [[ "$out" == *"may hold only"* ]]'
KAGENT_INSTALL_ROOT="$home/.local/lib/k&gent" attempt --dry-run
check "an install folder with &: refused" '[ "$rc" = 1 ] && [[ "$out" == *"may hold only"* ]]'

# 8. an interrupt in the middle, and two runs at once
was="$(state_of)"; touch "$work/hang"
"$install" --repo "$fake" --restart > "$work/int.out" 2>&1 &
pid=$!
for _ in $(seq 1 100); do [ -f "$work/hanging" ] && break; sleep 0.1; done
check "the second run at the same time is refused" '[[ "$(run --restart || echo "rc=$?")" == *"another install is running"* ]]'
rm -f "$work/hang"; kill -TERM "$pid"
if wait "$pid"; then irc=0; else irc=$?; fi
check "an interrupt in the middle of the switch: exit 143 and everything as before (unit, links, state, service, no new release)" '[ "$irc" = 143 ] && grep -q "putting everything back" "$work/int.out" && [ "$was" = "$(state_of)" ] && [ ! -e "$root/releases/$(id1)" ]'
rm -f "$work/hanging"
attempt --restart
check "and a run after the interrupt works" '[ "$rc" = 0 ] && [ "$(readlink "$home/.local/bin/kagentd")" = "$root/releases/$(id1)/bin/kagentd" ]'

# 9. a first install over the owner's own service (it runs from a build folder): a failure restores all of it
"$stubs/systemctl" --user stop kagentd.service; rm -f "$work/active" "$work/enabled"
rm -rf "$root" "$home/.local/bin" "$home/.local/state" "$unit"
mkdir -p "$home/.config/systemd/user"
printf '# the owner unit\n[Service]\nWorkingDirectory=/old/target\nExecStart=/old/target/release/kagentd serve\nMemoryMax=2G\n' > "$unit"
touch "$work/active" "$work/enabled"; cp -p "$unit" "$work/unit.owner"
"$stubs/systemctl" --user restart kagentd.service
commit six; build six; was="$(state_of)"; echo "$(id1)" > "$work/down"
attempt --restart
check "first install over an old service that fails: unit, links, state, service and folders as before, no install folder left" '[ "$rc" = 1 ] && [ "$was" = "$(state_of)" ] && cmp -s "$unit" "$work/unit.owner" && [ ! -e "$root" ] && [ ! -e "$home/.local/bin" ] && [ ! -e "$home/.local/state/kagent-install.lock" ] && [ -f "$work/enabled" ]'
rm "$work/down"; attempt --restart
check "then the same install succeeds, keeps the limits of the owner's unit and saves the original once" '[ "$rc" = 0 ] && cmp -s "$root/unit.original" "$work/unit.owner" && grep -q "^MemoryMax=2G" "$unit" && grep -q "^# the owner unit" "$unit"'
commit seven; build seven; attempt --restart
check "a second install does not replace the saved original" '[ "$rc" = 0 ] && cmp -s "$root/unit.original" "$work/unit.owner" && grep -q "releases/$(id1)/" "$unit"'
commit eight; build eight; echo "$(id1)" > "$work/down"; attempt --restart; rm "$work/down"
check "a failed second install does not replace it either" '[ "$rc" = 1 ] && cmp -s "$root/unit.original" "$work/unit.owner"'

# 10. uninstall: only what the lists name, the owner's unit comes back, config and data stay
mkdir -p "$home/.config/kagent" "$home/.local/share/kagent"; echo d > "$home/.local/share/kagent/data.json"
out="$(run --uninstall --dry-run)"
check "uninstall dry run shows the steps and removes nothing" '[[ "$out" == *"would: remove each release by its list"* ]] && [ -d "$root" ] && [ -f "$unit" ]'
cur="$(sed -n 's/^current=//p' "$root/state")"; echo mine > "$root/releases/$cur/foreign.txt"
attempt --uninstall
check "uninstall stops the service (named), puts the owner's unit back, removes the links and what the lists name" '[ "$rc" = 0 ] && [[ "$out" == *"this stops it"* ]] && cmp -s "$unit" "$work/unit.owner" && [ ! -L "$home/.local/bin/kagentd" ] && [ ! -L "$home/.local/bin/kagent" ] && [ ! -e "$root/releases/$cur/bin" ]'
check "a file that no list names stays, and is said" '[ "$(cat "$root/releases/$cur/foreign.txt")" = mine ] && [[ "$out" == *"left in place"* ]]'
check "uninstall leaves config and data" '[ "$(cat "$home/.config/kagent/token")" = tok123 ] && [ "$(cat "$home/.local/share/kagent/data.json")" = d ]'
rm -rf "$root"

# 11. an install folder that is not one: refused for install and uninstall, and nothing in it is touched
mkdir -p "$home/.local/lib/other/kagent"; echo precious > "$home/.local/lib/other/kagent/file"
KAGENT_INSTALL_ROOT="$home/.local/lib/other/kagent" attempt --uninstall
check "uninstall of a folder that is not an install of this script (no marker): refused, nothing removed" '[ "$rc" = 1 ] && [[ "$out" == *"not an install of this script"* ]] && [ "$(cat "$home/.local/lib/other/kagent/file")" = precious ]'
KAGENT_INSTALL_ROOT="$home/.local/lib/other/kagent" attempt
check "install into a folder that is not one either: refused" '[ "$rc" = 1 ] && [[ "$out" == *"not an install of this script"* ]] && [ "$(cat "$home/.local/lib/other/kagent/file")" = precious ]'
echo precious > "$home/keep.txt"
for bad in "$home" "$home/" "$home/.local/lib" "$home/.local/lib/other" "/" "relative/kagent" "$home/.local/lib/kagent/.."; do
  KAGENT_INSTALL_ROOT="$bad" attempt --uninstall
  check "uninstall with KAGENT_INSTALL_ROOT=$bad: refused, and the home is intact" '[ "$rc" = 1 ] && [[ "$out" == *"refused"* ]] && [ "$(cat "$home/keep.txt")" = precious ] && [ -f "$home/.local/lib/other/kagent/file" ] && [ -f "$home/.config/kagent/token" ]'
done
ln -s "$home/.local/lib/other" "$home/.local/lib/kagent"
attempt --uninstall
check "a symlink as the install folder: refused" '[ "$rc" = 1 ] && [[ "$out" == *"is a symlink"* ]] && [ -f "$home/.local/lib/other/kagent/file" ]'
rm "$home/.local/lib/kagent"

# 12. the skill of this repository matches the constant of the daemon
api="$(sed -n 's/.*pub const API_VERSION: u32 = \([0-9]*\);.*/\1/p' "$repo/crates/kagentd/src/agent_api/wrap.rs")"
skill="$repo/integrations/kagent-for-agents/SKILL.md"; if [ -d "$skill" ]; then skill="$skill/SKILL.md"; fi
check "the real skill names the daemon's apiVersion ($api) and tells an agent what to do when it differs" 'grep -q "agent API version $api\b" "$skill" && grep -q "may not fit" "$skill"'

# 13. nothing outside the temporary folder
after="$(watch)"
check "nothing of the real home was touched (systemd user, autostart, ~/.local bin lib state icons applications, kagent config and data)" '[ "$before" = "$after" ]'
check "the real systemctl was never reachable (PATH holds only stand-ins and plain tools) and every call went to the stand-in" '[ -z "$(PATH="$stubs:$tools" command -v loginctl)" ] && [ "$(command -v systemctl)" = "$stubs/systemctl" ] && [ -s "$log/systemctl" ] && ! grep -q "/usr/bin/systemctl\|/bin/systemctl" "$install"'
echo "$((total - fail))/$total checks"
[ "$fail" = 0 ]
