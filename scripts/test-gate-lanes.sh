# Sourced by scripts/test-gate.sh, whose helpers it uses (docs/specs/factory.md section 11.2.4): independent steps at the same time. Every step is a
# stand-in that writes its start and its end into a log, so an overlap is read from the times and not from how long the run took.
# Only for sourcing: run alone there is no $work and no mk, a fixture's path comes out empty, and `git -C ""` and `cd ""` act on the repository
# one stands in (this once moved a real branch). So nothing below runs unless test-gate.sh is the one reading it.
if [ "${BASH_SOURCE[0]}" = "$0" ] || [[ ${work:-} != */kagent-gate-selftest.?????? ]] || [ ! -d "${work:-}" ] || ! declare -F mk >/dev/null; then
  echo "${BASH_SOURCE[0]}: only scripts/test-gate.sh reads this file; run scripts/gate.sh instead" >&2
  exit 2
fi
printf 'MemTotal: 64000000 kB\nMemAvailable: 48000000 kB\n' >"$work/mem-plenty"; printf 'MemTotal: 64000000 kB\nMemAvailable: 20000000 kB\n' >"$work/mem-little"
export KAGENT_GATE_MEMINFO="$work/mem-plenty" KAGENT_GATE_STOP_SECONDS=2 # 10 for real; a step that hears no SIGTERM costs all of them
cat >"$work/act" <<'EOF'
#!/bin/bash
# act NAME SECONDS [STATUS]: a stand-in for a step
echo "$(date +%s%N) start $1" >>"$ACT_LOG"; echo "output of $1"; sleep "$2"; echo "$(date +%s%N) end $1" >>"$ACT_LOG"; exit "${3:-0}"
EOF
# A step that hears no SIGTERM and has a child in a session of its own that has lost the gate's marker; both write down their pid.
cat >"$work/deaf" <<'EOF'
#!/bin/bash
trap '' TERM
echo $$ >>"$ACT_LOG.pids"
env -i "$(command -v setsid)" /bin/bash -c 'echo $$ >>"$1.pids"; exec /bin/sleep 300' - "$ACT_LOG" &
echo "$(date +%s%N) start $1" >>"$ACT_LOG"
while :; do sleep 300; done
EOF
chmod +x "$work/act" "$work/deaf"
act() { printf '%s' "$work/act $*"; }
export ACT_LOG="$work/act.log"
lanes() { # lanes DIR ARGS: every step a stand-in, those in the variables of the caller are kept; $out and $rc
  : >"$ACT_LOG"; : >"$ACT_LOG.pids"
  out=$(cd "${1:?}" && shift && KAGENT_GATE_CMD_CLIPPY=${CLIPPY:-$(act clippy 0.5)} KAGENT_GATE_CMD_TESTS=${TESTS:-$(act tests 1.5)} KAGENT_GATE_CMD_WINDOW=${WINDOW:-$(act window 0.3)} \
    KAGENT_GATE_CMD_WEB_TYPES=${WEB_TYPES:-$(act web-types 0.1)} KAGENT_GATE_CMD_WEB_BUILD=${WEB_BUILD:-$(act web-build 0.1)} KAGENT_GATE_CMD_DAEMON=${DAEMON:-$(act daemon 0.1)} \
    KAGENT_GATE_CMD_SUITES=${SUITES:-$(act suites 0.3)} KAGENT_GATE_CMD_RELEASE=${RELEASE:-$(act release 0.5)} bash scripts/gate.sh "$@" 2>&1); rc=$?
}
at() { awk -v w="$1" -v n="$2" '$2 == w && $3 == n { print $1; exit }' "$ACT_LOG"; } # at start|end NAME
before() { [ -n "$1" ] && [ -n "$2" ] && [ "$1" -lt "$2" ]; }
names() { sed -n 's/^\[gate\] \([a-z-]*\) .*/\1/p' <<<"$out" | tr '\n' ' '; }
order="hygiene silenced whats-new links format clippy tests window web-types web-build daemon suites release sweep "
yes() { if "$@"; then echo 0; else echo 1; fi; }
all_gone() { local p; for p in $(cat "$ACT_LOG.pids"); do alive "$p" && return 1; done; return 0; }

# L1. Overlap, and the order of the lines.
d=$(mk l-over); lanes "$d"
check "lanes: a clean tree passes, one line per step in the fixed order" "$([ $rc = 0 ] && [ "$(names)" = "$order" ] && echo 0 || echo 1)" "$out"
check "lanes: clippy and the tests run at the same time" "$(before "$(at start clippy)" "$(at end tests)" && before "$(at start tests)" "$(at end clippy)"; echo $?)" "$(cat "$ACT_LOG")"
check "lanes: the steps of lane 2 never overlap (one build slot)" "$(before "$(at end web-types)" "$(at start web-build)" && before "$(at end web-build)" "$(at start clippy)" && before "$(at end clippy)" "$(at start window)" && before "$(at end window)" "$(at start release)"; echo $?)" "$(cat "$ACT_LOG")"
check "lanes: a daemon that must be built waits for the end of the tests, the suites for the daemon" "$(before "$(at end tests)" "$(at start daemon)" && before "$(at end daemon)" "$(at start suites)"; echo $?)" "$(cat "$ACT_LOG")"
check "lanes: the last line has the time of the run and the lowest memory" "$(grep -qE '^\[gate\] PASSED; .*; [0-9]+ s in all, never less than 45 GB of memory available$' <<<"$(tail -1 <<<"$out")"; echo $?)" "$out"
check "lanes: the time of a step is its own" "$(grep -qE '^\[gate\] clippy +ok +[0-1]s' <<<"$out"; echo $?)" "$out"
lanes "$d" --serial-steps
check "--serial-steps: the same lines in the same order" "$([ $rc = 0 ] && [ "$(names)" = "$order" ] && ! has "$out" 'of memory' && echo 0 || echo 1)" "$out"
check "--serial-steps: one step after another, in the order of the list" "$([ "$(awk '{print $2 ":" $3}' "$ACT_LOG" | tr '\n' ' ')" = "$(for s in clippy tests window web-types web-build daemon suites release; do printf 'start:%s end:%s ' $s $s; done)" ] && echo 0 || echo 1)" "$(cat "$ACT_LOG")"
KAGENT_GATE_MEMINFO="$work/mem-little" lanes "$d"
check "with little memory the steps run one after another, and the last line says so" "$([ $rc = 0 ] && before "$(at end clippy)" "$(at start tests)" && before "$(at end suites)" "$(at start release)" && has "$(tail -1 <<<"$out")" 'one step after another: less than 24 GB of memory was available' && echo 0 || echo 1)" "$out"
KAGENT_GATE_MEMINFO="$work/no-such-file" lanes "$d"
check "memory that cannot be read counts as little" "$([ $rc = 0 ] && has "$out" 'one step after another' && echo 0 || echo 1)" "$out"
lanes "$d" --from tests --without "window,release"
check "lanes: --from and --without" "$([ $rc = 0 ] && [ "$(names)" = "tests window web-types web-build daemon suites release sweep " ] && [ -z "$(at start clippy)$(at start window)" ] && has "$out" 'PASSED; not run: hygiene silenced whats-new links format clippy; left out: window (--without), release (--without); ' && echo 0 || echo 1)" "$out"
lanes "$d" --fast
check "lanes: --fast leaves the release build out" "$([ $rc = 0 ] && [ -z "$(at start release)" ] && has "$out" 'release (--fast)' && echo 0 || echo 1)" "$out"
sed 's/^STEPS=(hygiene/STEPS=(newstep hygiene/' "$repo/scripts/gate.sh" >"$d/scripts/gate.sh"; lanes "$d"
check "a step that is in no lane is refused, never passed over" "$([ $rc = 2 ] && has "$out" "'newstep' is in no lane" && echo 0 || echo 1)" "$out"

# L2. The plants of sections 2 to 6, in lanes.
d=$(mk l-allow); printf '#[%s(dead_code)]\nfn unused() {}\n' "al""low" >"$d/src/extra.rs"; lanes "$d"
check "lanes: a planted allow attribute fails" "$([ $rc = 1 ] && has "$out" 'silenced check at src/extra.rs:1' && has "$out" 'FAILED at silenced; not run: whats-new links format' && has "$out" '[gate] sweep' && echo 0 || echo 1)" "$out"
d=$(mk l-dash); printf '// a note %s here\n' "$(printf '\xe2\x80\x94')" >>"$d/src/lib.rs"; lanes "$d"
check "lanes: a planted em dash fails" "$([ $rc = 1 ] && has "$out" 'em dash at src/lib.rs:2' && has "$out" 'FAILED at hygiene' && echo 0 || echo 1)" "$out"
d=$(mk l-import); CLIPPY="echo '$finding'; exit 101" lanes "$d"
check "lanes: a planted unused import fails" "$([ $rc = 1 ] && has "$out" 'unused import' && has "$out" 'FAILED at clippy' && echo 0 || echo 1)" "$out"
d=$(mk l-leak); TESTS="touch $leak" lanes "$d"; rm -f "$leak"
check "lanes: the sweep still finds a planted file under /tmp" "$([ $rc = 1 ] && has "$out" "$(basename "$leak")" && has "$out" 'FAILED at sweep' && echo 0 || echo 1)" "$out"
TESTS="setsid sleep 120 & sleep 0.2" lanes "$d"; for p in $(awk '/^  [0-9]+ sleep$/{print $1}' <<<"$out"); do kill "$p" 2>/dev/null; done
check "lanes: the sweep still finds a process that outlives its step" "$([ $rc = 1 ] && has "$out" 'still running' && has "$out" 'FAILED at sweep' && echo 0 || echo 1)" "$out"

# L3. A failure in each lane stops the others: here each other lane has a step that hears no SIGTERM and a child in its own session.
d=$(mk l-stop)
check "a step that is stopped has 10 seconds by default" "$(grep -q 'STOP_SECONDS=${KAGENT_GATE_STOP_SECONDS:-10} ' "$repo/scripts/gate_lanes.sh"; echo $?)" ""
stops() { # stops STEP: what must hold after STEP failed
  [ $rc = 1 ] && has "$out" "[gate] FAILED at $1;" && [ "$(grep -c '^output of ' <<<"$out")" -le 1 ] && has "$out" '[gate] sweep      ok' && [ "$(wc -l <"$ACT_LOG.pids")" -ge 2 ] && all_gone
}
WHATS=$KAGENT_GATE_CMD_WHATS_NEW
export KAGENT_GATE_CMD_WHATS_NEW="$(act whats-new 1 1)"; TESTS="$work/deaf tests" CLIPPY="$work/deaf clippy" lanes "$d"; export KAGENT_GATE_CMD_WHATS_NEW=$WHATS
check "a failure in the quick lane stops the others and leaves no process" "$(yes stops whats-new)" "$out"
check "what was stopped or never started is 'not run', what had ended keeps its line" "$(has "$out" 'not run: links format clippy tests window daemon suites release; ' && has "$out" '[gate] web-build  ok'; echo $?)" "$out"
TESTS="$(act tests 1 1)" CLIPPY="$work/deaf clippy" lanes "$d"
check "a failure in lane 1 stops the others and leaves no process" "$(yes stops tests)" "$out"
check "only the first failure's output is printed" "$(has "$out" 'output of tests' && ! has "$out" 'output of web-build'; echo $?)" "$out"
WINDOW="$(act window 0.5 1)" TESTS="$work/deaf tests" lanes "$d"
check "a failure in lane 2 stops the others and leaves no process" "$(yes stops window)" "$out"
SUITES="$(act suites 0.5 1)" TESTS="$(act tests 0.1)" CLIPPY="$work/deaf clippy" lanes "$d"
check "a failure of the suites stops the others and leaves no process" "$(yes stops suites)" "$out"
TESTS="$(act tests 0.3 1)" RELEASE="$(act release 0.1 1)" lanes "$d" --keep-going
check "--keep-going: every lane goes to its end; the first failure in the order of the steps is printed" "$([ $rc = 1 ] && [ "$(names)" = "$order" ] && has "$out" 'FAILED at tests' && [ "$(grep -c ' FAIL ' <<<"$out")" = 2 ] && has "$out" 'output of tests' && ! has "$out" 'output of release' && echo 0 || echo 1)" "$out"
# The gate itself is ended: by SIGTERM, and by a SIGKILL to its whole group, which only the guard can answer.
for sig in TERM KILL; do
  : >"$ACT_LOG"; : >"$ACT_LOG.pids"; mkdir -p "$work/tmp-$sig"
  (cd "${d:?}" && TMPDIR="$work/tmp-$sig" KAGENT_GATE_CMD_TESTS="$work/deaf tests" KAGENT_GATE_CMD_CLIPPY="$work/deaf clippy" exec setsid bash scripts/gate.sh >"$work/killed.out" 2>&1) & bg=$!
  for ((i = 0; i < 100; i++)); do [ "$(wc -l <"$ACT_LOG.pids")" = 4 ] && break; sleep 0.1; done
  g=$(pgrep -f "^bash scripts/gate.sh$" | while read -r p; do [ "$(readlink "/proc/$p/cwd")" = "$d" ] && [ "$(ps -o pgid= -p "$p" | tr -d ' ')" = "$p" ] && [ "$(ps -o sid= -p "$p" | tr -d ' ')" = "$p" ] && echo "$p"; done | head -1)
  if [ "$sig" = KILL ]; then kill -KILL -- "-$g"; else kill -TERM "$g"; fi
  for ((i = 0; i < 250; i++)); do all_gone && [ -z "$(ls -A "$work/tmp-$sig")" ] && break; sleep 0.1; done
  check "a gate ended by SIG$sig leaves no process and no folder" "$([ -n "$g" ] && [ "$(wc -l <"$ACT_LOG.pids")" = 4 ] && all_gone && [ -z "$(ls -A "$work/tmp-$sig")" ] && echo 0 || echo 1)" "gate $g; $(cat "$ACT_LOG.pids" | tr '\n' ' '); $(ls -A "$work/tmp-$sig")"
  { wait "$bg"; } 2>/dev/null; rc=$?
  check "... and the gate's own exit status says the signal" "$([ $rc = $((128 + $(kill -l $sig))) ]; echo $?)" "$rc"
done

# L4. The real tests, daemon and suites steps with a stand-in cargo: the program is ready before the tests end.
mkdir -p "$work/lc"
cat >"$work/lc/cargo" <<'EOF'
#!/bin/bash
# "test --no-run" writes the JSON lines cargo writes: first the program, 2 s later (the test program) the end; "test" runs 3 s.
say() { echo "$(date +%s%N) $1 $2" >>"$ACT_LOG"; }
program() { mkdir -p target/debug; printf '#!/bin/sh\necho "kagentd 0.1.0 commit %s clean"\n' "${FAKE_COMMIT:-$(git rev-parse --short=12 HEAD)}" >target/debug/kagentd.new; chmod +x target/debug/kagentd.new; mv target/debug/kagentd.new target/debug/kagentd; }
case "$*" in
  *--no-run*)
    say start compile
    if [ -n "${FAKE_ERROR:-}" ]; then
      line='{"reason":"compiler-message","message":{"rendered":"error[E0425]: cannot find value `THE_NAME`\n --> src/main.rs:3:5\n"}}'
      echo "$line"; echo "$line"; printf '   Compiling kagentd v0.1.0\nerror: could not compile `kagentd` (bin "kagentd") due to 1 previous error\n' >&2; exit 101
    fi
    program
    [ -n "${FAKE_SILENT:-}" ] || echo '{"reason":"compiler-artifact","target":{"kind":["bin"],"crate_types":["bin"],"name":"kagentd","test":true},"profile":{"test":false},"executable":"/x/target/debug/kagentd","fresh":false}'
    sleep 1; echo '{"reason":"build-finished","success":true}'; say end compile ;;
  test*) say start tests; sleep 2; [ -n "${FAKE_REPLACE:-}" ] && { sleep 1; program; }; echo "test result: ok. 5 passed"; say end tests; exit "${FAKE_TEST_RC:-0}" ;;
  build*) say start build; program; say end build ;;
esac
EOF
printf '#!/bin/sh\nexit 1\n' >"$work/lc/google-chrome"; chmod +x "$work/lc/cargo" "$work/lc/google-chrome"
lane_repo() { # with one suite beside the others and one serial suite, that write into the same log
  local d; d=$(daemon_repo "$1"); local s
  for s in "a-web 1" "live ${2:-0.2}"; do set -- $s; printf 'import os, time\ndef say(w): open(os.environ["ACT_LOG"], "a").write("%%d %%s %s\\n" %% (time.time_ns(), w))\nsay("start"); time.sleep(%s); say("end"); print("1/1 checks")\n' "$1" "$2" >"$d/scripts/test-$1.py"; done
  save "$d" suites >/dev/null; echo "$d"
}
real() { # real DIR ARGS: tests, daemon and suites are the gate's own commands; the other lane lasts until after the tests
  : >"$ACT_LOG"
  out=$(cd "${1:?}" && shift && env -u KAGENT_GATE_CMD_TESTS -u KAGENT_GATE_CMD_DAEMON -u KAGENT_GATE_CMD_SUITES KAGENT_GATE_CMD_RELEASE="$(act release "${RELEASE_SECONDS:-3.5}")" PATH="$work/lc:$PATH" bash scripts/gate.sh --without sweep "$@" 2>&1); rc=$?
}
d=$(lane_repo l-real); real "$d"
check "lanes: the suites start on the program of this run while its test program still compiles" "$([ $rc = 0 ] && has "$out" "$reused" && [ -z "$(at start build)" ] && before "$(at start a-web)" "$(at end compile)" && echo 0 || echo 1)" "$(cat "$ACT_LOG") $out"
check "lanes: the serial suite waits for the tests and for the release build" "$(before "$(at end tests)" "$(at start live)" && before "$(at end release)" "$(at start live)"; echo $?)" "$(cat "$ACT_LOG")"
check "lanes: the tests are counted, and the wait is not on the line of the suites" "$(grep -qE '^\[gate\] tests +ok .*5 tests passed' <<<"$out" && grep -qE '^\[gate\] suites +ok +[0-2]s  ok 2 suites, 2 checks' <<<"$out"; echo $?)" "$out"
FAKE_COMMIT=000000000000 real "$d"
check "lanes: a program of another commit is not taken: it is built after the tests ended" "$([ $rc = 0 ] && ! has "$out" "$reused" && before "$(at end tests)" "$(at start build)" && before "$(at end build)" "$(at start a-web)" && echo 0 || echo 1)" "$(cat "$ACT_LOG") $out"
FAKE_SILENT=1 real "$d"
check "lanes: without the line of the program the suites wait for the end of the tests" "$([ $rc = 0 ] && before "$(at end tests)" "$(at start a-web)" && echo 0 || echo 1)" "$(cat "$ACT_LOG") $out"
FAKE_ERROR=1 real "$d"
check "lanes: a compile error is the compiler's own text, once" "$([ $rc = 1 ] && has "$out" 'FAILED at tests' && [ "$(grep -c 'cannot find value `THE_NAME`' <<<"$out")" = 1 ] && has "$out" ' --> src/main.rs:3:5' && has "$out" 'could not compile' && ! has "$out" '"reason"' && [ -z "$(at start a-web)" ] && echo 0 || echo 1)" "$out"
FAKE_TEST_RC=1 real "$d"
check "lanes: failing tests stop the suites that already run" "$([ $rc = 1 ] && has "$out" 'FAILED at tests' && has "$out" 'suites' && [ -z "$(at start live)" ] && echo 0 || echo 1)" "$(cat "$ACT_LOG") $out"
FAKE_REPLACE=1 RELEASE_SECONDS=0.1 real "$d"
check "lanes: a program that is replaced while the suites run fails them" "$([ $rc = 1 ] && has "$out" 'was replaced while the suites ran' && has "$out" 'FAILED at suites' && echo 0 || echo 1)" "$(cat "$ACT_LOG") $out"
# the build wrapper: at most two at once, and KAGENT_GATE_LANES is set but for the command that uses target/debug first
cat >"$work/lc/wrap" <<'EOF'
#!/bin/bash
echo "$(date +%s%N) lanes=${KAGENT_GATE_LANES:-} dir=${2#CARGO_TARGET_DIR=} $*" | tr '\n' ' ' >>"$ACT_LOG.wrap"; echo >>"$ACT_LOG.wrap"
"$@"
EOF
chmod +x "$work/lc/wrap"; : >"$ACT_LOG.wrap"
KAGENT_GATE_WRAP="$work/lc/wrap" KAGENT_GATE_CMD_CLIPPY="" real "$d"
check "lanes: the tests are one wrapped command that begins with cargo, and the wrapper may clear target/debug before it" "$([ "$(grep -c 'cargo test' "$ACT_LOG.wrap")" = 1 ] && grep -qE ' lanes= .* bash -c cargo test --workspace --no-run' "$ACT_LOG.wrap"; echo $?)" "$(cat "$ACT_LOG.wrap") $out"
check "lanes: clippy has its own build folder, no clearing, and the folder is gone after it" "$(grep -qE " lanes=1 .*CARGO_TARGET_DIR=$d/target/gate-clippy cargo clippy" "$ACT_LOG.wrap" && [ ! -e "$d/target/gate-clippy" ]; echo $?)" "$(cat "$ACT_LOG.wrap") $out"

# L5. SIGTERM to the suites script: the suites end with their children after their traps, none starts any more.
d=$(mk l-term); mkdir -p "$work/term"
printf '#!/usr/bin/env bash\ntrap '"'"'echo ran >"%s/term/trap"; exit 1'"'"' TERM\nsleep 300 & echo $! >"%s/term/child"\nwait\n' "$work" "$work" >"$d/scripts/test-install.sh"
printf 'open("%s/term/late", "w").write("x")\n' "$work" >"$d/scripts/test-z-web.py"
(cd "${d:?}" && exec python3 scripts/gate_suites.py --root "$d" --work "$work/term" --jobs 1 >"$work/term/out" 2>&1) & t=$!
for ((i = 0; i < 100; i++)); do [ -s "$work/term/child" ] && break; sleep 0.1; done
kill -TERM "$t"; wait "$t"; rc=$?
check "SIGTERM to the suites script ends its suites after their traps, and no other starts" "$([ $rc = 143 ] && [ -s "$work/term/trap" ] && [ ! -e "$work/term/late" ] && ! alive "$(cat "$work/term/child")" && echo 0 || echo 1)" "$rc $(cat "$work/term/out")"

# L6. The two voice suites run beside each other, a third serial suite alone after them, and none of the three beside another suite.
d=$(mk l-pair)
for s in live pipeline perf-web a-web; do printf 'import os, time\ndef say(w): open(os.environ["ACT_LOG"], "a").write("%%d %%s %s\\n" %% (time.time_ns(), w))\nsay("start"); time.sleep(0.7); say("end")\n' "$s" >"$d/scripts/test-$s.py"; done
pair() { : >"$ACT_LOG"; out=$(cd "${d:?}" && mkdir -p "$work/pw" && python3 scripts/gate_suites.py --root "$d" --work "$work/pw" --jobs "$1" --serial test-live.py,test-pipeline.py,test-perf-web.py 2>&1); rc=$?; }
alone() { local s; for s in live pipeline a-web; do before "$(at end "$s")" "$(at start perf-web)" || before "$(at end perf-web)" "$(at start "$s")" || return 1; done; before "$(at end a-web)" "$(at start live)" && before "$(at end a-web)" "$(at start pipeline)"; }
pair 4
check "the two voice suites overlap, and the frame suite runs alone" "$([ $rc = 0 ] && before "$(at start live)" "$(at end pipeline)" && before "$(at start pipeline)" "$(at end live)" && alone && echo 0 || echo 1)" "$(cat "$ACT_LOG") $out"
pair 1
check "with one suite at a time the pair runs one after the other" "$([ $rc = 0 ] && alone && before "$(at end live)" "$(at start pipeline)" && echo 0 || echo 1)" "$(cat "$ACT_LOG") $out"
