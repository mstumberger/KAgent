# Sourced by scripts/gate.sh, whose variables and functions it uses (docs/specs/factory.md section 11.2.4): independent steps at the same time.
# Each lane runs its steps one after another; a step starts when the one before it in its lane is done and may_start agrees. At most two steps
# that need a build slot run at once: one of LANE_ONE (or the daemon, which builds only after it) and one of LANE_TWO.
LANES=(QUICK ONE TWO LATE)
LANE_QUICK="hygiene silenced whats-new links format"
LANE_ONE="tests"
LANE_TWO="web-types web-build clippy window release"
LANE_LATE="daemon suites"
MEMINFO=${KAGENT_GATE_MEMINFO:-/proc/meminfo} LOWEST_MB=""
MIN_FREE_GB=24 STOP_SECONDS=${KAGENT_GATE_STOP_SECONDS:-10} STOPPED="" GUARD="" ENDED=""
declare -A PLANNED=() QUEUE=() RUNNING=() PID_OF=() SETTLED=()

available_mb() { local key n rest; while read -r key n rest; do [ "$key" = MemAvailable: ] && { echo $((n / 1024)); return; }; done 2>/dev/null <"$MEMINFO"; echo 0; }
enough_memory() { [ "$(available_mb)" -ge $((MIN_FREE_GB * 1024)) ]; }
note_memory() { local mb; mb=$(available_mb); [ -z "$LOWEST_MB" ] || [ "$mb" -lt "$LOWEST_MB" ] && LOWEST_MB=$mb; }
nap() { IFS= read -rt "$1" -u "$NAP_FD"; } # a pause without a program: nothing is ever written to that pipe

# ---- what a step does differently in lanes
# One wrapped command, so the build slot is held from the compile to the end of the run. It begins with "cargo" for the wrapper, which clears a
# build folder that grew too large only before a cargo command; KAGENT_GATE_LANES would forbid that, and nothing uses target/debug yet.
lanes_tests() {
  ( unset KAGENT_GATE_LANES
    wrapped bash -c 'cargo test --workspace --no-run --message-format=json >"$1/compile.json" 2>"$1/compile.err" || exit
      : >"$1/compiled"; exec cargo test --workspace --no-fail-fast --quiet' gate-tests "$WORK" ) >"$WORK/tests.out" 2>&1
  local rc=$?
  if [ -f "$WORK/compile.json" ] && [ ! -f "$WORK/compiled" ]; then compile_errors >>"$WORK/tests.out"; fi
  return $rc
}
compile_errors() { # the compiler's own text out of the JSON lines, each once (the program and its test program report the same error), then cargo's
  python3 - "$WORK/compile.json" <<'PY'
import json, sys
seen = set()
for line in open(sys.argv[1], errors="replace"):
    try:
        text = json.loads(line).get("message", {}).get("rendered")
    except (ValueError, AttributeError):
        text = line  # what a program wrote between the JSON lines
    if text and text not in seen:
        seen.add(text)
        print(text.rstrip("\n") + "\n")
PY
  grep -Ev '^ *(Compiling|Finished|Fresh|Blocking|Downloaded|Downloading) ' "$WORK/compile.err"
}
# The compiler has written the program: its line comes before the test program of the same crate is compiled.
PROGRAM_LINE='^\{"reason":"compiler-artifact",.*"kind":\["bin"\],.*"name":"kagentd",.*"test":false\},.*"executable":"[^"]+"'
program_ready() { # true once this run's tests step has compiled a program that the daemon step may take
  [ -f "$WORK/program.built" ] && return 0
  [ -f "$WORK/program.unfit" ] && return 1
  [ -f "$WORK/compile.json" ] && grep -qE -m1 "$PROGRAM_LINE" "$WORK/compile.json" || return 1
  if daemon_fits >/dev/null; then : >"$WORK/program.built"; return 0; fi
  : >"$WORK/program.unfit"; return 1
}
program_id() { stat -c '%i %Y %s' target/debug/kagentd 2>/dev/null; }

# ---- the scheduler
settled() { [ -z "${PLANNED[$1]:-}" ] || [ -n "${SETTLED[$1]:-}" ]; }
may_start() {
  case "$1" in
    daemon) settled tests || program_ready ;; # a build waits for the end of the tests: cargo's lock, the slots, and no program replaced under a test
    suites) settled web-build ;;
    *) return 0 ;;
  esac
}
others_done() { local s; for s in "${!PLANNED[@]}"; do case "$s" in suites|sweep) ;; *) settled "$s" || return 1 ;; esac; done; }
start_step() { # start_step LANE STEP: in the background, in a process group of its own
  set -m
  ( exec {NAP_FD}>&-; export KAGENT_GATE_STEP=$2; run_step "$2" ) </dev/null >"$WORK/step-$2.shell" 2>&1 &
  set +m
  RUNNING[$1]=$2 PID_OF[$2]=$!
  echo "$!" >"$WORK/pid.$2" # for the guard
}
collect() { # collect LANE: settle the lane's step when it has ended
  local step=${RUNNING[$1]} pid
  pid=${PID_OF[$step]}
  if [ ! -f "$WORK/result.$step" ]; then
    kill -0 "$pid" 2>/dev/null && return 0
    if [ ! -f "$WORK/result.$step" ]; then # it ended between the two looks, or it was killed
      cat "$WORK/step-$step.shell" >>"$WORK/step-$step.log"
      echo "the step ended without a result (it was killed)" >>"$WORK/step-$step.log"
      result "$step" FAIL 0 "ended without a result"
    fi
  fi
  { wait "$pid"; } 2>/dev/null
  rm -f "$WORK/pid.$step"
  SETTLED[$step]=1 RUNNING[$1]=""
}
first_failure() { # the first settled step that failed, in the order of STEPS
  local s word
  for s in "${STEPS[@]}"; do
    [ -n "${SETTLED[$s]:-}" ] && [ -n "${PLANNED[$s]:-}" ] && read -r word <"$WORK/result.$s" && [ "$word" = FAIL ] && { echo "$s"; return; }
  done
}
report_up_to_date() { # the lines whose turn has come: every step before them is settled too
  while [ "$NEXT" -lt "${#ORDER[@]}" ] && [ -n "${SETTLED[${ORDER[$NEXT]}]:-}" ]; do report_step "${ORDER[$NEXT]}"; NEXT=$((NEXT + 1)); done
}


# ---- stopping
marked() { # marked "STEP ...": the processes that these steps of this gate started, also those in a group or a session of their own
  local p pid line mine step; local -a vars
  for p in /proc/[0-9]*; do
    pid=${p#/proc/}; [ "$pid" = "$BASHPID" ] && continue
    vars=(); { mapfile -d '' -t vars <"$p/environ"; } 2>/dev/null || continue
    mine="" step=""
    for line in "${vars[@]}"; do case "$line" in "KAGENT_GATE_ID=$$") mine=1 ;; KAGENT_GATE_STEP=*) step=${line#*=} ;; esac; done
    [ -n "$mine" ] && [ -n "$step" ] && in_list "$step" "$1" && echo "$pid"
  done
}
# below "PID:START ...": those of them that are alive and every process below them, in the same form (START, the start time, tells a pid that was given
# again; empty: any). The marker alone is not enough: a process that forbids being traced, as kagentd does, hides its environment.
below() {
  cat /proc/[0-9]*/stat 2>/dev/null | awk -v roots="$1" '
    { pid = $1; sub(/^.*\) /, ""); if ($1 != "Z") { parent[pid] = $2; start[pid] = $20 } }
    END { n = split(roots, r, " "); m = 0
          for (i = 1; i <= n; i++) { split(r[i], a, ":"); if ((a[1] in start) && (a[2] == "" || a[2] == start[a[1]]) && !(a[1] in seen)) { seen[a[1]]; q[++m] = a[1] } }
          for (i = 1; i <= m; i++) { print q[i] ":" start[q[i]]; for (c in parent) if (parent[c] == q[i] && !(c in seen)) { seen[c]; q[++m] = c } } }' | tr '\n' ' '
}
left_of() { # left_of "STEP ...": updates $known, and $left is the pids that are still there
  local p
  known=$(below "$known"); left=$(marked "$1")
  for p in $known; do left+=" ${p%%:*}"; done
  left=${left//$'\n'/ }
}
stop_steps() { # stop_steps "STEP ...": SIGTERM to each step's process group, up to STOP_SECONDS, then SIGKILL; then the same for what is outside the groups
  local end=$((SECONDS + STOP_SECONDS)) step g alive left told="" groups=() tries known=""
  for step in $1; do [ -n "${PID_OF[$step]:-}" ] && groups+=("${PID_OF[$step]}"); done
  known=$(below "${groups[*]/%/:}")
  for g in "${groups[@]}"; do kill -TERM -- "-$g"; done 2>/dev/null
  while [ "$SECONDS" -lt "$end" ]; do
    alive=""
    for g in "${groups[@]}"; do kill -0 -- "-$g" && alive=1; done 2>/dev/null
    if [ -z "$alive" ]; then # each group had its time to end what it started; what is left did not hear of it
      left_of "$1"
      [ -z "${left// /}" ] && break
      [ -z "$told" ] && { kill -TERM $left 2>/dev/null; told=1; }
    fi
    nap 0.2
  done
  for g in "${groups[@]}"; do kill -KILL -- "-$g"; done 2>/dev/null
  for ((tries = 0; tries < 25; tries++)); do # a process can start another while it is looked for
    left_of "$1"; [ -z "${left// /}" ] && break
    kill -KILL $left 2>/dev/null; nap 0.2
  done
  for g in "${groups[@]}"; do wait "$g"; done 2>/dev/null
}
running_steps() { local lane; for lane in "${LANES[@]}"; do printf '%s ' ${RUNNING[$lane]:-}; done; }
clear_clippy() { rm -rf "${CARGO_TARGET_DIR:-$ROOT/target}/gate-clippy"; } # what a clippy step that was stopped left
stop_lanes() { # the first failure, or the end of the gate: stop what runs
  STOPPED=$(running_steps); STOPPED=${STOPPED%% }
  [ -n "${STOPPED// /}" ] && stop_steps "$STOPPED"
  RUNNING=(); clear_clippy
}
# The steps are not in the gate's own process group, so a SIGKILL to that group (a caller's time limit) does not reach them. The guard, in a group of
# its own too, sees that its parent is gone and stops them. It starts no program while it waits.
guard() {
  local parent f
  while :; do
    nap 1
    read -r _ _ _ parent _ <"/proc/$BASHPID/stat"
    [ "$parent" = "$$" ] || break
  done
  for f in "$WORK"/pid.*; do [ -f "$f" ] && PID_OF[${f##*/pid.}]=$(<"$f"); done
  stop_steps "${STEPS[*]}"
  clear_clippy; rm -rf "$WORK"
}
start_guard() { set -m; guard </dev/null >/dev/null 2>&1 & set +m; GUARD=$!; }
end_guard() { [ -n "$GUARD" ] && { kill -KILL -- "-$GUARD"; wait "$GUARD"; } 2>/dev/null; GUARD=""; }
end_lanes() { # from the gate's EXIT trap: a signal ended it in the middle, or it is done and nothing runs
  [ "$PARALLEL" = 1 ] || return 0
  [ -n "$(running_steps | tr -d ' ')" ] && stop_lanes
  end_guard
}

lane_steps() { # every step of STEPS, in lanes, then the sweep alone
  local step lane list busy stopping=""
  ORDER=() NEXT=0
  mkfifo "$WORK/nap" && exec {NAP_FD}<>"$WORK/nap" || { echo "[gate] cannot make a pipe in $WORK: use --serial-steps" >&2; exit 2; }
  export KAGENT_GATE_LANES=1
  # A signal only leaves a note, which the loop reads: an exit from inside a trap, in the middle of a nap, crashed bash (seen 2026-12-29).
  trap 'ENDED=130' INT; trap 'ENDED=143' TERM HUP
  start_guard
  for step in "${STEPS[@]}"; do
    # A step without a lane would never run, and the gate would pass without it.
    in_list "$step" "$LANE_QUICK $LANE_ONE $LANE_TWO $LANE_LATE sweep" || { echo "[gate] the step '$step' is in no lane of gate_lanes.sh" >&2; exit 2; }
    [ "$step" = "$FROM" ] && SEEN_FROM=1
    [ "$SEEN_FROM" = 0 ] && { NOTRUN+=("$step"); continue; }
    [ "$step" = sweep ] && continue
    PLANNED[$step]=1; ORDER+=("$step")
    left_by_option "$step" && SETTLED[$step]=1
  done
  for lane in "${LANES[@]}"; do
    list=LANE_$lane
    for step in ${!list}; do [ -n "${PLANNED[$step]:-}" ] && [ -z "${SETTLED[$step]:-}" ] && QUEUE[$lane]+="$step "; done
  done
  while :; do
    [ -n "$ENDED" ] && exit "$ENDED" # the EXIT trap stops the lanes
    note_memory; busy=""
    for lane in "${LANES[@]}"; do [ -n "${RUNNING[$lane]:-}" ] && collect "$lane"; done
    if [ "$KEEP" = 0 ] && [ -z "$stopping" ]; then stopping=$(first_failure); [ -n "$stopping" ] && { FAILED=$stopping; stop_lanes; }; fi
    for lane in "${LANES[@]}"; do
      if [ -z "${RUNNING[$lane]:-}" ] && [ -n "${QUEUE[$lane]:-}" ] && [ -z "$stopping" ]; then
        step=${QUEUE[$lane]%% *}
        may_start "$step" && { QUEUE[$lane]=${QUEUE[$lane]#* }; start_step "$lane" "$step"; }
      fi
      [ -n "$stopping" ] && QUEUE[$lane]=""
      [ -n "${RUNNING[$lane]:-}${QUEUE[$lane]:-}" ] && busy=1
    done
    others_done && : >"$WORK/serial.go"
    [ -z "$stopping" ] && report_up_to_date
    [ -z "$busy" ] && break
    nap 0.2
  done
  while [ "$NEXT" -lt "${#ORDER[@]}" ]; do
    step=${ORDER[$NEXT]}; NEXT=$((NEXT + 1))
    if [ -n "${SETTLED[$step]:-}" ]; then report_step "$step"; else NOTRUN+=("$step"); fi
  done
  trap - INT TERM HUP
  [ -n "$ENDED" ] && exit "$ENDED"
  end_guard; exec {NAP_FD}>&-
  left_by_option sweep || run_step sweep
  report_step sweep
}
