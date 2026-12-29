# Sourced by scripts/test-install.sh after its cases 1-12 (docs/specs/install.md section 7): the owner's own case, the faults the two
# reviews found, and a putting back that is itself killed. The runs stopped at every changing step are suites of their own, side by side
# with this one: test-install-stops-kill.sh, -int.sh and -fail.sh.
. "$(dirname "${BASH_SOURCE[0]}")/test-install-stop-loops.sh"

commit kill; build kill
# The hook is inert unless the systemctl on PATH is the rig's stand-in.
mkdir -p "$work/stubs2"; grep -v 'kagent-install test stand-in' "$stubs/systemctl" > "$work/stubs2/systemctl"; chmod +x "$work/stubs2/systemctl"
owner_case; : > "$work/points"
PATH="$work/stubs2:$PATH" KAGENT_INSTALL_TEST_STOP=1 KAGENT_INSTALL_TEST_LOG="$work/points" attempt --restart
check "the test hook counts nothing without the stand-in systemctl" '[ ! -s "$work/points" ] && switched'
attempt --uninstall

# 13a. the owner's case, plainly: the first run without --restart only stages, and --uninstall then leaves the owner's service alone
owner_case; fp0="$(fp)"
attempt
check "the owner's running service: a first run without --restart stages the release and switches nothing" '[[ "$out" == *"nothing was switched"* ]] && staged'
attempt --uninstall
check "--uninstall after a run that only staged: the owner's unit, links, menu and running service byte for byte as before" '[ "$rc" = 0 ] && same_as "$fp0" && [[ "$out" == *"never switched"* ]]'
owner_case; fp0="$(fp)"
attempt --restart
check "the owner's case with --restart: switched, the owner's unit saved" 'switched && cmp -s "$root/original/unit.file" <(owner_unit)'
attempt --uninstall
check "--uninstall after it: the unit, the menu entry, the links and the service (enabled and running) as before" '[ "$rc" = 0 ] && same_as "$fp0"'
owner_case; attempt --restart; rm "$fake/target/release/kagentd"
attempt --uninstall
check "--uninstall when the owner's program is gone: said first, the unit back, neither started nor enabled" '[ "$rc" = 0 ] && [[ "$(echo "$out" | head -3)" == *"no longer exists"* && "$(echo "$out" | head -3)" == *"neither started nor enabled"* ]] && [ ! -f "$work/active" ] && [ ! -f "$work/enabled" ] && cmp -s "$unit" <(owner_unit)'
build kill

# 13b. the arguments of the owner's ExecStart are kept; what cannot be kept is refused
owner_case " --log-level debug"
attempt --restart
check "the owner's ExecStart arguments are kept" '[ "$rc" = 0 ] && grep -q "^ExecStart=$root/releases/$(id1)/bin/kagentd serve --log-level debug$" "$unit"'
attempt --uninstall
owner_case; printf 'ExecStart=%s/target/release/kagentd serve \\\n  --more\n' "$fake" > "$unit"; was="$(state_of)"
attempt --restart
check "a continued ExecStart line is refused, nothing changed" '[ "$rc" = 1 ] && [[ "$out" == *"continu"* ]] && [ "$was" = "$(state_of)" ] && [ ! -e "$root/original" ]'

# 13c. idle counts turns, workflow runs, desk plans and the self queue; an answer that cannot be read needs --force
for busy in busyrun busyplan busyself; do
  owner_case; was="$(state_of)"; touch "$work/$busy"
  attempt --restart
  check "--restart while KAgent works ($busy): refused, nothing changed" '[ "$rc" = 1 ] && [[ "$out" == *"KAgent is busy"* ]] && [ "$was" = "$(state_of)" ]'
done
owner_case; touch "$work/garbage"; attempt --restart
check "an answer of /api/state that is not JSON: cannot be asked, --force is named" '[ "$rc" = 1 ] && [[ "$out" == *"--force"* ]] && [ ! -e "$root/original" ]'
owner_case; touch "$work/oldapi"; attempt --restart
check "a KAgent without the runs and self-queue routes is asked the rest and switched" 'switched'
attempt --uninstall
owner_case; attempt --restart; touch "$work/busyplan"; was="$(state_of)"
attempt --uninstall
check "--uninstall while a desk plan runs: refused, nothing changed" '[ "$rc" = 1 ] && [[ "$out" == *"KAgent is busy"* ]] && [ "$was" = "$(state_of)" ]'
rm -f "$work/busyplan"
if out="$(flock "$home/.local/state/kagent-install.lock" "$install" --repo "$fake" --uninstall 2>&1)"; then rc=0; else rc=$?; fi
check "--uninstall takes the lock: refused while another run holds it" '[ "$rc" = 1 ] && [[ "$out" == *"another install is running"* ]] && grep -q "releases/" "$unit"'
attempt --uninstall

# 13d. a release left by a killed run of the old script (the folder, no list) is finished, not refused forever
owner_case; attempt; rm "$root/manifest/$(id1).list"
attempt
check "a release without its list (an old script killed after the move): removed and made again" '[ "$rc" = 0 ] && [ -f "$root/manifest/$(id1).list" ] && [ -x "$root/releases/$(id1)/bin/kagentd" ]'
attempt --uninstall

# 13e. no removal through a link: a folder of a release that is a link, and list lines through it
owner_case; attempt --restart; mkdir -p "$work/outside"; echo precious > "$work/outside/keep"
rel="$root/releases/$(id1)"; chmod u+w "$rel/web"; ln -s "$work/outside" "$rel/web/x"; chmod go-w "$rel/web"
chmod u+w "$root/manifest/$(id1).list"; printf 'D web/x\nF web/x/keep\n' >> "$root/manifest/$(id1).list"
attempt --uninstall
check "a list line through a linked folder of a release removes nothing outside, and is said" '[ "$(cat "$work/outside/keep")" = precious ] && [[ "$out" == *"through a link"* ]]'
rm -rf "$root" "$work/outside"

# 13f. the copied program is asked again: a copy that names another commit is refused, and nothing stays
owner_case; fp0="$(fp)"
printf '#!/bin/bash\ncase "$0" in */releases/*) echo "kagentd 0.0.3 commit ffffffffffff clean" ;; *) echo "kagentd 0.0.3 commit %s clean" ;; esac\n' "$(id1)" > "$fake/target/release/kagentd"
attempt --restart
check "a copied program that names another commit: refused, the new release gone, the owner's state as before" '[ "$rc" = 1 ] && [[ "$out" == *"the copy"* ]] && [ ! -e "$root/releases/$(id1)" ] && same_as "$fp0"'
build kill

# 13g. a putting back that is itself killed at every step
recovery_loop
echo "(the stop loops covered $kill_cases stops)"
owner_case
