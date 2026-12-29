# The rig of scripts/test-install.sh and test-install-stops-*.sh, sourced by them: a temporary HOME, a fake git checkout with fake programs, a fake daemon (a small
# python server on a test port that answers like /api/state, /api/runs, /api/self-queue, /api/tickets and a desk view), and stand-ins
# for systemctl, journalctl and id first on a PATH that holds NO real systemctl (docs/specs/install.md section 7). The real home, the
# real systemd and the real service are never touched. No network beyond 127.0.0.1, no root.
repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
real_home="$HOME"
work="$(mktemp -d "${TMPDIR:-/tmp}/kagent-install.XXXXXX")"
fail=0; total=0
cleanup() {
  if [ -f "$work/daemon.pid" ]; then if ! kill "$(cat "$work/daemon.pid")" 2>/dev/null; then echo "(the fake daemon had already stopped)"; fi; fi
  rm -rf "$work"
}
trap cleanup EXIT
check() { total=$((total + 1)); if eval "$2"; then echo "PASS $1"; else echo "FAIL $1"; echo "${out:-}" | tail -12 | sed "s/^/    | /"; fail=$((fail + 1)); fi; }

# What the install could touch in the real home, listed before and after: every entry named after kagent in the places it writes (other
# programs write in ~/.local/state and ~/.local/bin all the time, and the owner's running daemon writes its config and data folders, so
# only their existence is compared, not what is in them).
watch() {
  local d places=()
  for d in .config/systemd .config/autostart .local/bin .local/lib .local/state .local/share/applications .local/share/icons .local/share/krunner .config/kagent .local/share/kagent; do
    if [ -e "$real_home/$d" ]; then places+=("$real_home/$d"); fi
  done
  find "${places[@]}" -xdev \( -path "$real_home/.config/kagent" -o -path "$real_home/.local/share/kagent" \) -prune -printf '%p\n' -o -name '*kagent*' -printf '%p %T@ %s %l\n' | sort -u | sha256sum
}
before="$(watch)"

home="$work/home"; fake="$work/fakerepo"; stubs="$work/stubs"; tools="$work/tools"; log="$work/log"
mkdir -p "$home/.config/kagent" "$stubs" "$tools" "$log"
echo tok123 > "$home/.config/kagent/token"; chmod 600 "$home/.config/kagent/token"
# A PATH of the tools the script needs and the stand-ins: a real systemctl or journalctl cannot be found.
for t in bash sh cat cp mv rm rmdir mkdir ln readlink realpath dirname basename ls stat date seq sleep git curl flock chmod printf touch tee env python3 kill wc mktemp tail head sed grep awk find sort xargs sha256sum cut tr cmp diff uname tty true false; do
  p="$(command -v "$t" 2>/dev/null)" && ln -sf "$p" "$tools/$t"
done
# Two ports that are free now: another checkout may run this suite at the same time.
test_ports="$(python3 -c 'import socket as s; a, b = s.socket(), s.socket(); a.bind(("127.0.0.1", 0)); b.bind(("127.0.0.1", 0)); print(a.getsockname()[1], b.getsockname()[1])')"
printf '%s' "${test_ports#* }" > "$work/spy_port"
cat > "$work/fakedaemon.py" <<'PY'
import http.server, json, os, re, sys
port, unit, tokfile, work = int(sys.argv[1]), sys.argv[2], sys.argv[3], sys.argv[4]
m = re.search(r"releases/([0-9a-f]{12})/", open(unit).read())
commit = m.group(1) if m else "oldoldoldold"
if m and os.path.exists(work + "/wrongcommit") and open(work + "/wrongcommit").read().strip() == m.group(1): commit = "ffffffffffff"
def flag(n): return os.path.exists(work + "/" + n)
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.headers.get("Authorization") != "Bearer " + open(tokfile).read().strip():
            self.send_response(401); self.end_headers(); return
        p, body = self.path, None
        if p == "/api/state":
            body = {"buildCommit": commit, "running": ["s1"] if flag("busy") else [], "pendingApprovals": [], "version": "0.0.3"}
            if flag("garbage"): body = "<html>not json"
        elif p == "/api/runs" and flag("redirect"):
            self.send_response(302); self.send_header("Location", "http://127.0.0.1:%s/api/runs" % open(work + "/spy_port").read()); self.end_headers(); return
        elif p == "/api/runs" and not flag("oldapi"):
            body = {"runs": [{"id": "r1", "state": "working" if flag("busyrun") else "done"}]}
        elif p == "/api/self-queue" and not flag("oldapi"):
            body = {"running": flag("busyself")}
        elif p == "/api/tickets":
            body = {"tickets": [{"key": "KA-1", "kind": "project", "state": "todo"}, {"key": "KA-2", "kind": None, "state": "todo"}]}
        elif p == "/api/tickets/KA-1/desk":
            body = {"key": "KA-1", "phase": "planning" if flag("busyplan") else "waiting"}
        if body is None:
            self.send_response(404); self.end_headers(); return
        data = (body if isinstance(body, str) else json.dumps(body, separators=(",", ":"))).encode()
        self.send_response(200); self.send_header("Content-Type", "application/json"); self.end_headers(); self.wfile.write(data)
    def log_message(self, *a): pass
http.server.HTTPServer(("127.0.0.1", port), H).serve_forever()
PY
# A spy on another port (or the test port): it answers 200 {} to anything and writes down every Authorization header it was sent.
cat > "$work/spy.py" <<'PY'
import http.server, sys
port, log = int(sys.argv[1]), sys.argv[2]
class H(http.server.BaseHTTPRequestHandler):
    def answer(self):
        open(log, "a").write("%s %s auth=%s\n" % (self.command, self.path, self.headers.get("Authorization")))
        self.send_response(200); self.send_header("Content-Type", "application/json"); self.end_headers(); self.wfile.write(b"{}")
    do_GET = do_CONNECT = answer
    def log_message(self, *a): pass
http.server.HTTPServer(("127.0.0.1", port), H).serve_forever()
PY
cat > "$stubs/systemctl" <<STUB
#!/bin/bash
# kagent-install test stand-in
w="$work"
echo "systemctl \$*" >> "$log/systemctl"
start_daemon() {
  if [ -f "\$w/daemon.pid" ]; then kill "\$(cat "\$w/daemon.pid")" 2>/dev/null; rm -f "\$w/daemon.pid"; fi
  if [ -f "\$w/down" ] && grep -q "releases/\$(cat "\$w/down")/" "$home/.config/systemd/user/kagentd.service"; then return 0; fi
  python3 "\$w/fakedaemon.py" "\$KAGENT_PORT" "$home/.config/systemd/user/kagentd.service" "$home/.config/kagent/token" "\$w" >/dev/null 2>&1 9>&- &
  echo \$! > "\$w/daemon.pid"
  for _ in \$(seq 1 250); do (exec 3<>/dev/tcp/127.0.0.1/\$KAGENT_PORT) 2>/dev/null && return 0; sleep 0.02; done
}
case " \$* " in *" kagent-gateway.service "*) # the Gateway's unit: only whether it runs and is enabled
  case " \$* " in
    *" is-active "*) [ -f "\$w/gw_active" ] ;;
    *" is-enabled "*) [ -f "\$w/gw_enabled" ] ;;
    *" restart "*|*" start "*) if [ -f "\$w/gw_fails" ]; then exit 1; fi; touch "\$w/gw_active" ;;
    *" enable "*) touch "\$w/gw_enabled" ;;
    *" disable "*) rm -f "\$w/gw_enabled" ;;
    *" stop "*) rm -f "\$w/gw_active" ;;
  esac
  exit ;;
esac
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
export KAGENT_INSTALL_WAIT=2 KAGENT_PORT="${test_ports% *}"; spy_port="${test_ports#* }"
unset KAGENT_INSTALL_ROOT KAGENT_HOME KAGENT_INSTALL_TEST_STOP KAGENT_INSTALL_TEST_HOW KAGENT_INSTALL_TEST_LOG
root="$home/.local/lib/kagent"; unit="$home/.config/systemd/user/kagentd.service"; gw_unit="$home/.config/systemd/user/kagent-gateway.service"; install="${KAGENT_TEST_INSTALL:-$repo/scripts/install.sh}"
sysctl_log() { if [ -f "$log/systemctl" ]; then cat "$log/systemctl"; fi; }

# --- the fake checkout: committed sources, then the "build" (files made after the commit, naming the commit they were built from)
mkdir -p "$fake/crates/kagentd/src/agent_api" "$fake/web/src" "$fake/integrations/kagent-for-agents" "$fake/scripts" "$fake/skills/one"
echo 'pub const API_VERSION: u32 = 1;' > "$fake/crates/kagentd/src/agent_api/wrap.rs"
echo 'Requires: KAgent with agent API version 1' > "$fake/integrations/kagent-for-agents/SKILL.md"
echo '[workspace]' > "$fake/Cargo.toml"; echo '' > "$fake/Cargo.lock"; echo 'x' > "$fake/web/src/a.ts"; echo 'skill' > "$fake/skills/one/SKILL.md"
# The menu script of the fake checkout: one entry in the owner's menu folder, like the real one, and a line in the log.
cat > "$fake/scripts/desktop-integrate.sh" <<'DI'
#!/bin/bash
echo "desktop-integrate $* window=${KAGENT_WINDOW_BIN:-}" >> "$LOGDIR/desktop"
a="$HOME/.local/share/applications"
if [ "${1:-}" = --uninstall ]; then rm -f "$a/kagent.desktop"; exit 0; fi
mkdir -p "$a"; printf '[Desktop Entry]\nName=KAgent\nExec=%s/scripts/kagent-open.sh\n' "$(cd "$(dirname "$0")/.." && pwd)" > "$a/kagent.desktop"
DI
chmod +x "$fake/scripts/desktop-integrate.sh"; export LOGDIR="$log"
git -C "$fake" init -q; git -C "$fake" add -A; git -C "$fake" commit -q -m one
id1() { git -C "$fake" rev-parse --short=12 HEAD; }
build() { # build NAME [STATE]: fake programs whose --version names the HEAD commit and STATE (clean or dirty)
  local h st="${2:-clean}"; h="$(id1)"
  mkdir -p "$fake/target/release" "$fake/web/dist"
  printf '#!/bin/bash\n[ "${1:-}" = --version ] && echo "kagentd 0.0.3 commit %s %s %s"\n' "$h" "$st" "$1" > "$fake/target/release/kagentd"
  printf '#!/bin/bash\n[ "${1:-}" = --version ] && echo "kagent 0.0.3 commit %s %s %s"\n' "$h" "$st" "$1" > "$fake/target/release/kagent"
  printf '#!/bin/bash\n[ "${1:-}" = --version ] && echo "kagent-gateway 0.0.3 commit %s %s %s"\n' "$h" "$st" "$1" > "$fake/target/release/kagent-gateway"
  chmod +x "$fake/target/release/kagentd" "$fake/target/release/kagent" "$fake/target/release/kagent-gateway"; echo "<html>$1</html>" > "$fake/web/dist/index.html"
  printf '{"commit": "%s", "dirty": %s}\n' "$h" "$([ "$st" = clean ] && echo false || echo true)" > "$fake/web/dist/build.json"
}
commit() { echo "$1" >> "$fake/crates/kagentd/src/agent_api/wrap.rs"; git -C "$fake" add -A; git -C "$fake" commit -q -m "$1"; }
run() { "$install" --repo "$fake" "$@" 2>&1; }
# attempt ARGS: run the install and keep its output and its exit status, whatever it is
attempt() { if out="$(run "$@")"; then rc=0; else rc=$?; fi; }
state_of() { echo "unit=$(cat "$unit" 2>/dev/null | sha256sum) links=$(readlink "$home/.local/bin/kagentd" 2>/dev/null) $(readlink "$home/.local/bin/kagent" 2>/dev/null) state=$(cat "$root/state" 2>/dev/null) active=$([ -f "$work/active" ] && echo y || echo n)"; }
# finish: the last checks of every install suite (nothing outside the temporary folder), the count and the exit status.
finish() {
  after="$(watch)"
  check "nothing of the real home was touched (every entry named after kagent in systemd user, autostart, ~/.local bin lib state icons applications krunner; the kagent config and data folders there)" '[ "$before" = "$after" ]'
  check "the real systemctl was never reachable (PATH holds only stand-ins and plain tools) and every call went to the stand-in" '[ -z "$(PATH="$stubs:$tools" command -v loginctl)" ] && [ "$(command -v systemctl)" = "$stubs/systemctl" ] && [ -s "$log/systemctl" ] && ! grep -q "/usr/bin/systemctl\|/bin/systemctl" "$install" "$(dirname "$install")/install-lib.sh" "$(dirname "$install")/install-units.sh"'
  echo "$((total - fail))/$total checks"
  [ "$fail" = 0 ]
}
