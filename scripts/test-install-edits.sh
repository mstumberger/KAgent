# Sourced by scripts/test-install.sh after test-install-kill.sh (docs/specs/install.md sections 4a and 7): what the owner changes after
# a switch (between a kill and the next run, or between install and uninstall) is never lost, and the token goes to KAgent only.

desk="$home/.local/share/applications/kagent.desktop"
yours() { ls "$1".kagent-yours* 2>/dev/null | head -1; }

# 15a. between install and uninstall: the unit, a link, a menu entry, a new menu file
owner_case; attempt --restart
printf '# my own line\n' >> "$unit"; cp "$unit" "$work/unit.mine"
ln -sfn /usr/bin/true "$home/.local/bin/kagent"
printf '# my own menu edit\n' >> "$desk"; cp "$desk" "$work/desk.mine"
echo mine > "$home/.local/share/applications/kagent-talk.desktop"
attempt --uninstall
check "an owner's edit of the unit after the switch: the original is back, the edit kept beside under a name systemd does not load, and said" '[ "$rc" = 0 ] && cmp -s "$unit" <(owner_unit) && [ "$(yours "$unit")" = "$unit.kagent-yours" ] && cmp -s "$unit.kagent-yours" "$work/unit.mine" && [[ "$out" == *"$unit.kagent-yours"* ]]'
check "an owner's own link where the script linked: left in place, said" '[ "$(readlink "$home/.local/bin/kagent")" = /usr/bin/true ] && [[ "$out" == *"left in place"*"$home/.local/bin/kagent"* ]]'
check "an owner's edit of a menu entry: the entry of before is back and the edit kept beside" '[ -n "$(yours "$desk")" ] && cmp -s "$(yours "$desk")" "$work/desk.mine" && grep -q "made before the install" "$desk" && ! grep -q "my own menu edit" "$desk"'
check "a menu file the owner made after the switch (there was none before): left where it is, said" '[ "$(cat "$home/.local/share/applications/kagent-talk.desktop")" = mine ] && [[ "$out" == *"left in place"*"kagent-talk.desktop"* ]]'
rm -f "$home/.local/bin/kagent" "$home/.local/share/applications/kagent-talk.desktop"

# 15b. a second uninstall copy never overwrites the first: a number is added
owner_case; attempt --restart; printf '# first\n' >> "$unit"; echo old-copy > "$unit.kagent-yours"
attempt --uninstall
check "a copy beside never goes over an existing one: a number is added" '[ "$(cat "$unit.kagent-yours")" = old-copy ] && grep -q "^# first" "$unit.kagent-yours.1"'
rm -f "$unit".kagent-yours*

# 15c. a unit that kagentd itself rewrote (only ExecStart, pointing at our release) counts as ours
owner_case " --log-level debug"; attempt --restart
sed -i "s|^ExecStart=.*|ExecStart=$root/releases/$(id1)/bin/kagentd serve|" "$unit"
attempt --uninstall
check "a unit kagentd rewrote at its start (ExecStart only) is ours: no copy, the original back" '[ "$rc" = 0 ] && [ -z "$(yours "$unit")" ] && cmp -s "$unit" <(owner_unit " --log-level debug")'

# 15d. between a kill and the next run: the unit, a link, a menu entry
point_of() { hooked 999 kill --restart; sed -n "s/^point \([0-9]*\) $1\$/\1/p" "$work/points"; attempt --uninstall; }
owner_case; k="$(point_of daemon-reload)"; owner_case
hooked "$k" kill --restart; printf '# edited after the kill\n' >> "$unit"; cp "$unit" "$work/unit.mine"
attempt --restart
check "an owner's edit of the unit between a kill and the next run: kept beside, then the switch goes on" 'switched && cmp -s "$(yours "$unit")" "$work/unit.mine"'
attempt --uninstall; rm -f "$unit".kagent-yours*
owner_case; k="$(point_of 'the state')"; owner_case
hooked "$k" kill --restart; ln -sfn /usr/bin/true "$home/.local/bin/kagentd"
attempt --restart
check "an owner's link put in between a kill and the next run: the run refuses before it writes, and says why" '[ "$rc" = 1 ] && [ "$(readlink "$home/.local/bin/kagentd")" = /usr/bin/true ] && [[ "$out" == *"not a link of this install"* ]]'
attempt --uninstall
check "... and the --uninstall after it puts the owner's unit back and leaves the owner's link where it is, said" '[ "$rc" = 0 ] && cmp -s "$unit" <(owner_unit) && [ "$(readlink "$home/.local/bin/kagentd")" = /usr/bin/true ] && [[ "$out" == *"left in place"*"$home/.local/bin/kagentd"* ]]'
rm -f "$home/.local/bin/kagentd"
owner_case; k="$(point_of commit)"; owner_case
hooked "$k" kill --restart; printf '# my menu edit after the kill\n' >> "$desk"; cp "$desk" "$work/desk.mine"
attempt --restart
check "an owner's edit of a menu entry between a kill and the next run: kept beside" 'switched && cmp -s "$(yours "$desk")" "$work/desk.mine"'
attempt --uninstall; rm -f "$desk".kagent-yours*

# 15e. the token goes to the unit's own process only: never to a foreign process on the port, a redirect or a proxy
spy() { : > "$work/spy.log"; python3 "$work/spy.py" "$1" "$work/spy.log" 9>&- & spypid=$!; for _ in $(seq 1 50); do (exec 3<>"/dev/tcp/127.0.0.1/$1") 2>/dev/null && break; sleep 0.1; done; }
nospy() { kill "$spypid"; wait "$spypid" 2>/dev/null || [ "$?" = 143 ]; spypid=""; } # 143: it ended by our TERM
owner_case; "$stubs/systemctl" --user stop kagentd.service; touch "$work/active"; echo "$$" > "$work/mainpid_override"
spy "$KAGENT_PORT"; attempt --restart; nospy
check "a foreign process on the port: never sent the token, and cannot be asked (--force named)" '[ "$rc" = 1 ] && [[ "$out" == *"--force"* ]] && ! grep -q tok123 "$work/spy.log"'
rm -f "$work/mainpid_override"
owner_case; touch "$work/redirect"; spy $spy_port; attempt --restart; nospy
check "a redirect from the daemon is not followed: the token is not sent on, and it cannot be asked" '[ "$rc" = 1 ] && [[ "$out" == *"--force"* ]] && ! grep -q tok123 "$work/spy.log"'
owner_case; spy $spy_port; http_proxy=http://127.0.0.1:$spy_port HTTP_PROXY=http://127.0.0.1:$spy_port attempt --restart; nospy
check "an http_proxy never sees the token: KAgent is asked directly" 'switched && ! grep -q tok123 "$work/spy.log" && [ ! -s "$work/spy.log" ]'
attempt --uninstall
owner_case
