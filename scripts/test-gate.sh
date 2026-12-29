#!/usr/bin/env bash
# The gate's own test (docs/specs/factory.md section 11.8): a temporary git repository with a copy of scripts/gate.sh and stand-in commands for
# the steps that need cargo, node or a browser. The steps hygiene, silenced, links and sweep run for real. Plants, one at a time: a Rust allow
# attribute, a failing test, an unused import, an em dash, a broken Markdown link, a leftover file under /tmp. No cargo, no browser, no network; about three minutes.
set -u
repo="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/kagent-gate-selftest.XXXXXX")"
leak="/tmp/kagent-gate-selftest-leak-$$"
trap 'rm -rf "$work" "$leak"' EXIT
pass=0 fail=0
ok() { pass=$((pass + 1)); }
bad() { fail=$((fail + 1)); echo "FAIL $1"; [ -n "${2:-}" ] && echo "$2" | sed 's/^/    /' | head -n 25; }
check() { # name, condition result (0 = ok), output
  if [ "$2" = 0 ]; then ok; else bad "$1" "$3"; fi
}
has() { grep -qF -- "$2" <<<"$1"; }

# Names the sweep must not count: everything in a shared /tmp that is not this test's own (a regex of "not starting with" the prefix).
prefix="kagent-gate-selftest"
ignore="^("
for ((i = 0; i < ${#prefix}; i++)); do ignore+="${prefix:0:i}[^${prefix:i:1}]|"; done
ignore="${ignore%|})"
unset TMPDIR KAGENT_GATE_SUITE_JOBS KAGENT_GATE_ALL CARGO_TARGET_DIR CARGO_BUILD_TARGET_DIR KAGENT_GATE_TIMES

mk() { # a fresh repository with the gate copied in and one commit on master
  local d="$work/$1"
  mkdir -p "$d/scripts" "$d/src"
  cp "$repo/scripts/gate.sh" "$repo/scripts/gate_clippy.py" "$repo/scripts/gate_suites.py" "$repo/scripts/gate_links.py" "$repo/scripts/gate_rust.py" "$repo/scripts/gate_lanes.sh" "$d/scripts/"
  : >"$d/scripts/gate-known.txt"
  echo 'fn main() {}' >"$d/src/lib.rs"
  git -C "$d" init -q -b master && git -C "$d" add -A && git -C "$d" -c user.name=t -c user.email=t@t commit -qm base
  echo "$d"
}
# Stand-ins: every step that needs a toolchain passes.
export KAGENT_GATE_CMD_WHATS_NEW="true" KAGENT_GATE_CMD_CLIPPY="true" KAGENT_GATE_CMD_TESTS="echo 'test result: ok. 7 passed'" KAGENT_GATE_CMD_WINDOW=true KAGENT_GATE_CMD_WEB_TYPES=true KAGENT_GATE_CMD_WEB_BUILD=true KAGENT_GATE_CMD_DAEMON=true KAGENT_GATE_CMD_SUITES=true KAGENT_GATE_CMD_RELEASE=true
export KAGENT_GATE_SWEEP_IGNORE="$ignore"
# A bubblewrap stand-in that works: the sandbox tests "run" (section 9b changes it).
mkdir -p "$work/sbx"; printf '#!/bin/sh\nexit 0\n' >"$work/sbx/bwrap-ok"; printf '#!/bin/sh\necho "setting up uid map: Permission denied" >&2; exit 1\n' >"$work/sbx/bwrap-broken"; chmod +x "$work/sbx/bwrap-ok" "$work/sbx/bwrap-broken"
export KAGENT_GATE_BWRAP="$work/sbx/bwrap-ok"
# One step after another: these sections are about each step's own meaning and the lines in their order. The lanes have test-gate-lanes.sh.
gate() { (cd "$1" && shift && bash scripts/gate.sh --serial-steps "$@" 2>&1); }

# 1. A clean tree passes; one line per step; the last line says what was left out.
d=$(mk clean); out=$(gate "$d"); rc=$?
check "a clean tree passes" "$rc" "$out"
check "one line per step, the last line names what was left out" "$([ "$(grep -c '^\[gate\] ' <<<"$out")" = 15 ] && has "$out" '[gate] PASSED; left out: format' && echo 0 || echo 1)" "$out"

# 2. A planted allow attribute.
d=$(mk allow); printf '#[%s(dead_code)]\nfn unused() {}\n' "al""low" >"$d/src/extra.rs"; out=$(gate "$d"); rc=$?
check "a planted allow attribute fails" "$([ $rc = 1 ] && has "$out" 'silenced check at src/extra.rs:1' && has "$out" 'STOP and ask the owner' && has "$out" 'FAILED at silenced' && echo 0 || echo 1)" "$out"
check "the steps after the first failure are not run (and the sweep still is)" "$(has "$out" 'not run: whats-new links format clippy tests' && has "$out" '[gate] sweep' && echo 0 || echo 1)" "$out"

# 3. A planted failing test: the whole output once, an exit status that is not 0.
d=$(mk test); out=$(KAGENT_GATE_CMD_TESTS="echo THE-FAILING-TEST; exit 1" gate "$d"); rc=$?
check "a planted failing test fails" "$([ $rc = 1 ] && has "$out" '[gate] tests' && has "$out" 'FAIL' && [ "$(grep -c THE-FAILING-TEST <<<"$out")" = 1 ] && has "$out" 'FAILED at tests' && echo 0 || echo 1)" "$out"

# 4. A planted unused import: a finding that is not in the known file fails; a known one passes; a stale entry fails.
d=$(mk import)
finding='{"reason":"compiler-message","message":{"level":"error","code":{"code":"unused_imports"},"message":"unused import: `std::fs`","spans":[{"is_primary":true,"file_name":"src/lib.rs","line_start":1,"column_start":5}],"rendered":"error: unused import: `std::fs`\n --> src/lib.rs:1:5\n"}}'
out=$(KAGENT_GATE_CMD_CLIPPY="echo '$finding'; exit 101" gate "$d"); rc=$?
check "a planted unused import fails" "$([ $rc = 1 ] && has "$out" 'unused import' && has "$out" 'not in' && has "$out" 'FAILED at clippy' && echo 0 || echo 1)" "$out"
printf 'src/lib.rs\tunused_imports\ta stand-in entry\n' >"$d/scripts/gate-known.txt"
out=$(KAGENT_GATE_CMD_CLIPPY="echo '$finding'; exit 101" gate "$d" --only clippy); rc=$?
check "a finding in the known file passes" "$([ $rc = 0 ] && has "$out" '1 findings, 1 known' && echo 0 || echo 1)" "$out"
out=$(gate "$d" --only clippy); rc=$?
check "an entry that no longer occurs fails" "$([ $rc = 1 ] && has "$out" 'no longer occurs' && echo 0 || echo 1)" "$out"
printf 'src/lib.rs\tunused_imports\n' >"$d/scripts/gate-known.txt"
out=$(gate "$d" --only clippy); rc=$?
check "an entry without a reason is refused" "$([ $rc = 1 ] && has "$out" 'with a reason' && echo 0 || echo 1)" "$out"

# 5. A planted em dash.
d=$(mk dash); printf '// a note %s here\n' "$(printf '\xe2\x80\x94')" >>"$d/src/lib.rs"; out=$(gate "$d"); rc=$?
check "a planted em dash fails" "$([ $rc = 1 ] && has "$out" 'em dash at src/lib.rs:2' && has "$out" 'FAILED at hygiene' && echo 0 || echo 1)" "$out"

# 5b. A planted link to a file that is not there.
d=$(mk link); printf '# Notes\n\n[gone](docs/gone.md)\n' >"$d/notes.md"; out=$(gate "$d"); rc=$?
check "a planted broken link fails and names file, line and target" "$([ $rc = 1 ] && has "$out" 'notes.md:3: docs/gone.md: no such file' && has "$out" 'FAILED at links' && echo 0 || echo 1)" "$out"

# 6. A planted leftover file under /tmp.
d=$(mk leak); out=$(KAGENT_GATE_CMD_TESTS="touch $leak" gate "$d"); rc=$?
check "a leftover file under /tmp fails the sweep" "$([ $rc = 1 ] && has "$out" 'left under /tmp' && has "$out" "$(basename "$leak")" && has "$out" 'FAILED at sweep' && echo 0 || echo 1)" "$out"
check "the sweep line says something was left behind, not 'nothing left'" "$(has "$out" 'left behind: see above' && ! grep -E '^\[gate\] sweep.*nothing left' <<<"$out" >/dev/null && echo 0 || echo 1)" "$out"
rm -f "$leak"
d=$(mk leak2); out=$(KAGENT_GATE_CMD_SUITES="touch \$TMPDIR/left-in-tmpdir" gate "$d"); rc=$?
check "a file left in the suites' TMPDIR fails the sweep" "$([ $rc = 1 ] && has "$out" "left in the gate's own temporary folder" && echo 0 || echo 1)" "$out"
d=$(mk leak3); out=$(KAGENT_GATE_CMD_TESTS="sleep 120 & disown; true" gate "$d"); rc=$?
for p in $(awk '/^  [0-9]+ sleep$/{print $1}' <<<"$out"); do kill "$p" 2>/dev/null; done
check "a process of the gate's tree that outlives its step fails the sweep" "$([ $rc = 1 ] && has "$out" 'still running' && echo 0 || echo 1)" "$out"
d=$(mk leak5); out=$(KAGENT_GATE_CMD_TESTS="python3 -c 'import socket, time; s = socket.socket(); s.bind((\"127.0.0.1\", 0)); s.listen(); time.sleep(120)' & disown; sleep 1" gate "$d"); rc=$?
for p in $(awk '/^  [0-9]+ python3$/{print $1}' <<<"$out"); do kill "$p" 2>/dev/null; done
check "a port still listened on by a process of the gate fails the sweep" "$([ $rc = 1 ] && has "$out" 'listening ports held by processes of the gate' && has "$out" 'still running' && echo 0 || echo 1)" "$out"
d=$(mk leak4); out=$(KAGENT_GATE_CMD_TESTS="touch scripts/left-behind.txt" gate "$d"); rc=$?
check "an untracked file the run made fails the sweep" "$([ $rc = 1 ] && has "$out" 'untracked files' && has "$out" 'scripts/left-behind.txt' && echo 0 || echo 1)" "$out"

# 6b. The step "whats-new" (whats-new.md section 8): a stand-in that fails is reported; the real step runs for real on temporary trees.
d=$(mk wn-fail); out=$(KAGENT_GATE_CMD_WHATS_NEW="echo THE-STALE-LIST; exit 1" gate "$d"); rc=$?
check "a failing whats-new step is reported with its output" "$([ $rc = 1 ] && has "$out" 'FAILED at whats-new' && [ "$(grep -c THE-STALE-LIST <<<"$out")" = 1 ] && has "$out" 'not run: links format clippy' && echo 0 || echo 1)" "$out"
d=$(mk wn-none); out=$(env -u KAGENT_GATE_CMD_WHATS_NEW bash -c "cd $d && bash scripts/gate.sh --only whats-new 2>&1"); rc=$?
check "a tree without docs/whats-new is not half checked: it passes and says so" "$([ $rc = 0 ] && has "$out" 'no docs/whats-new in this tree' && echo 0 || echo 1)" "$out"
d=$(mk wn-half); mkdir -p "$d/docs/whats-new"; git -C "$d" add -A; out=$(env -u KAGENT_GATE_CMD_WHATS_NEW bash -c "cd $d && bash scripts/gate.sh --only whats-new 2>&1"); rc=$?
check "the folder without the scripts fails (never a half check)" "$([ $rc = 1 ] && has "$out" 'the check cannot run half' && has "$out" 'FAILED at whats-new' && echo 0 || echo 1)" "$out"
wn() { # a tree with the real scripts, a generated list, a stub for the unit tests of the script, committed and tagged "listed"
  local d; d=$(mk "$1"); cp "$repo/scripts/whats-new.py" "$repo/scripts/whats_new_entries.py" "$d/scripts/"; for s in test-whats-new test-whats-new-entries test-whats-new-shipped; do printf 'print("Ran 3 tests")\n' >"$d/scripts/$s.py"; done
  mkdir -p "$d/docs/whats-new/v9.9.9"
  echo '{"version":"v9.9.9","summaries":[],"lines":[{"area":"Voice","text":"KAgent can talk.","notTried":false}]}' >"$d/docs/whats-new/v9.9.9/version.json"
  (cd "$d" && python3 scripts/whats-new.py >/dev/null && git add -A && git -c user.name=t -c user.email=t@t commit -qm "Docs: the list" && git tag listed)
  echo "$d"
}
wng() { (cd "$1" && env -u KAGENT_GATE_CMD_WHATS_NEW bash scripts/gate.sh --only whats-new --base listed 2>&1); }
d=$(wn wn-ok); out=$(wng "$d"); rc=$?
check "a current list passes with its counts" "$([ $rc = 0 ] && has "$out" '0 entries, 1 lines' && has "$out" '9 script tests' && echo 0 || echo 1)" "$out"
git -C "$d" -c user.name=t -c user.email=t@t commit -q --allow-empty -m "Voice: a new thing"; out=$(wng "$d"); rc=$?
check "a feature commit without an entry fails and names the commit" "$([ $rc = 1 ] && has "$out" 'Voice: a new thing' && has "$out" 'FAILED at whats-new' && echo 0 || echo 1)" "$out"
echo '{"area":"Voice","title":"A new thing","text":"KAgent does a new thing.","steps":["Say hello."],"pictures":[],"notTried":false}' >"$d/docs/whats-new/v9.9.9/a-new-thing.json"; out=$(wng "$d"); rc=$?
check "an entry that was not turned into the list is a stale list" "$([ $rc = 1 ] && has "$out" 'run python3 scripts/whats-new.py and commit' && echo 0 || echo 1)" "$out"
(cd "$d" && python3 scripts/whats-new.py >/dev/null); out=$(wng "$d"); rc=$?
check "with the entry and the list made again it passes" "$([ $rc = 0 ] && has "$out" '1 entries' && echo 0 || echo 1)" "$out"
d=$(wn wn-fix); git -C "$d" -c user.name=t -c user.email=t@t commit -q --allow-empty -m "Media jobs: a job's lock lives as long as anyone holds it"; out=$(wng "$d"); rc=$?
check "a fix in this repository's style is a feature: it needs an entry or a no-entry file" "$([ $rc = 1 ] && has "$out" "Media jobs: a job's lock" && has "$out" 'no-entry' && echo 0 || echo 1)" "$out"
mkdir -p "$d/docs/whats-new/v9.9.9/no-entry"; echo "A fix inside the job store, nothing a user sees." >"$d/docs/whats-new/v9.9.9/no-entry/lock.txt"; out=$(wng "$d"); rc=$?
check "a fix-only branch with a no-entry file passes and the line says why" "$([ $rc = 0 ] && has "$out" 'no entry: A fix inside the job store, nothing a user sees.' && echo 0 || echo 1)" "$out"
d=$(wn wn-docs); for s in "Media jobs: spec" "Media jobs: TODO and milestone" "Time tracker: tests and docs after the second review" "Gate: a step" "Review: a finding"; do git -C "$d" -c user.name=t -c user.email=t@t commit -q --allow-empty -m "$s"; done; out=$(wng "$d"); rc=$?
check "a docs-only branch in this repository's style passes without an entry" "$rc" "$out"
d=$(wn wn-gen); git -C "$d" -c user.name=t -c user.email=t@t commit -q --allow-empty -m "Voice: a new thing"
(cd "$d" && python3 - <<'PY'
import json
p = "docs/whats-new/v9.9.9/version.json"
m = json.load(open(p)); m["lines"].append({"area": "Voice", "text": "KAgent can listen.", "notTried": False}); json.dump(m, open(p, "w"))
PY
python3 scripts/whats-new.py >/dev/null); out=$(wng "$d"); rc=$?
check "only generated files and version.json changed: the feature still needs its entry file" "$([ $rc = 1 ] && has "$out" 'Voice: a new thing' && echo 0 || echo 1)" "$out"
echo '{"area":"Voice","title":"A new thing","text":"KAgent does a new thing.","steps":["Say hello."],"pictures":[],"notTried":false}' >"$d/docs/whats-new/v9.9.9/a-new-thing.json"; (cd "$d" && python3 scripts/whats-new.py >/dev/null); out=$(wng "$d"); rc=$?
check "an untracked entry file counts" "$rc" "$out"
# a stacked branch: the lower branch added an entry; the upper one has a feature and none of its own
d=$(wn wn-stack); echo '{"area":"Voice","title":"Lower","text":"KAgent does a lower thing.","steps":["Say hello."],"pictures":[],"notTried":false}' >"$d/docs/whats-new/v9.9.9/lower.json"
(cd "$d" && python3 scripts/whats-new.py >/dev/null && git add -A && git -c user.name=t -c user.email=t@t commit -qm "Voice: the lower feature" && git tag lower && git -c user.name=t -c user.email=t@t commit -q --allow-empty -m "Voice: the upper feature")
out=$(cd "$d" && env -u KAGENT_GATE_CMD_WHATS_NEW bash scripts/gate.sh --only whats-new --base lower 2>&1); rc=$?
check "a stacked branch above one with an entry fails without an entry of its own (the base is the lower tip)" "$([ $rc = 1 ] && has "$out" 'Voice: the upper feature' && echo 0 || echo 1)" "$out"
out=$(wng "$d"); rc=$?
check "against the bottom of the stack both entries are in the range and it passes (documented)" "$rc" "$out"
# a base that is wrong or missing
out=$(cd "$d" && env -u KAGENT_GATE_CMD_WHATS_NEW bash scripts/gate.sh --only whats-new --base no-such-ref 2>&1); rc=$?
check "a base that does not exist fails clearly" "$([ $rc = 1 ] && has "$out" 'no common ancestor' && echo 0 || echo 1)" "$out"
git -C "$d" checkout -q --orphan elsewhere && git -C "$d" -c user.name=t -c user.email=t@t commit -q --allow-empty -m "Docs: unrelated" && git -C "$d" checkout -q -f master
out=$(cd "$d" && env -u KAGENT_GATE_CMD_WHATS_NEW bash scripts/gate.sh --only whats-new --base elsewhere 2>&1); rc=$?
check "a base that is not an ancestor fails clearly (an unrelated ref never passes)" "$([ $rc = 1 ] && has "$out" 'no common ancestor' && echo 0 || echo 1)" "$out"

# 7. The options.
d=$(mk opts)
out=$(gate "$d" --list); check "--list prints every step and runs nothing" "$([ "$(wc -l <<<"$out")" = 14 ] && has "$out" 'suites' && has "$out" 'links' && echo 0 || echo 1)" "$out"
out=$(gate "$d" --only tests); check "--only runs one step" "$([ $? = 0 ] && [ "$(grep -c '^\[gate\] ' <<<"$out")" = 2 ] && echo 0 || echo 1)" "$out"
out=$(gate "$d" --from clippy); check "--from skips the steps before it" "$(has "$out" 'PASSED; not run: hygiene silenced' && echo 0 || echo 1)" "$out"
out=$(gate "$d" --without suites,release); check "--without leaves steps out and says so" "$(has "$out" 'suites (--without)' && has "$out" 'release (--without)' && echo 0 || echo 1)" "$out"
out=$(gate "$d" --fast); check "--fast leaves the release build out and says so" "$(has "$out" 'release (--fast)' && echo 0 || echo 1)" "$out"
out=$(gate "$d" --only nonsense); rc=$?; check "an unknown step is refused (status 2)" "$([ $rc = 2 ] && echo 0 || echo 1)" "$out"
out=$(gate "$d" --base nonsense --only hygiene); rc=$?; check "a base that does not exist fails" "$([ $rc = 1 ] && echo 0 || echo 1)" "$out"

# 8. A step that cannot run here fails with its reason, unless it is named in --without.
bin="$work/bin"; mkdir -p "$bin"
for t in bash git env mktemp rm ls sed awk grep sort uniq wc tr cut comm cat tee ps ss pkill basename dirname sleep head tail python3 date mkdir touch cp mv chmod find xargs id readlink true false printf echo expr test uname; do
  p=$(command -v "$t" 2>/dev/null) && [ -x "$p" ] && ln -sf "$p" "$bin/$t"
done
d=$(mk cannot)
out=$(cd "$d" && env -u KAGENT_GATE_CMD_WEB_TYPES PATH="$bin" bash scripts/gate.sh --only web-types 2>&1); rc=$?
check "a step that cannot run here fails with the reason" "$([ $rc = 1 ] && has "$out" 'node was not found' && has "$out" '--without web-types' && echo 0 || echo 1)" "$out"
out=$(cd "$d" && env -u KAGENT_GATE_CMD_WEB_TYPES PATH="$bin" bash scripts/gate.sh --only web-types --without web-types 2>&1); rc=$?
check "named in --without it is left out, and the last line says so" "$([ $rc = 0 ] && has "$out" 'left out: web-types (--without)' && echo 0 || echo 1)" "$out"

# 8b. The window crate: without the GTK and WebKit headers the step is left out with the reason (pkg-config stand-in that finds nothing).
mkdir -p "$work/pk"; printf '#!/bin/sh\nexit 1\n' >"$work/pk/pkg-config"; printf '#!/bin/sh\nexit 0\n' >"$work/pk/cargo"; chmod +x "$work/pk/pkg-config" "$work/pk/cargo"
d=$(mk window)
out=$(cd "$d" && env -u KAGENT_GATE_CMD_WINDOW PATH="$work/pk:$PATH" bash scripts/gate.sh --only window 2>&1); rc=$?
check "the window step is left out, with the reason, when the headers are missing" "$([ $rc = 0 ] && has "$out" '[gate] window' && has "$out" 'left out' && has "$out" 'development headers of gtk+-3.0 are missing' && has "$out" 'PASSED; left out: window (' && echo 0 || echo 1)" "$out"

# 8c. Exit code 3 of the window step is "left out" only when the step wrote its reason: a stand-in or a tool that exits 3 for another reason fails.
d=$(mk window3)
out=$(cd "$d" && KAGENT_GATE_CMD_WINDOW='exit 3' bash scripts/gate.sh --only window 2>&1); rc=$?
check "an exit code 3 of the window step without its own reason is a failure" "$([ $rc = 1 ] && has "$out" 'FAIL' && ! has "$out" 'left out' && echo 0 || echo 1)" "$out"
out=$(cd "$d" && env -u KAGENT_GATE_CMD_WINDOW PATH="$work/pk:$PATH" bash scripts/gate.sh --only window 2>&1); rc=$?
check "the same step, run for real without the headers, is still left out with its reason" "$([ $rc = 0 ] && has "$out" 'PASSED; left out: window (the development headers' && echo 0 || echo 1)" "$out"

# 9. The wrapper: exit status 75 is tried again; the wrapped command runs.
cat >"$work/wrap.sh" <<EOF
#!/bin/bash
n=\$(cat "$work/wrapcount" 2>/dev/null || echo 0); echo \$((n + 1)) >"$work/wrapcount"
[ "\$n" -lt 2 ] && exit 75
exec "\$@"
EOF
chmod +x "$work/wrap.sh"
d=$(mk wrap)
out=$(cd "$d" && env -u KAGENT_GATE_CMD_DAEMON KAGENT_GATE_WRAP="$work/wrap.sh" PATH="$work/fakebin:$PATH" bash -c 'mkdir -p '"$work"'/fakebin; printf "#!/bin/sh\necho built\n" >'"$work"'/fakebin/cargo; chmod +x '"$work"'/fakebin/cargo; bash scripts/gate.sh --only daemon' 2>&1); rc=$?
check "a wrapper that answers 75 is asked again" "$([ $rc = 0 ] && [ "$(cat "$work/wrapcount")" = 3 ] && echo 0 || echo 1)" "$out (count $(cat "$work/wrapcount" 2>/dev/null))"

# 9b. The sandbox tests: with a bubblewrap that works they run with KAGENT_IT_SANDBOX=1; without one they are left out with the reason.
d=$(mk sbx)
out=$(KAGENT_GATE_CMD_TESTS='[ "$KAGENT_IT_SANDBOX" = 1 ] && echo "test result: ok. 3 passed"' gate "$d" --only tests); rc=$?
check "with bubblewrap the sandbox tests run for real (KAGENT_IT_SANDBOX=1)" "$([ $rc = 0 ] && ! has "$out" 'left out' && echo 0 || echo 1)" "$out"
out=$(KAGENT_GATE_BWRAP="$work/sbx/none" KAGENT_GATE_CMD_TESTS='[ -z "$KAGENT_IT_SANDBOX" ] && echo "test result: ok. 3 passed"' gate "$d" --only tests); rc=$?
check "without bubblewrap the sandbox tests are left out, and the last line says why" "$([ $rc = 0 ] && has "$out" 'PASSED; left out: the sandbox tests (bubblewrap (bwrap) is not installed)' && echo 0 || echo 1)" "$out"
out=$(KAGENT_GATE_BWRAP="$work/sbx/bwrap-broken" gate "$d" --only tests); rc=$?
check "a bubblewrap that does not run is left out with its own words" "$([ $rc = 0 ] && has "$out" 'left out: the sandbox tests (bwrap does not run here: setting up uid map: Permission denied' && echo 0 || echo 1)" "$out"

# 9c. The suites step names every failed suite: the whole output of the first only without --keep-going, a bounded output of each with it.
d=$(mk suites); mkdir -p "$d/scripts"
for n in a b c; do
  { echo "print('noise-$n-first')"; [ $n != c ] && { echo "print('FAIL light: the check of suite $n')"; for i in $(seq 1 100); do echo "print('filler $n $i')"; done; echo "print('WEB FAILED: 2/3 checks'); raise SystemExit(1)"; } || echo "print('WEB OK: 3/3 checks')"; } >"$d/scripts/test-$n-web.py"
done
suites() { (cd "$d" && mkdir -p "$work/sw" && KAGENT_DIST=x python3 scripts/gate_suites.py --root "$d" --work "$work/sw" --jobs 1 "$@" 2>&1); }
out=$(suites)
check "suites without --all-failed print the whole output of the first failed suite only" "$(has "$out" '=== the whole output of test-a-web.py' && has "$out" 'noise-a-first' && ! has "$out" 'the check of suite b' && echo 0 || echo 1)" "$out"
out=$(suites --all-failed)
check "suites with --all-failed print each failed suite under its own line, bounded to its FAIL lines and last 60 lines" "$(has "$out" '=== the output of test-a-web.py' && has "$out" '=== the output of test-b-web.py' && has "$out" 'the check of suite a' && has "$out" 'the check of suite b' && ! has "$out" 'noise-a-first' && ! has "$out" 'test-c-web.py (FAIL' && ! has "$out" '=== the output of test-c-web.py' && has "$out" 'filler b 100' && ! has "$out" 'filler b 20' && echo 0 || echo 1)" "$out"
out=$(cd "$d" && KAGENT_GATE_CMD_SUITES= bash -c 'sed -n "/--all-failed/p" scripts/gate.sh | head -1')
check "the gate passes --all-failed to the suites only with --keep-going" "$(has "$out" 'all=(--all-failed)' && grep -q 'KEEP" = 1 \] && all=' "$d/scripts/gate.sh" && echo 0 || echo 1)" "$out"

# 9e. KAGENT_GATE_SUITE_JOBS and the ports of the slots. The step runs for real; google-chrome is a stand-in that is never started.
mkdir -p "$work/chrome"; printf '#!/bin/sh\nexit 1\n' >"$work/chrome/google-chrome"; chmod +x "$work/chrome/google-chrome"
d=$(mk jobs)
jobsgate() { (cd "$d" && env -u KAGENT_GATE_CMD_SUITES PATH="$work/chrome:$PATH" KAGENT_GATE_SUITE_JOBS="$1" bash scripts/gate.sh --only suites 2>&1); }
for v in 0 9 12 two -1 "2 "; do
  out=$(jobsgate "$v"); rc=$?
  check "KAGENT_GATE_SUITE_JOBS='$v' fails the step with one sentence" "$([ $rc = 1 ] && has "$out" "KAGENT_GATE_SUITE_JOBS must be a number from 1 to 8, not '$v'." && has "$out" 'FAILED at suites' && echo 0 || echo 1)" "$out"
done
for v in 1 8; do
  out=$(jobsgate "$v"); rc=$?
  check "KAGENT_GATE_SUITE_JOBS=$v is taken" "$([ $rc = 0 ] && has "$out" ", $v at once" && echo 0 || echo 1)" "$out"
done
default=$(sed -n 's/^SUITE_JOBS_DEFAULT=//p' "$repo/scripts/gate.sh")
out=$(jobsgate ""); rc=$?
check "without the variable the script's default is used" "$([ $rc = 0 ] && has "$out" ", $default at once" && echo 0 || echo 1)" "$out"
check "the default is eight suites at once" "$([ "$default" = 8 ] && echo 0 || echo 1)" "$default"
# the suite times are written to the file KAGENT_GATE_TIMES names, one line per suite, passed or failed
d=$(mk times); printf 'print("2/2 checks")\n' >"$d/scripts/test-a-web.py"; printf 'print("1/2 checks"); raise SystemExit(1)\n' >"$d/scripts/test-b-web.py"
out=$(cd "$d" && env -u KAGENT_GATE_CMD_SUITES PATH="$work/chrome:$PATH" KAGENT_GATE_TIMES="$work/times.txt" bash scripts/gate.sh --only suites --keep-going 2>&1)
check "KAGENT_GATE_TIMES gets one line per suite with its seconds" "$([ "$(grep -c . "$work/times.txt")" = 2 ] && grep -qE '^suite test-a-web.py: ok 2/2 checks, [0-9]+ s$' "$work/times.txt" && grep -qE '^suite test-b-web.py: FAILED \(1\) 1/2 checks, [0-9]+ s$' "$work/times.txt" && echo 0 || echo 1)" "$out $(cat "$work/times.txt" 2>&1)"
out=$(cd "$d" && env -u KAGENT_GATE_CMD_SUITES PATH="$work/chrome:$PATH" KAGENT_GATE_TIMES="$work/no-such-folder/t" bash scripts/gate.sh --only suites 2>&1)
check "a times file that cannot be written is said on the step's line" "$(has "$out" 'the suite times were not written' && echo 0 || echo 1)" "$out"
# eight suites at once, each writes down the ports of its slot
d=$(mk ports); mkdir -p "$work/portsgot"
for n in a b c d e f g h; do printf 'import os, time\nopen("%s/portsgot/%s", "w").write(os.environ["KAGENT_TEST_PORT"] + " " + os.environ["KAGENT_TEST_CDP"])\ntime.sleep(2)\n' "$work" "$n" >"$d/scripts/test-$n-web.py"; done
cat >"$work/port-rule.py" <<'PY'
import os, sys
got = [tuple(map(int, open(os.path.join(sys.argv[1], f)).read().split())) for f in os.listdir(sys.argv[1])]
ports = [p + o for p, _ in got for o in (0, 1, 100, 101)]
block = min(p for p, _ in got)
first = 9400 + (block - 20000) // 200 * 8
assert len(got) == 8 and len(set(ports)) == 32, "a port is used twice: %s" % sorted(got)
assert 20000 <= block and (block - 20000) % 200 == 0 and max(ports) < block + 200, "outside the block: %s" % sorted(got)
assert sorted(c for _, c in got) == list(range(first, first + 8)), "DevTools ports: %s" % sorted(got)
PY
mkdir -p "$work/sw3"; out=$(cd "$d" && python3 scripts/gate_suites.py --root "$d" --work "$work/sw3" --jobs 8 2>&1); rc=$?
rule=$(python3 "$work/port-rule.py" "$work/portsgot" 2>&1); rrc=$?
check "eight slots get ports of their own inside the gate's block, and DevTools ports of their own" "$([ $rc = 0 ] && [ $rrc = 0 ] && echo 0 || echo 1)" "$out $rule"
# a port of the block that another program listens on: the next block is taken, and the first one again once the port is free
cat >"$work/port-free.py" <<'PY'
import importlib.util, socket, sys
spec = importlib.util.spec_from_file_location("gs", sys.argv[1]); gs = importlib.util.module_from_spec(spec); spec.loader.exec_module(gs)
n = gs.free_block(7, 6)
held = socket.socket(); held.bind(("127.0.0.1", 20000 + n * 200 + 10)); held.listen()
other = gs.free_block(n, 6)
held.close()
assert other is not None and other != n, "the block with a taken port was chosen: %s" % other
assert gs.free_block(n, 6) == n, "the block is not chosen again once its port is free"
PY
out=$(python3 "$work/port-free.py" "$repo/scripts/gate_suites.py" 2>&1); rc=$?
check "a block with a port another program listens on is passed over" "$rc" "$out"
out=$(cd "$d" && python3 scripts/gate_suites.py --root "$d" --work "$work/sw3" --jobs 9 2>&1); rc=$?
check "the suites script itself refuses more than 8" "$([ $rc = 2 ] && has "$out" '--jobs takes a number from 1 to 8' && echo 0 || echo 1)" "$out"
check "the perf suite runs alone" "$(grep -q 'serial="test-live.py,test-pipeline.py,test-perf-web.py"' "$repo/scripts/gate.sh" && echo 0 || echo 1)" ""

# 9f. The long install suite starts first, and only it may run beside a serial suite.
d=$(mk order); mkdir -p "$work/ordergot" "$work/sw4"
stamp='import sys, time\nopen("%s/ordergot/%s", "w").write("%%f" %% time.time())\ntime.sleep(%s)\nopen("%s/ordergot/%s.end", "w").write("%%f" %% time.time())\n'
for n in "a 1" "b 1" "live 1"; do set -- $n; f="test-$1-web.py"; [ "$1" = live ] && f=test-live.py; printf "$stamp" "$work" "$1" "$2" "$work" "$1" >"$d/scripts/$f"; done
printf 'date +%%s.%%N >"%s/ordergot/install"\nsleep 5\ndate +%%s.%%N >"%s/ordergot/install.end"\n' "$work" "$work" >"$d/scripts/test-install.sh"
out=$(cd "$d" && python3 scripts/gate_suites.py --root "$d" --work "$work/sw4" --jobs 2 --serial test-live.py 2>&1); rc=$?
order=$(python3 - "$work/ordergot" <<'PY' 2>&1
import os, sys
t = {f: float(open(os.path.join(sys.argv[1], f)).read()) for f in os.listdir(sys.argv[1])}
assert t["install"] < t["b"], "install started late: %s" % t
assert t["live"] >= max(t["a.end"], t["b.end"]), "the serial suite ran beside another: %s" % t
assert t["live"] < t["install.end"], "the serial suite waited for the install suite: %s" % t
PY
); orc=$?
check "the install suite starts first, and a serial suite waits for every other one" "$([ $rc = 0 ] && [ $orc = 0 ] && echo 0 || echo 1)" "$out $order"

# 9d. A suite out of time is ended with its children, after its traps ran; a suite can name a limit of its own.
d=$(mk slow); mkdir -p "$work/slow"
cat >"$d/scripts/test-plasmoid.sh" <<EOF
#!/usr/bin/env bash
# gate-timeout: 2
trap 'echo ran >"$work/slow/trap"' EXIT
sleep 300 &
echo \$! >"$work/slow/child"
bash -c 'trap "" TERM; echo \$\$ >"$work/slow/deaf"; exec sleep 300' &
sleep 300
EOF
printf '#!/usr/bin/env bash\n# gate-timeout: 30\nsleep 2\necho "1/1 checks"\n' >"$d/scripts/test-install.sh"
slow() { (cd "$d" && mkdir -p "$work/sw2" && KAGENT_DIST=x python3 scripts/gate_suites.py --root "$d" --work "$work/sw2" --jobs 2 --grace 1 "$@" 2>&1); }
alive() { local s; s=$(ps -o stat= -p "$1" 2>/dev/null) && [ "${s:0:1}" != Z ]; }
out=$(slow --timeout 1); rc=$?
check "a suite past its limit fails and its line names the limit it ran under" "$([ $rc = 1 ] && has "$out" 'suite test-plasmoid.sh: FAILED (timed out after 2 s)' && echo 0 || echo 1)" "$out"
check "the trap of the timed out suite ran" "$([ -s "$work/slow/trap" ] && echo 0 || echo 1)" "$out"
check "its child is gone" "$([ -s "$work/slow/child" ] && ! alive "$(cat "$work/slow/child")" && echo 0 || echo 1)" "$out"
check "a child that ignores SIGTERM is gone too" "$([ -s "$work/slow/deaf" ] && ! alive "$(cat "$work/slow/deaf")" && echo 0 || echo 1)" "$out"
check "a suite with a longer limit of its own outlives the default" "$(has "$out" 'suite test-install.sh: ok 1/1 checks' && echo 0 || echo 1)" "$out"
limit() { python3 -B -c 'import sys; sys.path.insert(0, sys.argv[1] + "/scripts"); import gate_suites as g; print(g.limit_of(sys.argv[1], sys.argv[2], 900))' "$repo" "$1"; }
check "the install suite of this repository has 2400 s, another suite the default" "$([ "$(limit test-install.sh)" = 2400 ] && [ "$(limit test-plasmoid.sh)" = 900 ] && echo 0 || echo 1)" "$(limit test-install.sh) $(limit test-plasmoid.sh)"

# 9g. The daemon step takes the program the tests step built (factory.md 11.2.2), and builds in every other case. A stand-in cargo writes down
# what it was asked; on "test" it makes a target/debug/kagentd that names a commit.
mkdir -p "$work/cg"
cat >"$work/cg/cargo" <<'EOF'
#!/bin/sh
echo "$1" >>"$FAKE_CARGO_LOG"
[ "$1" = test ] || exit 0
mkdir -p target/debug
printf '#!/bin/sh\necho "kagentd 0.1.0 commit %s clean"\n' "${FAKE_COMMIT:-$(git rev-parse --short=12 HEAD)}" >target/debug/kagentd
chmod +x target/debug/kagentd
echo "test result: ok. 1 passed"
exit "${FAKE_TEST_RC:-0}"
EOF
chmod +x "$work/cg/cargo"
daemon_repo() { local d; d=$(mk "$1"); echo /target >"$d/.gitignore"; git -C "$d" add .gitignore; git -C "$d" -c user.name=t -c user.email=t@t commit -qm "ignore target"; echo "$d"; }
prebuilt() { mkdir -p "$d/target/debug"; printf '#!/bin/sh\necho "kagentd 0.1.0 commit %s clean"\n' "$(git -C "$d" rev-parse --short=12 HEAD)" >"$d/target/debug/kagentd"; chmod +x "$d/target/debug/kagentd"; }
dg() { : >"$work/cargo.log"; (cd "$d" && env -u KAGENT_GATE_CMD_TESTS -u KAGENT_GATE_CMD_DAEMON FAKE_CARGO_LOG="$work/cargo.log" PATH="$work/cg:$PATH" bash scripts/gate.sh --serial-steps "$@" 2>&1); }
asked() { tr '\n' ' ' <"$work/cargo.log"; }
upto=(--from tests --without "window,web-types,web-build,suites,release,sweep")
reused='the program the tests step built'
d=$(daemon_repo dg-ok); out=$(dg "${upto[@]}"); rc=$?
check "after good tests the daemon step builds nothing" "$([ $rc = 0 ] && has "$out" "$reused" && [ "$(asked)" = "test " ] && echo 0 || echo 1)" "$(asked) $out"
d=$(daemon_repo dg-fail); out=$(FAKE_TEST_RC=1 dg "${upto[@]}" --keep-going); rc=$?
check "after failed tests the daemon is built" "$([ $rc = 1 ] && ! has "$out" "$reused" && [ "$(asked)" = "test build " ] && echo 0 || echo 1)" "$(asked) $out"
d=$(daemon_repo dg-left); prebuilt; out=$(dg --from tests --without "tests,window,web-types,web-build,suites,release,sweep"); rc=$?
check "with the tests left out the daemon is built, whatever program is there" "$([ $rc = 0 ] && ! has "$out" "$reused" && [ "$(asked)" = "build " ] && echo 0 || echo 1)" "$(asked) $out"
d=$(daemon_repo dg-only); prebuilt; out=$(dg --only daemon); rc=$?
check "--only daemon builds" "$([ $rc = 0 ] && [ "$(asked)" = "build " ] && echo 0 || echo 1)" "$(asked) $out"
d=$(daemon_repo dg-standin); prebuilt; : >"$work/cargo.log"
out=$(cd "$d" && env -u KAGENT_GATE_CMD_DAEMON KAGENT_GATE_CMD_TESTS=true FAKE_CARGO_LOG="$work/cargo.log" PATH="$work/cg:$PATH" bash scripts/gate.sh --serial-steps "${upto[@]}" 2>&1); rc=$?
check "after a stand-in for the tests the daemon is built" "$([ $rc = 0 ] && [ "$(asked)" = "build " ] && echo 0 || echo 1)" "$(asked) $out"
d=$(daemon_repo dg-commit); out=$(FAKE_COMMIT=000000000000 dg "${upto[@]}"); rc=$?
check "a program of another commit is built again" "$([ $rc = 0 ] && ! has "$out" "$reused" && [ "$(asked)" = "test build " ] && echo 0 || echo 1)" "$(asked) $out"
d=$(daemon_repo dg-gone); out=$(KAGENT_GATE_CMD_WINDOW='rm target/debug/kagentd' dg --from tests --without "web-types,web-build,suites,release,sweep"); rc=$?
check "a program that was cleared after the tests is built again" "$([ $rc = 0 ] && [ "$(asked)" = "test build " ] && echo 0 || echo 1)" "$(asked) $out"
d=$(daemon_repo dg-dir); out=$(CARGO_TARGET_DIR="$work/elsewhere" dg "${upto[@]}"); rc=$?
check "with another build folder set the daemon is built" "$([ $rc = 0 ] && [ "$(asked)" = "test build " ] && echo 0 || echo 1)" "$(asked) $out"

# 10. The Rust steps are left out only when no file they read changed (scripts/test-gate-rust.sh, sourced: the cases of factory.md 11.2.1).
. "$repo/scripts/test-gate-rust.sh"

# 11. Independent steps at the same time (scripts/test-gate-lanes.sh, sourced: the cases of factory.md 11.2.4).
. "$repo/scripts/test-gate-lanes.sh"

echo "GATE TEST $([ $fail = 0 ] && echo OK || echo FAILED): $pass/$((pass + fail)) checks"
[ $fail = 0 ]
