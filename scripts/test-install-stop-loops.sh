# Sourced after test-install-lib.sh (docs/specs/install.md section 7): the owner's own case, and the loops that stop a run at every changing
# step. Used by test-install.sh (through test-install-kill.sh) and by the three test-install-stops-*.sh.
# The owner's case: an enabled, running user unit of their own, ExecStart in <repo>/target/release, a menu entry of their own, no
# earlier install. The stop is the script's test hook: it counts only when the systemctl on PATH is this rig's stand-in.

owner_unit() { printf '# Managed by kagentd (settings.startup.autostart). Manual edits are overwritten.\n[Unit]\nDescription=KAgent system agent daemon\n\n[Service]\nWorkingDirectory=%s/target\nExecStart=%s/target/release/kagentd serve%s\nRestart=on-failure\nMemoryMax=4G\n\n[Install]\nWantedBy=graphical-session.target\n' "$fake" "$fake" "${1:-}"; }
owner_case() { # owner_case [EXTRA ARGS OF EXECSTART]
  "$stubs/systemctl" --user stop kagentd.service
  rm -f "$work/active" "$work/enabled" "$work/busy" "$work/busyrun" "$work/busyplan" "$work/busyself" "$work/oldapi" "$work/garbage" "$work/down" "$work/hang" "$work/wrongcommit" "$work/mainpid_override" "$work/redirect" "$work/gw_active" "$work/gw_enabled" "$work/gw_fails"
  rm -rf "$home/.local" "$home/.config/systemd"
  mkdir -p "$home/.local/bin" "$home/.local/lib" "$home/.local/state" "$home/.local/share/applications" "$home/.config/systemd/user"
  echo tool > "$home/.local/bin/other-tool"
  printf '[Desktop Entry]\nName=KAgent\n# made before the install\nExec=%s/scripts/kagent-open.sh\n' "$fake" > "$home/.local/share/applications/kagent.desktop"
  owner_unit "${1:-}" > "$unit"
  touch "$work/active" "$work/enabled"; "$stubs/systemctl" --user restart kagentd.service
}
daemon_commit() { curl -s --max-time 2 -H @- "http://127.0.0.1:$KAGENT_PORT/api/state" <<< "Authorization: Bearer tok123" | sed -n 's/.*"buildCommit": *"\([0-9a-z]*\)".*/\1/p'; }
# Everything of the owner's that the install could change: every file (mode, time, content), folder and link of the home, and the
# service (active, enabled, which program answers).
fp() {
  { (cd "$home" && find . ! -type f -printf '%y %m %p -> %l\n' && find . -type f -printf 'f %m %T@ %p\n' && find . -type f -exec sha256sum {} +)
    echo "active=$([ -f "$work/active" ] && echo y || echo n) enabled=$([ -f "$work/enabled" ] && echo y || echo n) daemon=$(daemon_commit)"
    echo "gateway active=$([ -f "$work/gw_active" ] && echo y || echo n) enabled=$([ -f "$work/gw_enabled" ] && echo y || echo n)"; } | LC_ALL=C sort
}
same_as() { local now; now="$(fp)"; if [ "$now" = "$1" ]; then return 0; fi; diff <(echo "$1") <(echo "$now") | grep '^[<>]' | head -6 | sed 's/^/      /'; return 1; }
hooked() { # hooked K HOW ARGS: a run stopped at its K-th changing step (reached=1), or one that ended before it (reached=0)
  local k="$1" how="$2"; shift 2
  : > "$work/points"
  KAGENT_INSTALL_TEST_STOP="$k" KAGENT_INSTALL_TEST_HOW="$how" KAGENT_INSTALL_TEST_LOG="$work/points" attempt "$@"
  reached=0; if grep -q "^point $k " "$work/points"; then reached=1; fi
  step="$(sed -n "s/^point $k //p" "$work/points")"
}
switched() { [ "$rc" = 0 ] && grep -q "^ExecStart=$root/releases/$(id1)/bin/kagent-gateway run$" "$gw_unit" && [ ! -f "$work/gw_enabled" ] && [ ! -f "$work/gw_active" ] && grep -q "^ExecStart=$root/releases/$(id1)/bin/kagentd serve$" "$unit" && [ "$(readlink "$home/.local/bin/kagentd")" = "$root/releases/$(id1)/bin/kagentd" ] && [ "$(daemon_commit)" = "$(id1)" ]; }
staged() { [ "$rc" = 0 ] && [ -f "$root/manifest/$(id1).list" ] && [ -x "$root/releases/$(id1)/bin/kagentd" ] && [ "$(owner_unit)" = "$(cat "$unit")" ] && [ "$(daemon_commit)" = oldoldoldold ]; }
kill_cases=0

# kill_loop NAME HOW GOOD ARGS: stop the run ARGS at its 1st, 2nd, ... changing step until it ends before the stop. After each stop
# (b) --uninstall puts back the owner's state byte for byte, and, from the same stop again, (a) a re-run reaches GOOD, and its
# --uninstall puts everything back too.
kill_loop() {
  local name="$1" how="$2" good="$3" k=1 bad_a=0 bad_b=0 fp0; shift 3
  while [ "$k" -le 60 ]; do
    owner_case; fp0="$(fp)"
    hooked "$k" "$how" "$@"
    [ "$reached" = 1 ] || break
    attempt --uninstall
    if [ "$rc" != 0 ] || ! same_as "$fp0"; then bad_b=$((bad_b + 1)); echo "    (b) $name, $how at step $k ($step): uninstall rc=$rc"; echo "$out" | tail -3 | sed 's/^/      | /'; fi
    owner_case; fp0="$(fp)"
    hooked "$k" "$how" "$@"
    attempt "$@"
    if ! "$good"; then bad_a=$((bad_a + 1)); echo "    (a) $name, $how at step $k ($step): the re-run rc=$rc"; echo "$out" | tail -3 | sed 's/^/      | /'; fi
    attempt --uninstall
    if [ "$rc" != 0 ] || ! same_as "$fp0"; then bad_a=$((bad_a + 1)); echo "    (a) $name, $how at step $k ($step): its uninstall rc=$rc"; echo "$out" | tail -3 | sed 's/^/      | /'; fi
    k=$((k + 1))
  done
  steps=$((k - 1)); kill_cases=$((kill_cases + steps))
  check "$name, $how at each of its $steps changing steps: --uninstall puts back the owner's unit, links, files and service byte for byte" '[ "$steps" -ge 3 ] && [ "$bad_b" = 0 ]'
  check "$name, $how at each of its $steps changing steps: a re-run reaches a good end, and its --uninstall puts everything back" '[ "$steps" -ge 3 ] && [ "$bad_a" = 0 ]'
}
# uninstall_loop HOW: after a good install, stop --uninstall at each of its changing steps; a re-run of --uninstall puts everything back.
uninstall_loop() {
  local how="$1" k=1 bad=0 fp0
  while [ "$k" -le 60 ]; do
    owner_case; fp0="$(fp)"
    attempt --restart
    if [ "$rc" != 0 ]; then bad=$((bad + 1)); echo "    the install before the stop failed: $(echo "$out" | tail -1)"; break; fi
    hooked "$k" "$how" --uninstall
    [ "$reached" = 1 ] || break
    attempt --uninstall
    if [ "$rc" != 0 ] || ! same_as "$fp0"; then bad=$((bad + 1)); echo "    uninstall, $how at step $k ($step): the re-run rc=$rc"; echo "$out" | tail -3 | sed 's/^/      | /'; fi
    k=$((k + 1))
  done
  steps=$((k - 1)); kill_cases=$((kill_cases + steps))
  check "--uninstall, $how at each of its $steps changing steps: a re-run of --uninstall puts back the owner's state byte for byte" '[ "$steps" -ge 3 ] && [ "$bad" = 0 ]'
}

# recovery_loop: a switch killed after its unit was written, then the --uninstall that puts it back killed at each of its steps in turn:
# one more --uninstall puts back the owner's state byte for byte (a putting back that is itself killed is finished by the next run).
recovery_loop() {
  local k j=1 bad=0 fp0
  owner_case; hooked 999 kill --restart; k="$(sed -n 's/^point \([0-9]*\) the unit$/\1/p' "$work/points")"; attempt --uninstall
  while [ -n "$k" ] && [ "$j" -le 60 ]; do
    owner_case; fp0="$(fp)"
    hooked "$k" kill --restart
    hooked "$j" kill --uninstall
    [ "$reached" = 1 ] || break
    attempt --uninstall
    if [ "$rc" != 0 ] || ! same_as "$fp0"; then bad=$((bad + 1)); echo "    recovery killed at step $j ($step): the next --uninstall rc=$rc"; echo "$out" | tail -3 | sed 's/^/      | /'; fi
    j=$((j + 1))
  done
  steps=$((j - 1)); kill_cases=$((kill_cases + steps))
  check "a cut-off switch whose putting back is killed at each of its $steps steps: the next --uninstall puts back the owner's state byte for byte" '[ -n "$k" ] && [ "$steps" -ge 5 ] && [ "$bad" = 0 ]'
}

# stops HOW: the three loops for one way to stop.
stops() {
  kill_loop "install --restart over the owner's service" "$1" switched --restart
  kill_loop "a first run without --restart" "$1" staged
  uninstall_loop "$1"
  echo "(the stop loops covered $kill_cases stops)"
}
