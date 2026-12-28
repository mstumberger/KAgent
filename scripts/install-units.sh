# The two user units of scripts/install.sh, sourced by it after install-lib.sh: the daemon's (docs/specs/install.md sections 2 and 3) and the
# Gateway's (docs/specs/remote.md section 14), which is written, never enabled and never started by this script.

# ------------------------------------------------------------------------------------------------------ the unit
# The owner's ExecStart keeps its prefix and its arguments; only the program moves. What cannot be kept exactly is refused.
check_unit() {
  local n line v re='^([-@:+!]*)([^[:space:]"\\]+)([[:space:]].*)?$'
  exec_pre=""; exec_rest=" serve"
  if [ -L "$unit" ]; then die "$unit is a symlink: the script will not write through it. Make it a plain file, then run again."; fi
  if [ -e "$unit" ]; then
    [ -f "$unit" ] || die "$unit is not a file"
    if grep -q '\\$' "$unit"; then die "$unit has a line continued with a backslash: the script cannot keep such a line exactly. Join it by hand, then run again."; fi
    n="$(awk '/^[[:space:]]*ExecStart[[:space:]]*=/ { c++ } END { print c + 0 }' "$unit")"
    [ "$n" = 1 ] || die "$unit does not have exactly one ExecStart= line ($n): edit it by hand"
    if grep -Eq '^[[:space:]]+(ExecStart|WorkingDirectory)|^(ExecStart|WorkingDirectory)[[:space:]]+=' "$unit"; then die "$unit writes ExecStart or WorkingDirectory with spaces around it: write it as ExecStart=..., then run again"; fi
    line="$(grep '^ExecStart=' "$unit")"; v="${line#ExecStart=}"
    case "$v" in *"'"*) die "$unit: ExecStart= holds a quote: the script cannot keep it exactly. Edit it by hand." ;; esac
    [[ "$v" =~ $re ]] || die "$unit: ExecStart= is empty or quoted ($v): the script cannot keep it exactly. Edit it by hand."
    exec_pre="${BASH_REMATCH[1]}"; exec_rest="${BASH_REMATCH[3]}"
    [ "$(basename -- "${BASH_REMATCH[2]}")" = kagentd ] || die "$unit starts ${BASH_REMATCH[2]}, not kagentd: the script will not replace another program"
  fi
  if [ -d "$unit.d" ] && grep -Eqs '^[[:space:]]*(ExecStart|WorkingDirectory)[[:space:]]*=' "$unit.d"/*.conf; then die "a drop-in in $unit.d sets ExecStart= or WorkingDirectory=: it would override the switch. Remove that line first."; fi
}
unit_text() {
  local line
  if [ -f "$unit" ]; then
    while IFS= read -r line || [ -n "$line" ]; do
      case "$line" in
        ExecStart=*) printf 'ExecStart=%s%s/bin/kagentd%s\n' "$exec_pre" "$rel" "$exec_rest" ;;
        WorkingDirectory=*) printf 'WorkingDirectory=%s\n' "$rel" ;;
        *) printf '%s\n' "$line" ;;
      esac
    done < "$unit"
  else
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
  fi
}
# The program a saved unit starts (the owner's original), or nothing.
program_of() { sed -n 's/^ExecStart=[-@:+!]*\([^[:space:]]*\).*/\1/p' "$1" | head -1; }

# ------------------------------------------------------------------------------------------------------ the Gateway's unit
gw_running() { sctl is-active --quiet kagent-gateway.service 2>/dev/null; }
gw_enabled() { sctl is-enabled --quiet kagent-gateway.service 2>/dev/null; }
# An existing unit keeps every line but ExecStart; one that starts anything else, or that cannot be kept exactly, is refused.
check_gateway_unit() {
  local n
  if [ -d "$gw_unit.d" ] && grep -Eqs '^[[:space:]]*(ExecStart|WorkingDirectory)[[:space:]]*=' "$gw_unit.d"/*.conf; then die "a drop-in in $gw_unit.d sets ExecStart= or WorkingDirectory=: remove that line first."; fi
  if [ -L "$gw_unit" ]; then die "$gw_unit is a symlink: the script will not write through it. Make it a plain file, then run again."; fi
  if [ ! -e "$gw_unit" ]; then return 0; fi
  [ -f "$gw_unit" ] || die "$gw_unit is not a file"
  if grep -q '\\$' "$gw_unit"; then die "$gw_unit has a line continued with a backslash: join it by hand, then run again."; fi
  n="$(awk '/^[[:space:]]*ExecStart[[:space:]]*=/ { c++ } END { print c + 0 }' "$gw_unit")"
  [ "$n" = 1 ] && grep -Eq '^ExecStart=/[^[:space:]"\\]*/kagent-gateway run$' "$gw_unit" || die "$gw_unit does not have the one line ExecStart=<folder>/kagent-gateway run: the script will not replace another program"
}
gateway_unit_text() {
  local line
  if [ -f "$gw_unit" ]; then
    while IFS= read -r line || [ -n "$line" ]; do
      case "$line" in ExecStart=*) printf 'ExecStart=%s/bin/kagent-gateway run\n' "$rel" ;; *) printf '%s\n' "$line" ;; esac
    done < "$gw_unit"
  else
    cat <<UNIT
[Unit]
Description=KAgent Gateway (remote access)
After=kagentd.service

[Service]
ExecStart=$rel/bin/kagent-gateway run
Restart=on-failure
RestartSec=10
RestartPreventExitStatus=10 11 12 13 14 15 16 17 18 19 20 21 22 24 25 27
NoNewPrivileges=yes
UMask=0077
MemoryMax=512M
TasksMax=128

[Install]
WantedBy=default.target
UNIT
  fi
}
# Putting back (called by put_back, whose `ok` the steps set). A record of a script from before the Gateway says nothing about its unit:
# then the unit goes only when this install wrote it.
gw_unknown() { [ ! -f "$1/gateway-unit.file" ] && [ ! -f "$1/gateway-unit.link" ] && [ ! -f "$1/gateway-unit.none" ]; }
gw_none() { [ ! -f "$1/gateway-unit.file" ] && [ ! -f "$1/gateway-unit.link" ]; }
gw_noted() { [ -f "$1/gateway-unit.wrote-file" ] || [ -f "$root/wrote/gateway-unit.wrote-file" ]; }
gw_leave() { { [ ! -e "$gw_unit" ] && [ ! -L "$gw_unit" ]; } || { gw_unknown "$1" && ! gw_noted "$1"; }; }
gw_restore_unknown() {
  if gw_leave "$1"; then return 0; fi
  if ! script_wrote "$1" gateway-unit; then keep_if_yours "$1" gateway-unit || return 1; fi
  rmf "$gw_unit"
}
gw_quiet() { # before the paths: stopped when it was not running then, disabled when there was no unit
  if gw_leave "$1"; then return 0; fi
  if [ "$(flag_of "$1" gateway_active)" != 1 ] || [ "$2" = 1 ] || gw_none "$1"; then if gw_running; then try "stop kagent-gateway.service" sctl stop kagent-gateway.service; fi; fi
  if gw_none "$1" && gw_enabled; then try "disable kagent-gateway.service" sctl disable kagent-gateway.service; fi
}
gw_back() { # after the paths and the reload: as it was then
  if gw_none "$1"; then return 0; fi
  if [ "$(flag_of "$1" gateway_enabled)" = 1 ]; then try "enable kagent-gateway.service" sctl enable kagent-gateway.service
  elif gw_enabled; then try "disable kagent-gateway.service" sctl disable kagent-gateway.service; fi
  if [ "$(flag_of "$1" gateway_active)" = 1 ] && [ "$2" = 0 ]; then try "restart kagent-gateway.service" sctl restart kagent-gateway.service; fi
}
