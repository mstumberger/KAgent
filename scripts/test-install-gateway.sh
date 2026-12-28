# Sourced by scripts/test-install.sh after test-install-edits.sh (docs/specs/remote.md section 14, scenario S-remote-03.8): the program and
# the unit of the Gateway. They are placed, never enabled and never started; an update restarts it only when it was running.
gw_state() { echo "active=$([ -f "$work/gw_active" ] && echo y || echo n) enabled=$([ -f "$work/gw_enabled" ] && echo y || echo n)"; }
gw_calls() { sysctl_log | grep "kagent-gateway.service" | grep -v "is-active\|is-enabled"; }
gw_of() { grep -q "^ExecStart=$root/releases/$1/bin/kagent-gateway run$" "$gw_unit"; }

# 16a. a first install: placed, off, with the text of the spec
owner_case; : > "$log/systemctl"; mkdir -p "$home/.config/kagent/gateway"; echo k > "$home/.config/kagent/gateway/tls.key"; echo d > "$home/.config/kagent/remote-devices.json"
fp0="$(fp)"
attempt --restart
check "the Gateway: the program is in the release and on its list, the unit starts it" '[ "$rc" = 0 ] && [ -x "$root/releases/$(id1)/bin/kagent-gateway" ] && grep -qx "F bin/kagent-gateway" "$root/manifest/$(id1).list" && gw_of "$(id1)"'
check "the Gateway is neither enabled nor started, and systemctl was never asked to" '[ "$(gw_state)" = "active=n enabled=n" ] && [ -z "$(gw_calls)" ]'
check "the unit is the text of the spec, and there is no link to the program" 'diff <(sed "s|=$root/releases/[0-9a-f]*/|=<release>/|" "$gw_unit") <(awk "/^\\[Unit\\]/ { p = 1 } p && /^\`\`\`/ { exit } p" "$repo/docs/specs/remote.md") && [ ! -e "$home/.local/bin/kagent-gateway" ]'
attempt --uninstall
check "--uninstall removes the program and the unit, leaves the files of remote access and names them and the button" '[ "$rc" = 0 ] && same_as "$fp0" && [ ! -e "$gw_unit" ] && [ "$(cat "$home/.config/kagent/gateway/tls.key")" = k ] && [[ "$out" == *"remote-devices.json stay"* && "$out" == *"Revoke the Gateway key"* ]]'

# 16b. updates: a stopped one stays stopped, a running one is restarted with the daemon; the owner's lines in the unit stay
owner_case; attempt --restart; old="$(id1)"; printf '# my limit\n' >> "$gw_unit"; touch "$work/gw_enabled"; : > "$log/systemctl"
commit gw1; build gw1; attempt --restart
check "an update leaves a stopped Gateway stopped and an enabled one enabled, and keeps the owner's line" '[ "$rc" = 0 ] && gw_of "$(id1)" && [ "$old" != "$(id1)" ] && grep -q "^# my limit" "$gw_unit" && [ "$(gw_state)" = "active=n enabled=y" ] && [ -z "$(gw_calls)" ]'
touch "$work/gw_active"; commit gw2; build gw2; attempt --restart
check "an update restarts a running Gateway, once" '[ "$rc" = 0 ] && gw_of "$(id1)" && [ "$(gw_calls)" = "systemctl --user restart kagent-gateway.service" ]'
good="$(id1)"; cp "$gw_unit" "$work/gw.keep"; commit gw3; build gw3; echo "$(id1)" > "$work/down"; attempt --restart; rm "$work/down"
check "a switch that fails puts the Gateway's unit back too, and it runs and is enabled as before" '[ "$rc" = 1 ] && cmp -s "$gw_unit" "$work/gw.keep" && gw_of "$good" && [ "$(gw_state)" = "active=y enabled=y" ]'
touch "$work/gw_fails"; attempt --restart; rm "$work/gw_fails"
check "a Gateway that cannot be restarted fails the switch, which is put back" '[ "$rc" = 1 ] && gw_of "$good" && grep -q "releases/$good/" "$unit"'
attempt --restart; printf "# after the switch\n" >> "$gw_unit"; attempt --uninstall
check "--uninstall of a running, enabled Gateway: stopped, disabled, removed; the owner's version of the unit is kept beside" '[ "$rc" = 0 ] && [ "$(gw_state)" = "active=n enabled=n" ] && [ ! -e "$gw_unit" ] && grep -q "^# after the switch" "$gw_unit.kagent-yours" && [ ! -e "$root" ]'
rm -f "$gw_unit".kagent-yours*

# 16c. an install made before there was a Gateway: its record says nothing about the unit
owner_case; fp0="$(fp)"; attempt --restart
rm "$root/original/gateway-unit.none"; sed -i '/^gateway_/d' "$root/original/flags"
attempt --uninstall
check "--uninstall with a record of before the Gateway: whole, and the unit this install wrote goes" '[ "$rc" = 0 ] && same_as "$fp0"'
owner_case; attempt --restart
rm "$root/original/gateway-unit.none" "$root/original/gateway-unit.wrote-file" "$root/wrote/gateway-unit.wrote-file"; echo "# not of this script" > "$gw_unit"; touch "$work/gw_active"
attempt --uninstall
check "... and a unit that this install never wrote is left as it is, running" '[ "$rc" = 0 ] && [ "$(cat "$gw_unit")" = "# not of this script" ] && [ "$(gw_state)" = "active=y enabled=n" ]'

# 16d. refusals before anything is changed
owner_case; fp0="$(fp)"; rm "$fake/target/release/kagent-gateway"; attempt --restart
check "no build of the Gateway: refused with what to build" '[ "$rc" = 1 ] && [[ "$out" == *"cargo build --release -p kagent-gateway"* ]] && same_as "$fp0"'
printf '#!/bin/bash\necho "kagent-gateway 0.0.3 commit ffffffffffff clean"\n' > "$fake/target/release/kagent-gateway"; chmod +x "$fake/target/release/kagent-gateway"; attempt --restart
check "a Gateway built from another commit: refused" '[ "$rc" = 1 ] && [[ "$out" == *"kagent-gateway was built from another commit"* ]] && same_as "$fp0"'
build gw3
for bad in "ExecStart=/usr/bin/other run" "ExecStart=/x/kagent-gateway run --port 1" "ExecStart=-/x/kagent-gateway run" "# none" $'ExecStart=/x/kagent-gateway run\nExecStart=/y/kagent-gateway run' $'ExecStart=/x/kagent-gateway run\nDescription=a \\'; do
  owner_case; printf '[Service]\n%s\n' "$bad" > "$gw_unit"; fp0="$(fp)"; attempt --restart
  check "a Gateway unit that cannot be kept exactly (${bad//$'\n'/ | }): refused, nothing changed" '[ "$rc" = 1 ] && [[ "$out" == *"$gw_unit"* ]] && same_as "$fp0"'
done
owner_case; printf '[Service]\nExecStart=/x/kagent-gateway run\n' > "$work/elsewhere"; ln -s "$work/elsewhere" "$gw_unit"; attempt --restart
check "a Gateway unit that is a symlink: refused" '[ "$rc" = 1 ] && [[ "$out" == *"is a symlink"* ]] && [ ! -e "$root" ]'
rm "$gw_unit"; mkdir "$gw_unit.d"; printf '[Service]\nExecStart=/x\n' > "$gw_unit.d/x.conf"; attempt --restart
check "a drop-in that sets the Gateway's ExecStart: refused" '[ "$rc" = 1 ] && [[ "$out" == *"drop-in"* ]] && [ ! -e "$root" ]'
rm -r "$gw_unit.d"
owner_case
