#!/usr/bin/env bash
# The gate: ONE command that runs every check of the repository in a fixed order (docs/specs/factory.md section 11).
#
#   scripts/gate.sh [--fast] [--from STEP] [--only STEP] [--base REF] [--without STEP,...] [--keep-going] [--list] [--all] [--serial-steps]
#
# One line per step (name, result, time, counts), the whole output of the FIRST failure only, a non-zero exit on any failure, and a last
# line that says what was left out and the time of the whole run. It works on any clone and names no path of a machine. KAGENT_GATE_WRAP (optional) is a command that every
# cargo and pnpm call runs through; its exit status 75 means "try again". KAGENT_GATE_CMD_<STEP> replaces a step's command with a stand-in
# (scripts/test-gate.sh); KAGENT_GATE_SWEEP_IGNORE is a regular expression of names the leak sweep does not count; KAGENT_GATE_SUITE_JOBS (1 to 8)
# is how many suites run at once; KAGENT_GATE_TIMES=FILE keeps each suite's time in FILE. KAGENT_GATE_MEMINFO and KAGENT_GATE_STOP_SECONDS are for
# the gate's own test: another /proc/meminfo, and the seconds a step that is stopped has.
# The Rust steps (clippy, tests, window, release) are left out when no file that they read changed (scripts/gate_rust.py); --all, or
# KAGENT_GATE_ALL=1, runs them whatever changed.
# Independent steps run at the same time (scripts/gate_lanes.sh); --serial-steps, or too little free memory, runs one after another.
set -u -o pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
ROOT=$(git -C "$HERE" rev-parse --show-toplevel 2>/dev/null) || { echo "[gate] not inside a git repository" >&2; exit 2; }
cd "$ROOT" || exit 2

SUITE_JOBS_DEFAULT=8
STEPS=(hygiene silenced whats-new links format clippy tests window web-types web-build daemon suites release sweep)
declare -A WHAT=(
  [hygiene]="git diff --check, and no em dash in an added line"
  [silenced]="no silenced check in an added line (allow, ignore, ts-ignore, eslint-disable, noqa, skip, or-true)"
  [whats-new]="the list of what is new is current, every entry is valid, a feature branch carries its entry (scripts/whats-new.py --check, scripts/test-whats-new.py)"
  [links]="Markdown links lead to paths that exist and are not git-ignored; no added line names an ignored path in backticks (scripts/gate_links.py)"
  [format]="left out: no rustfmt configuration keeps this repository's long-line style"
  [clippy]="cargo clippy --workspace --all-targets, warnings as errors, against scripts/gate-known.txt"
  [tests]="cargo test --workspace --no-fail-fast"
  [window]="the window/ host crate (its own workspace): cargo test and cargo clippy there; left out when the GTK/WebKit headers are missing"
  [web-types]="tsc -b in web/"
  [web-build]="vite build in web/ (a fresh web/dist)"
  [daemon]="cargo build -p kagentd (the debug daemon the suites start), unless the tests step of this run left it"
  [suites]="every scripts/test-*-web.py and the voice suites, several at once (KAGENT_GATE_SUITE_JOBS), on that build and daemon"
  [release]="cargo build --release --workspace"
  [sweep]="the leak sweep: files under /tmp, ports, child processes, worktrees, untracked files that were not there at the start")
declare -A NEEDS=([whats-new]="python3" [links]="python3" [clippy]="cargo python3" [tests]="cargo" [window]="cargo" [daemon]="cargo" [release]="cargo" [web-types]="node pnpm" [web-build]="node pnpm" [suites]="python3 google-chrome ss" [sweep]="ss ps")

FAST=0 FROM="" ONLY="" BASE="${KAGENT_GATE_BASE:-}" WITHOUT="" KEEP=0 LIST=0 SERIAL=0
ALL=${KAGENT_GATE_ALL:-0}
while [ $# -gt 0 ]; do
  case "$1" in
    --fast) FAST=1 ;; --keep-going) KEEP=1 ;; --list) LIST=1 ;; --all) ALL=1 ;; --serial-steps) SERIAL=1 ;;
    --from) FROM=${2:-}; shift ;; --only) ONLY=${2:-}; shift ;; --base) BASE=${2:-}; shift ;; --without) WITHOUT=${2:-}; shift ;;
    -h|--help) sed -n 2,14p "$0"; exit 0 ;;
    *) echo "[gate] unknown option '$1' (see --help)" >&2; exit 2 ;;
  esac
  shift
done
known_step() { local s; for s in "${STEPS[@]}"; do [ "$s" = "$1" ] && return 0; done; return 1; }
for s in "$FROM" "$ONLY" ${WITHOUT//,/ }; do
  [ -n "$s" ] && ! known_step "$s" && { echo "[gate] no step '$s'; the steps are: ${STEPS[*]}" >&2; exit 2; }
done
if [ "$LIST" = 1 ]; then
  for s in "${STEPS[@]}"; do printf '%-10s %s%s\n' "$s" "${WHAT[$s]}" "${NEEDS[$s]:+  (needs: ${NEEDS[$s]})}"; done
  exit 0
fi

WORK=$(mktemp -d "${TMPDIR:-/tmp}/gate-run.XXXXXX") || exit 2
mkdir -p "$WORK/tmp"
cleanup() { end_lanes; pkill -P $$ 2>/dev/null; rm -rf "$WORK"; }
PARALLEL=0 LOW_MEMORY=0
REAL_TMP=${TMPDIR:-/tmp}
export KAGENT_GATE_ID=$$ NODE_DISABLE_COMPILE_CACHE=1 RUSTFLAGS="${RUSTFLAGS:--D warnings}" CARGO_INCREMENTAL=0 RUST_TEST_THREADS="${RUST_TEST_THREADS:-8}"

wrapped() { # run a build command through KAGENT_GATE_WRAP; 75 means another build runs: try again
  local n=0 rc wrap=()
  [ -n "${KAGENT_GATE_WRAP:-}" ] && read -ra wrap <<<"$KAGENT_GATE_WRAP"
  while :; do
    "${wrap[@]}" "$@"; rc=$?
    if [ $rc -eq 75 ] && [ $n -lt 20 ]; then n=$((n + 1)); continue; fi
    return $rc
  done
}

# ---- the base the added lines are counted against
if [ -z "$BASE" ]; then
  for ref in origin/HEAD origin/master origin/main master main; do
    if git rev-parse -q --verify "$ref^{commit}" >/dev/null 2>&1; then BASE=$(git merge-base HEAD "$ref" 2>/dev/null) && break; fi
  done
fi
added_lines() { # FILE<TAB>LINE<TAB>TEXT of every line added against the base, untracked files included
  [ -n "$BASE" ] || return 0
  {
    git diff -U0 --no-color --no-ext-diff "$BASE" --
    git ls-files -o --exclude-standard -z | while IFS= read -r -d '' f; do [ -f "$f" ] && git diff --no-index -U0 --no-color -- /dev/null "$f"; done
  } | awk '/^\+\+\+ /{f=$0; sub(/^\+\+\+ (b\/)?/,"",f); next} /^@@ /{match($0,/\+[0-9]+/); n=substr($0,RSTART+1,RLENGTH-1)+0; next} /^\+/{print f "\t" n "\t" substr($0,2); n++}'
}
need_base() { [ -n "$BASE" ] || { echo "no base to compare with (no master, main or origin branch): pass --base REF"; return 1; }; }

# ---- the steps: each prints its output; the exit status is its result; COUNTS is read after it
step_hygiene() {
  need_base || return 1
  local rc=0 lines
  git diff --check "$BASE" -- || rc=1
  lines=$(added_lines | grep -F "$(printf '\xe2\x80\x94')")
  if [ -n "$lines" ]; then echo "$lines" | awk -F'\t' '{print "em dash at " $1 ":" $2 ": " $3}'; echo "use a hyphen (-), never the em dash character"; rc=1; fi
  COUNTS="$(added_lines | grep -c .) added lines"
  return $rc
}
step_silenced() {
  need_base || return 1
  # The patterns are written in pieces so this file does not hold the words it forbids.
  local al="al""low" ig="ig""nore" ex="ex""pect" sk="sk""ip" dis="dis""able" tr="tr""ue"
  local rs="#!?\[[^]]*(\b($al|$ex)\(|\b$ig\b)"
  local ts="@ts-($ig|$ex-error|nocheck)|(eslint|oxlint)-$dis|\.$sk\(|\bx(it|describe)\("
  local py="no""qa|type: $ig|pytest\.(mark\.)?$sk|unittest\.$sk|\.$sk""Test\(|pragma: no cover"
  local any="\|\| $tr|\|\| :( |\$)"
  local all hits
  all=$(added_lines | grep -Ev '^[^	]*\.md	|^plans/')
  hits=$( { echo "$all" | grep -E '^[^	]+\.rs	' | grep -E "$rs"; echo "$all" | grep -E '^[^	]+\.(ts|tsx|js|jsx|mjs)	' | grep -E "$ts"
            echo "$all" | grep -E '^[^	]+\.py	' | grep -E "$py"; echo "$all" | grep -E '^[^	]+\.(rs|ts|tsx|js|py|sh|yml|yaml)	' | grep -E "$any"; } | sort -u)
  COUNTS="$(grep -c . <<<"$all") added lines"
  [ -z "$hits" ] && return 0
  echo "$hits" | awk -F'\t' '{print "silenced check at " $1 ":" $2 ": " $3}'
  echo
  echo "A failing check is fixed at its cause, never silenced, skipped or loosened. Fix the cause."
  echo "If it cannot be fixed in 3 tries, STOP and ask the owner: name the check, the exact error and 2 or 3 options."
  return 1
}
# docs/specs/whats-new.md section 8. A tree without docs/whats-new (a branch below the one that brought it) is not checked, and says so; a tree with
# the folder needs all of its scripts, so there is never a half check.
step_whats_new() {
  if [ ! -d docs/whats-new ]; then echo "no docs/whats-new in this tree: nothing to check"; COUNTS="no docs/whats-new in this tree"; return 0; fi
  local f
  for f in scripts/whats-new.py scripts/whats_new_entries.py scripts/test-whats-new.py scripts/test-whats-new-entries.py scripts/test-whats-new-shipped.py; do
    [ -f "$f" ] || { echo "docs/whats-new is in this tree but $f is not: the check cannot run half"; return 1; }
  done
  need_base || return 1
  local out rc=0
  out=$(python3 scripts/whats-new.py --check --base "$BASE" 2>&1) || rc=1
  echo "$out"
  [ $rc = 0 ] || return 1
  local t n=0
  : >"$WORK/whats-new-tests.out"
  for t in test-whats-new.py test-whats-new-entries.py test-whats-new-shipped.py; do
    python3 "scripts/$t" >>"$WORK/whats-new-tests.out" 2>&1 || { cat "$WORK/whats-new-tests.out"; return 1; }
  done
  n=$(grep -Eo '^Ran [0-9]+ tests' "$WORK/whats-new-tests.out" | awk '{s+=$2} END{print s}')
  COUNTS="$(sed 's/^whats-new: //' <<<"$out"), $n script tests"
}
step_links() {
  need_base || return 1
  local rc=0
  python3 "$HERE/gate_links.py" --base "$BASE" >"$WORK/links.out" 2>&1 || rc=1
  cat "$WORK/links.out"
  python3 "$HERE/gate_rust.py" --root "$ROOT" --check >"$WORK/rust-reads.out" 2>&1 || { cat "$WORK/rust-reads.out"; rc=1; }
  [ $rc = 0 ] && COUNTS=$(tail -n 1 "$WORK/links.out")
  return $rc
}
step_format() { echo "left out: ${WHAT[format]}"; return 3; }
step_clippy() {
  local var=KAGENT_GATE_CMD_CLIPPY rc own=() dir="${CARGO_TARGET_DIR:-$ROOT/target}/gate-clippy"
  [ "$PARALLEL" = 1 ] && own=(env CARGO_TARGET_DIR="$dir") # cargo locks a build folder, and the tests step holds the usual one
  if [ -n "${!var:-}" ]; then bash -c "${!var}" >"$WORK/clippy.json" 2>"$WORK/clippy.err"; rc=$?
  else wrapped "${own[@]}" cargo clippy --workspace --all-targets --message-format=json -- --cap-lints warn >"$WORK/clippy.json" 2>"$WORK/clippy.err"; rc=$?; fi
  [ "$PARALLEL" = 1 ] && rm -rf "$dir"
  python3 "$HERE/gate_clippy.py" "$WORK/clippy.json" "$HERE/gate-known.txt" $rc >"$WORK/clippy.out" 2>&1; local py=$?
  grep -q 'no finding' "$WORK/clippy.out" && grep -Ev '^ *(Compiling|Checking|Finished)' "$WORK/clippy.err" | tail -n 40
  if [ $py = 0 ]; then COUNTS=$(tail -n 1 "$WORK/clippy.out"); else cat "$WORK/clippy.out"; COUNTS="findings that are not allowed"; fi
  return $py
}
# The sandbox's escape tests (tests/sandbox) run for real when bubblewrap works here: KAGENT_IT_SANDBOX=1 makes a missing sandbox a
# failure of those tests instead of a quiet "NOT RUN". Without it they are left out, and the last line says why. KAGENT_GATE_BWRAP
# (optional) names the program to probe (the gate's own test gives stand-ins).
sandbox_probe() {
  local b="${KAGENT_GATE_BWRAP:-bwrap}"
  command -v "$b" >/dev/null 2>&1 || { echo "bubblewrap (bwrap) is not installed"; return 1; }
  "$b" --ro-bind / / --unshare-pid --unshare-net true >/dev/null 2>"$WORK/bwrap.err" || { echo "bwrap does not run here: $(head -c 200 "$WORK/bwrap.err" | tr '\n' ' ')"; return 1; }
}
# $WORK/program.built: the real command of the tests step compiled the program in this run, so the daemon step may take it (factory.md 11.2.2). One
# step after another it is there when the tests passed; in lanes as soon as the compiler has written the program.
step_tests() {
  local rc idle=0
  # A test that needs a newer git than this one ends at once and writes itself down here (factory.md 11.2.5): it is not counted as passed.
  export KAGENT_TESTS_NOT_RUN="$WORK/tests.notrun"
  if [ "$PARALLEL" = 1 ]; then lanes_tests; else wrapped cargo test --workspace --no-fail-fast --quiet >"$WORK/tests.out" 2>&1; fi; rc=$?
  cat "$WORK/tests.out"
  [ -f "$WORK/tests.notrun" ] && idle=$(grep -c . "$WORK/tests.notrun")
  COUNTS="$(grep -Eo '[0-9]+ passed' "$WORK/tests.out" | awk -v idle="$idle" '{s+=$1} END{print s-idle}') tests passed"
  [ "$idle" = 0 ] || COUNTS="$COUNTS, $idle cannot run here"
  [ $rc = 0 ] && : >"$WORK/program.built"
  return $rc
}
# The window crate is a workspace of its own (Tauri needs the GTK and WebKit development headers, which the daemon's workspace must not). Without
# the headers it cannot be built here: the step is "left out" and says why (exit 3 and the reason in $WORK/left.reason).
step_window() {
  local missing=""
  if ! command -v pkg-config >/dev/null 2>&1; then missing="pkg-config was not found, so the GTK and WebKit development headers cannot be checked"
  else
    local lib
    for lib in gtk+-3.0 webkit2gtk-4.1 javascriptcoregtk-4.1 libsoup-3.0; do
      pkg-config --exists "$lib" 2>/dev/null || { missing="the development headers of $lib are missing (GTK and WebKitGTK)"; break; }
    done
  fi
  if [ -n "$missing" ]; then echo "left out: $missing"; printf '%s' "$missing" >"$WORK/left.reason"; return 3; fi
  ( cd window || exit 1
    wrapped cargo test --quiet >"$WORK/window-test.out" 2>&1; rc=$?
    cat "$WORK/window-test.out"; [ $rc = 0 ] || exit $rc
    wrapped cargo clippy --all-targets -- -D warnings ) || return $?
  COUNTS="$(grep -Eo '[0-9]+ passed' "$WORK/window-test.out" | awk '{s+=$1} END{print s+0}') tests passed, clippy clean"
}
step_web_types() { ( cd web && wrapped pnpm exec tsc -b ); }
step_web_build() { ( cd web && wrapped pnpm exec vite build ) 2>&1 | tail -n 40; return "${PIPESTATUS[0]}"; }
daemon_fits() { # the program under target/debug is this commit's, as far as it can say
  # Another build folder: cargo's program is not the one under target/debug. -x: a build wrapper may have cleared the folder since the tests.
  local bin=target/debug/kagentd head version
  [ -z "${CARGO_TARGET_DIR:-}${CARGO_BUILD_TARGET_DIR:-}" ] && [ -x "$bin" ] || return 1
  head=$(git rev-parse HEAD 2>/dev/null) && version=$("$bin" --version 2>/dev/null) && echo "$version"
  [ -n "$head" ] && [[ "${version:-}" == *" commit ${head:0:12} "* ]]
}
step_daemon() {
  if [ -f "$WORK/program.built" ] && daemon_fits; then COUNTS="the program the tests step built"; return 0; fi
  # Nothing uses target/debug now: the wrapper may clear it when it grew too large (factory.md 11.2.4).
  ( unset KAGENT_GATE_LANES; wrapped cargo build -p kagentd )
}
step_release() { wrapped cargo build --release --workspace; }
step_suites() {
  # The voice suites wait on the clock (a pause of 1.5 s, an open call): beside another suite their `return` scenario failed 3 runs of 3, alone 3 of 3 passed.
  # Beside each other they pass (gate_suites.py, PAIRS).
  # test-perf-web.py measures frames: they drop when the machine is busy (seen 2026-12-28), so it runs alone too.
  # "Alone" is beside test-install.sh only, which mostly waits and is as long as all the others together (gate_suites.py, BESIDE_SERIAL).
  local changed=() all=() after=() program="" serial="test-live.py,test-pipeline.py,test-perf-web.py" jobs="${KAGENT_GATE_SUITE_JOBS:-$SUITE_JOBS_DEFAULT}"
  if ! [[ $jobs =~ ^[1-8]$ ]]; then echo "KAGENT_GATE_SUITE_JOBS must be a number from 1 to 8, not '$jobs'."; COUNTS="bad KAGENT_GATE_SUITE_JOBS"; return 1; fi
  [ "$KEEP" = 1 ] && all=(--all-failed)
  [ "$PARALLEL" = 1 ] && { after=(--serial-after "$WORK/serial.go"); program=$(program_id); }
  if [ "$FAST" = 1 ]; then
    { git diff --name-only "${BASE:-HEAD}" --; git ls-files -o --exclude-standard; } >"$WORK/changed.txt"
    changed=(--changed "$WORK/changed.txt")
  fi
  TMPDIR="$WORK/tmp" python3 "$HERE/gate_suites.py" --root "$ROOT" --work "$WORK" --jobs "$jobs" --serial "$serial" "${all[@]}" "${changed[@]}" "${after[@]}" >"$WORK/suites.out" 2>&1; local rc=$?
  cat "$WORK/suites.out" | grep -v '^suite .*: ok '
  COUNTS=$(grep '^SUITES ' "$WORK/suites.out" | sed 's/^SUITES //' | cut -c1-60)
  COUNTS="$COUNTS, $jobs at once"
  if [ "$PARALLEL" = 1 ] && [ "$(program_id)" != "$program" ]; then
    echo "target/debug/kagentd was replaced while the suites ran: they did not all test the same program. Run the gate again, and change nothing under crates/ meanwhile."
    COUNTS="$COUNTS, the daemon was replaced meanwhile"; rc=1
  fi
  if [ -n "${KAGENT_GATE_TIMES:-}" ] && ! sed -n '/^suite /p' "$WORK/suites.out" >"$KAGENT_GATE_TIMES"; then COUNTS="$COUNTS, the suite times were not written"; fi
  return $rc
}

# ---- the leak sweep: what was there at the start (taken now) against what is there at the end
# The names a browser or a runtime makes in /tmp on its own (the owner's own browser makes them too), and the work folder of another gate
# that runs at the same time: never counted.
SWEEP_NOISE='^(\.?com\.google\.Chrome\.|\.?org\.chromium\.|node-compile-cache$|gate-run\.)'
snap_tmp() { { ls -A /tmp; [ "$REAL_TMP" != /tmp ] && ls -A "$REAL_TMP"; } 2>/dev/null | grep -Ev "^$(basename "$WORK")\$|$SWEEP_NOISE" | LC_ALL=C sort -u; }
snap_trees() { git worktree list --porcelain 2>/dev/null | grep '^worktree ' | LC_ALL=C sort; }
snap_untracked() { git status --porcelain -uall 2>/dev/null | grep '^??' | cut -c4- | LC_ALL=C sort; }
fresh() { LC_ALL=C comm -13 "$1" <(LC_ALL=C sort -u); }
snapshot() { snap_tmp >"$WORK/s.tmp"; snap_trees >"$WORK/s.trees"; snap_untracked >"$WORK/s.untracked"; }
# Every process that carries this gate's marker (children, and orphans a step left behind), read without starting a program.
descendants() {
  local p pid line comm; local -a vars
  for p in /proc/[0-9]*; do
    pid=${p#/proc/}; [ "$pid" = "$$" ] || [ "$pid" = "$BASHPID" ] && continue
    vars=(); { mapfile -d '' -t vars <"$p/environ"; } 2>/dev/null || continue
    for line in "${vars[@]}"; do
      if [ "$line" = "KAGENT_GATE_ID=$$" ]; then comm=""; read -r comm <"$p/comm" 2>/dev/null; echo "$pid $comm"; break; fi
    done
  done
}
# The listening ports (and the process) of what carries this gate's marker; a port of some other program is not this gate's.
held_ports() {
  local pids; pids=$(descendants | awk '{print $1}')
  [ -n "$pids" ] || return 0
  ss -ltnpH 2>/dev/null | awk -v list="$pids" 'BEGIN { n = split(list, a, "\n"); for (i = 1; i <= n; i++) want[a[i]] = 1 } { if (match($0, /pid=[0-9]+/)) { pid = substr($0, RSTART + 4, RLENGTH - 4); if (pid in want) print $4 " (pid " pid ")" } }'
}
step_sweep() {
  local ign="${KAGENT_GATE_SWEEP_IGNORE:-^$}" bad=0 new
  new=$(snap_tmp | fresh "$WORK/s.tmp" | grep -Ev "$ign"); [ -n "$new" ] && { echo "left under /tmp:"; echo "$new" | sed 's/^/  /'; bad=1; }
  new=$(held_ports); [ -n "$new" ] && { echo "listening ports held by processes of the gate:"; echo "$new" | sed 's/^/  /'; bad=1; }
  new=$(descendants); new=$(grep -Ev ' (ps|awk|sort|comm|grep|sed|cut|cat|tee|wc|ls)$' <<<"$new"); [ -n "$new" ] && { echo "processes of the gate that are still running (pid name):"; echo "$new" | sed 's/^/  /'; bad=1; }
  new=$(snap_trees | fresh "$WORK/s.trees"); [ -n "$new" ] && { echo "worktrees that were not there at the start:"; echo "$new" | sed 's/^/  /'; bad=1; }
  new=$(snap_untracked | fresh "$WORK/s.untracked"); [ -n "$new" ] && { echo "untracked files that were not there at the start:"; echo "$new" | sed 's/^/  /'; bad=1; }
  # Suites that were stopped did not clean up after themselves; their folder goes with the gate's own.
  new=""; in_list suites "$STOPPED" || new=$(ls -A "$WORK/tmp" 2>/dev/null | grep -Ev "$SWEEP_NOISE|-shots$"); [ -n "$new" ] && { echo "left in the gate's own temporary folder (the TMPDIR of the suites):"; echo "$new" | sed 's/^/  /'; bad=1; }
  [ $bad = 1 ] && echo "Remove what the check left behind (the gate never deletes it for you), then run the gate again. A name another program made meanwhile can be named in KAGENT_GATE_SWEEP_IGNORE."
  [ $bad = 1 ] && [ -n "${STOPPED// /}" ] && echo "These steps were stopped by the first failure and may have left some of it: $STOPPED"
  if [ $bad = 0 ]; then COUNTS="nothing left"; else COUNTS="left behind: see above"; fi
  return $bad
}

# ---- the Rust steps are left out when the change holds no file they read (docs/specs/factory.md section 11.2.1). RUST_LEFT is the reason, and
# stays empty, so that every step runs, unless gate_rust.py says in its own words that it is sure. A step named in --only always runs.
RUST_STEPS="clippy,tests,window,release" RUST_LEFT="" RUST_SCAN=0
rust_unread() {
  local out rc first='^UNREAD ([0-9a-f]{12}) [1-9][0-9]*$'
  [ "$ALL" = 0 ] && [ -z "$ONLY" ] && [ -n "$BASE" ] || return 0
  out=$(python3 "$HERE/gate_rust.py" --root "$ROOT" --base "$BASE" 2>/dev/null); rc=$?
  [ $rc = 0 ] && [[ "${out%%$'\n'*}" =~ $first ]] || return 0
  RUST_LEFT="no file a Rust step reads changed against ${BASH_REMATCH[1]}"
  [[ "$out" == *$'\nSCAN' ]] && RUST_SCAN=1
  return 0
}
# One test reads web/src (no address with the token in it): it runs alone when the rest of the tests step is left out.
token_scan() {
  if [ -n "${KAGENT_GATE_CMD_TOKEN_SCAN:-}" ]; then bash -c "$KAGENT_GATE_CMD_TOKEN_SCAN"; return; fi
  # Its file uses the standard library only, so rustc alone builds it in a second; through cargo the whole daemon is compiled again (217 s).
  wrapped env CARGO_MANIFEST_DIR="$ROOT/crates/kagentd" rustc --test --edition 2021 -D warnings -o "$WORK/token-scan" "$ROOT/crates/kagentd/tests/no_token_address.rs" || return 1
  "$WORK/token-scan" || return 1
}
leave_out_rust() { # leave_out_rust STEP: its result, or the failure of the scan
  local t0=$SECONDS why=$RUST_LEFT
  if [ "$1" = tests ] && [ "$RUST_SCAN" = 1 ]; then
    if ! token_scan >"$WORK/step-$1.log" 2>&1; then
      result "$1" FAIL $((SECONDS - t0)) "the scan of web/src for an address with the token (no_token_address)"
      return 0
    fi
    why+="; the token scan of web/src ran"
  fi
  result "$1" "left out" $((SECONDS - t0)) "$why" "$RUST_MARK"
}

# ---- running
. "$HERE/gate_lanes.sh"
trap cleanup EXIT
in_list() { local x; for x in ${2//,/ }; do [ "$x" = "$1" ] && return 0; done; return 1; }
missing_tool() { local t; for t in ${NEEDS[$1]:-}; do command -v "$t" >/dev/null 2>&1 || { echo "$t"; return 0; }; done; return 1; }
fmt_line() { printf '[gate] %-10s %-8s %5ss  %s\n' "$1" "$2" "$3" "$4"; }

# A step writes its result to $WORK/result.STEP: the word, the seconds, the counts, and what the last line says was left out (RUST_MARK: the step is
# one of the Rust steps that nothing changed for). report_step prints it, so the lines keep the order of STEPS whatever ended first.
RUST_MARK="@rust"
result() { # result STEP WORD SECONDS COUNTS [LEFT OUT]
  printf '%s\n' "$2" "$3" "$4" "${5:-}" >"$WORK/result.$1.new" && mv "$WORK/result.$1.new" "$WORK/result.$1"
}
# What needs no run: the step is named in --without, or --fast leaves it out.
left_by_option() {
  if in_list "$1" "$WITHOUT"; then result "$1" "left out" 0 "named in --without" "$1 (--without)"; return 0; fi
  if [ "$FAST" = 1 ] && [ "$1" = release ]; then result "$1" "left out" 0 "--fast" "release (--fast)"; return 0; fi
  return 1
}
run_step() { # run_step STEP: its output goes to $WORK/step-STEP.log, its result to $WORK/result.STEP
  local step=$1 var log="$WORK/step-$1.log" t0=$SECONDS rc sbx="" tool secs reason idle
  if [ -n "$RUST_LEFT" ] && in_list "$step" "$RUST_STEPS"; then leave_out_rust "$step"; return; fi
  var="KAGENT_GATE_CMD_$(echo "${step//-/_}" | tr a-z A-Z)"
  COUNTS=""; [ "$step" = window ] && rm -f "$WORK/left.reason"
  if [ "$step" = tests ]; then
    if sbx=$(sandbox_probe); then export KAGENT_IT_SANDBOX=1; sbx=""; else unset KAGENT_IT_SANDBOX; fi
  fi
  if [ "$step" != format ] && [ -z "${!var:-}" ] && tool=$(missing_tool "$step"); then
    printf 'cannot run here: %s was not found. Install it, or leave this step out by name: scripts/gate.sh --without %s\n' "$tool" "$step" >"$log"; rc=1
  elif [ -n "${!var:-}" ] && [ "$step" != clippy ]; then
    if [ "$step" = suites ]; then TMPDIR="$WORK/tmp" bash -c "${!var}" >"$log" 2>&1; rc=$?; else bash -c "${!var}" >"$log" 2>&1; rc=$?; fi
    COUNTS="stand-in command"
  else
    "step_${step//-/_}" >"$log" 2>&1; rc=$?
  fi
  secs=$((SECONDS - t0))
  [ "$step" = suites ] && [ -f "$WORK/waited" ] && secs=$((secs - $(cat "$WORK/waited"))) # what the serial suites waited for the other steps
  # "Left out" needs the reason of this very run of the step: another command that happens to exit 3 (a stand-in, a failing tool) is a failure.
  reason=""; [ "$step" = window ] && reason=$(cat "$WORK/left.reason" 2>/dev/null)
  idle="" # what this machine cannot run of a step that passed: the last line names it
  if [ "$step" = suites ]; then idle=$(cat "$WORK/suites.notrun" 2>/dev/null)
  elif [ "$step" = tests ] && [ -s "$WORK/tests.notrun" ]; then idle=$(cut -f1 "$WORK/tests.notrun" | sort | uniq -c | awk '{n=$1; $1=""; printf "%s%s tests that need%s", (NR>1 ? " and " : ""), n, $0}'); fi
  if [ "$step" = format ] && [ $rc = 3 ]; then result "$step" "left out" "$secs" "no rustfmt configuration keeps the style" "format (no rustfmt configuration keeps this repository's style)"
  elif [ "$step" = window ] && [ $rc = 3 ] && [ -n "$reason" ]; then result "$step" "left out" "$secs" "$reason" "window ($reason)"
  elif [ $rc = 0 ] && [ -n "$sbx" ]; then result "$step" ok "$secs" "${COUNTS:+$COUNTS, }the sandbox tests left out" "the sandbox tests ($sbx)${idle:+, $idle}"
  elif [ $rc = 0 ]; then result "$step" ok "$secs" "$COUNTS" "$idle"
  else result "$step" FAIL "$secs" "${COUNTS:-see below}"; fi
}
report_step() { # report_step STEP: its line; the whole output of the first failure, and of a sweep that failed after another step did
  local word secs counts left
  { IFS= read -r word; IFS= read -r secs; IFS= read -r counts; IFS= read -r left; } <"$WORK/result.$1"
  fmt_line "$1" "$word" "$secs" "$counts"
  if [ "$left" = "$RUST_MARK" ]; then RUST_OUT+=("$1"); elif [ -n "$left" ]; then LEFT+=("$left"); fi
  [ "$word" = FAIL ] || return 0
  if [ -z "$FAILED" ] || [ "$FAILED" = "$1" ]; then FAILED=$1; cat "$WORK/step-$1.log"; elif [ "$1" = sweep ]; then cat "$WORK/step-$1.log"; fi
}

serial_steps() { # one step after another, in the order of STEPS
  local step
  for step in "${STEPS[@]}"; do
    [ "$step" = "$FROM" ] && SEEN_FROM=1
    [ -n "$ONLY" ] && [ "$step" != "$ONLY" ] && continue
    [ "$SEEN_FROM" = 0 ] && { NOTRUN+=("$step"); continue; }
    if ! left_by_option "$step"; then
      if [ -n "$FAILED" ] && [ "$KEEP" = 0 ] && [ "$step" != sweep ]; then NOTRUN+=("$step"); continue; fi
      run_step "$step"
    fi
    report_step "$step"
  done
}

snapshot
rust_unread
LEFT=() RUST_OUT=() NOTRUN=() FAILED="" SEEN_FROM=0
[ -z "$FROM" ] && SEEN_FROM=1
if [ "$SERIAL" = 0 ] && [ -z "$ONLY" ]; then if enough_memory; then PARALLEL=1; else LOW_MEMORY=1; fi; fi
if [ "$PARALLEL" = 1 ]; then lane_steps; else serial_steps; fi

if [ -n "$FAILED" ]; then
  line="[gate] FAILED at $FAILED"
else
  line="[gate] PASSED"
fi
[ ${#NOTRUN[@]} -gt 0 ] && line+="; not run: ${NOTRUN[*]}"
[ ${#RUST_OUT[@]} -gt 0 ] && LEFT+=("${RUST_OUT[*]} ($RUST_LEFT; --all runs them)")
[ ${#LEFT[@]} -gt 0 ] && line+="; left out: $(IFS=,; echo "${LEFT[*]}" | sed 's/,/, /g')"
[ "$LOW_MEMORY" = 1 ] && line+="; one step after another: less than $MIN_FREE_GB GB of memory was available"
line+="; $SECONDS s in all"
[ "$PARALLEL" = 1 ] && line+=", never less than $((LOWEST_MB / 1024)) GB of memory available"
echo "$line"
[ -z "$FAILED" ]
