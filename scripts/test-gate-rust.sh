# Sourced by scripts/test-gate.sh, whose helpers it uses (docs/specs/factory.md section 11.2.1): which changes leave the Rust steps out, and
# that every doubt runs them. The stand-ins of the four steps write their name into a file, so "ran" is seen, not read off a line. The sweep has its
# own tests and is slow (it reads every process), so it is left out here; the long table of paths asks the script that decides, not the gate.
# Only for sourcing: run alone there is no $work and no mk, a fixture's path comes out empty, and `git -C ""` and `cd ""` act on the repository
# one stands in (this once moved a real branch). So nothing below runs unless test-gate.sh is the one reading it.
if [ "${BASH_SOURCE[0]}" = "$0" ] || [[ ${work:-} != */kagent-gate-selftest.?????? ]] || [ ! -d "${work:-}" ] || ! declare -F mk >/dev/null; then
  echo "${BASH_SOURCE[0]}: only scripts/test-gate.sh reads this file; run scripts/gate.sh instead" >&2
  exit 2
fi
ran="$work/ran"
# A fixture is a folder under $work and nothing else: what follows resets and cleans it.
fixture() { [ -n "${1:-}" ] && [ -d "$1" ] && [[ $1 == "$work"/* ]] || { echo "test-gate-rust: '${1:-}' is not a fixture repository" >&2; exit 2; }; }
rust() { # rust DIR ARGS: the gate with stand-ins that note that they ran; $out, $rc and $did (the Rust steps that ran, in order)
  : >"$ran"
  out=$(KAGENT_GATE_CMD_CLIPPY="echo clippy >>'$ran'" KAGENT_GATE_CMD_TESTS="echo tests >>'$ran'" KAGENT_GATE_CMD_WINDOW="echo window >>'$ran'" KAGENT_GATE_CMD_RELEASE="echo release >>'$ran'" \
    KAGENT_GATE_CMD_DAEMON="echo daemon >>'$ran'" KAGENT_GATE_CMD_TOKEN_SCAN="${scan:-echo scan >>'$ran'}" gate "$@" --without sweep); rc=$?
  did=$(tr '\n' ' ' <"$ran")
}
every="clippy tests window daemon release "
save() { fixture "${1:-}"; git -C "${1:?}" add -A && git -C "${1:?}" -c user.name=t -c user.email=t@t commit -qm "${2:-change}"; }
branch() { # a repository with crates/, web/ and docs/ on master, and a branch "work" on it
  local d; d=$(mk "$1"); fixture "$d"; mkdir -p "$d/crates/a/src" "$d/web/src" "$d/docs"
  echo 'fn a() {}' >"$d/crates/a/src/lib.rs"; echo 'export {}' >"$d/web/src/a.ts"; echo '# Notes' >"$d/docs/notes.md"; echo plans/ >"$d/.gitignore"
  save "$d" tree; git -C "${d:?}" checkout -qb work; echo "$d"
}
all_ran() { [ "$did" = "$every" ] && ! has "$out" 'no file a Rust step reads'; }

d=$(branch r-web); fixture "$d"; echo 'export const x = 1' >"$d/web/src/a.ts"; echo '{}' >"$d/web/tsconfig.json"; save "$d"; rust "$d"
tip=$(git -C "${d:?}" rev-parse --short=12 master)
check "a web-only change leaves clippy, tests, window and release out; the daemon is built and the token scan runs" "$([ $rc = 0 ] && [ "$did" = "scan daemon " ] && echo 0 || echo 1)" "$did $out"
check "each of the four has its line, and the last line names them and the reason" "$([ "$(grep -cE '^\[gate\] (clippy|tests|window|release) +left out .*no file a Rust step reads changed against '"$tip" <<<"$out")" = 4 ] && has "$(tail -1 <<<"$out")" "clippy tests window release (no file a Rust step reads changed against $tip; --all runs them)" && echo 0 || echo 1)" "$out"
rust "$d" --all; check "--all runs every step" "$([ $rc = 0 ] && all_ran && echo 0 || echo 1)" "$did $out"
export KAGENT_GATE_ALL=1; rust "$d"; unset KAGENT_GATE_ALL
check "KAGENT_GATE_ALL=1 runs every step" "$([ $rc = 0 ] && all_ran && echo 0 || echo 1)" "$did $out"
rust "$d" --only release; check "a step named in --only runs" "$([ $rc = 0 ] && [ "$did" = "release " ] && echo 0 || echo 1)" "$did $out"
scan="echo THE-ADDRESS; exit 1"; rust "$d"; scan=""
check "a token scan that fails is a failure of the tests step, with its output" "$([ $rc = 1 ] && has "$out" THE-ADDRESS && has "$out" 'FAILED at tests' && echo 0 || echo 1)" "$out"
git -C "${d:?}" checkout -q master; git -C "${d:?}" reset -q --hard work; rust "$d"
check "HEAD is the base (master itself): every step runs" "$([ $rc = 0 ] && all_ran && echo 0 || echo 1)" "$did $out"

d=$(branch r-docs); fixture "$d"; echo more >>"$d/docs/notes.md"; save "$d"; rust "$d"
check "a docs-only change leaves the four out and needs no token scan" "$([ $rc = 0 ] && [ "$did" = "daemon " ] && echo 0 || echo 1)" "$did $out"

d=$(branch r-crates); fixture "$d"; echo 'fn b() {}' >>"$d/crates/a/src/lib.rs"; echo 'export const x = 1' >"$d/web/src/a.ts"; save "$d"; rust "$d"
check "a change under crates/ and web/ runs every step" "$([ $rc = 0 ] && all_ran && echo 0 || echo 1)" "$did $out"

# Each of these beside a committed web change.
d=$(branch r-kinds); fixture "$d"; echo 'export const x = 1' >"$d/web/src/a.ts"; save "$d"; clean=$(git -C "${d:?}" rev-parse HEAD)
one() { # one NAME COMMAND: COMMAND (run in the tree) makes every step run; the tree is put back
  fixture "$d"; (cd "${d:?}" && eval "$2"); out=$(python3 -B "$d/scripts/gate_rust.py" --root "$d" --base master 2>&1)
  check "$1: every step runs" "$([[ "$out" == "RUN "* ]] && echo 0 || echo 1)" "$out"
  git -C "${d:?}" reset -q --hard "$clean"; git -C "${d:?}" clean -qfd
}
whole() { # whole NAME COMMAND: the same through the gate itself
  fixture "$d"; (cd "${d:?}" && eval "$2"); rust "$d"
  check "$1: the four steps ran" "$([ $rc = 0 ] && all_ran && echo 0 || echo 1)" "$did $out"
  git -C "${d:?}" reset -q --hard "$clean"; git -C "${d:?}" clean -qfd
}
whole "an untracked Rust file" "echo 'fn n() {}' >crates/a/src/new.rs"
whole "a file of web/ that the daemon holds" "mkdir -p web/src/settings/coders; echo '{}' >web/src/settings/coders/models.json"
whole "a workflow outside crates/ that the daemon holds" "mkdir -p workflows; echo 'name: x' >workflows/plan-only.yaml"
one "an untracked Rust file that a private exclude list hides" "echo 'hidden.rs' >>.git/info/exclude; echo 'fn n() {}' >crates/a/src/hidden.rs"
rm -f "$d/crates/a/src/hidden.rs"
one "an edited Rust file" "echo '// x' >>crates/a/src/lib.rs"
one "a staged Rust file" "echo '// x' >>crates/a/src/lib.rs; git add -A"
one "a deleted Rust file" "git rm -q crates/a/src/lib.rs"
one "a Rust file moved into web/ (its old name counts)" "git mv crates/a/src/lib.rs web/src/lib.txt"
one "a Rust file git was told not to look at" "git update-index --skip-worktree crates/a/src/lib.rs"
git -C "${d:?}" update-index --no-skip-worktree crates/a/src/lib.rs
for f in web/public/whats-new/x-1.png docs/whats-new/list.json docs/WHATS-NEW.md docs/specs/remote.md docs/specs/remote-vectors.json docs/specs/alerts.md docs/specs/pr-readiness.md \
  config/providers.builtin.json skills/one/SKILL.md scripts/x.txt plasmoid/a.qml extension/a.ts assets/a.txt Cargo.toml Cargo.lock .cargo/config.toml rust-toolchain.toml \
  window/src/main.rs web/deep/key.jks web/run.sh docs/tool.py a-new-folder/a.txt; do
  one "$f" "mkdir -p '$(dirname "$f")'; echo '{}' >'$f'"
done
rust "$d"; check "... and with none of them the four are left out" "$([ $rc = 0 ] && [ "$did" = "scan daemon " ] && echo 0 || echo 1)" "$did $out"

# No base, a wrong base, no answer.
git -C "${d:?}" branch -q -m master trunk; rust "$d" --keep-going
check "no base: every step runs" "$(all_ran && has "$out" 'no base to compare with' && echo 0 || echo 1)" "$did $out"
rust "$d" --base no-such-ref --keep-going; check "a base that does not exist: every step runs" "$(all_ran && echo 0 || echo 1)" "$did $out"
git -C "${d:?}" checkout -q trunk; git -C "${d:?}" checkout -qb side; echo side >>"$d/docs/notes.md"; save "$d" side; git -C "${d:?}" checkout -q work
rust "$d" --base side --keep-going; check "a base that is not an ancestor of HEAD: every step runs" "$(all_ran && echo 0 || echo 1)" "$did $out"
rust "$d" --base trunk; check "a base named in --base counts like a found one" "$([ $rc = 0 ] && [ "$did" = "scan daemon " ] && echo 0 || echo 1)" "$did $out"
# An answer that would leave the steps out, but for its exit status. The script itself is a change: its own rule is not what is tested here.
printf 'import sys\nprint("UNREAD 0123456789ab 1"); sys.exit(3)\n' >"$d/scripts/gate_rust.py"; rust "$d" --base trunk --keep-going
check "an answer with a failing exit status is no answer: every step runs" "$(all_ran && echo 0 || echo 1)" "$did $out"
rm "$d/scripts/gate_rust.py"; rust "$d" --base trunk --keep-going
check "without the script that decides every step runs, and the gate fails" "$([ $rc = 1 ] && all_ran && echo 0 || echo 1)" "$did $out"

# The guard: a read of a repository file that the set does not name fails the links step, and nothing is left out.
planted() { # planted NAME TEXT WANT WORDS: TEXT on master in a Rust test, then a docs-only branch
  local d; d=$(mk "$1"); fixture "$d"; mkdir -p "$d/crates/a/tests" "$d/docs"; printf '%s\n' "$2" >"$d/crates/a/tests/t.rs"; echo x >"$d/docs/new.md"; save "$d" tree
  git -C "${d:?}" checkout -qb work; echo y >>"$d/docs/new.md"; save "$d"
  out=$(python3 -B "$d/scripts/gate_rust.py" --root "$d" --base master 2>&1)
  check "$4, and every step runs" "$([[ "$out" == "RUN "* ]] && has "$out" "$3" && echo 0 || echo 1)" "$out"
}
planted g-inc 'const T: &str = include_str!("../../../docs/new.md");' 'crates/a/tests/t.rs: reads docs/new.md' "a new include of a file of docs/ is found"
planted g-join 'fn f() { read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/src")); }' 'crates/a/tests/t.rs: reads web/src' "a new read of a folder of web/ is found"
planted g-cat 'const T: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/new.md");' 'crates/a/tests/t.rs: reads docs/new.md' "a path made with concat! is found"
planted g-root 'fn f() { let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."); }' "crates/a/tests/t.rs: makes the path of the repository's root" "a new reader of the root is found"
planted g-par 'fn f() { let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent(); }' "crates/a/tests/t.rs: makes the path of the repository's root" "the root reached through the parents is found"
rust "$work/g-inc" --keep-going
check "... which fails the links step, with the read named, and leaves nothing out" "$([ $rc = 1 ] && has "$out" 'FAILED at links' && has "$out" 'reads docs/new.md' && all_ran && echo 0 || echo 1)" "$did $out"
out=$(python3 -B "$repo/scripts/gate_rust.py" --root "$repo" --check --stale 2>&1); rc=$?
check "the set of this repository covers every read, and every entry of it is still true" "$rc" "$out"

# Which suites start the real daemon (scripts/gate_suite_kinds.py): its own start, one through a library, none, and one that cannot be told.
k="$work/kinds"; mkdir -p "$k/scripts"
echo 'def go(): subprocess.Popen(["target/debug/kagentd", "serve"])' >"$k/scripts/some_lib.py"
echo 'import http.server' >"$k/scripts/fake_lib.py"
echo 'p = Popen([ROOT + "/target/debug/kagentd"])' >"$k/scripts/test-own-web.py"; echo 'import some_lib' >"$k/scripts/test-lib-web.py"
echo 'import fake_lib' >"$k/scripts/test-fake-web.py"; echo 'subprocess.run([PROGRAM])' >"$k/scripts/test-odd-web.py"; echo 'true' >"$k/scripts/test-plasmoid.sh"
out=$(python3 -B "$repo/scripts/gate_suite_kinds.py" --root "$k" 2>&1 | tr -s ' ' | tr '\n' ';')
check "a suite's kind: real by itself or by a library, none with a fake one, unknown when it cannot be told" "$([ "$out" = "none test-fake-web.py;real test-lib-web.py;unknown test-odd-web.py;real test-own-web.py;unknown test-plasmoid.sh;KINDS 2 real, 1 none, 2 unknown;" ] && echo 0 || echo 1)" "$out"

# Which suites --fast picks (scripts/gate_suites.py): through a chain of four libraries, two of which import each other.
c="$work/chain"; mkdir -p "$c/scripts"
echo 'import a_lib' >"$c/scripts/test-deep-web.py"; echo 'import b_lib' >"$c/scripts/a_lib.py"; echo 'from c_lib import x' >"$c/scripts/b_lib.py"
printf 'import b_lib\nimport d_lib\n' >"$c/scripts/c_lib.py"; echo 'x = 1' >"$c/scripts/d_lib.py"; echo 'import json' >"$c/scripts/test-other-web.py"
out=$(cd "$repo/scripts" && python3 -B -c 'import sys, gate_suites as g; print(*g.touched(sys.argv[1], g.suites(sys.argv[1]), {"scripts/d_lib.py"}))' "$c" 2>&1)
check "--fast picks a suite whose library is reached through a longer chain, and no other" "$([ "$out" = "test-deep-web.py" ] && echo 0 || echo 1)" "$out"

# What this machine is too old for (factory.md section 11.2.5): not run, not a failure, named in the last line; a broken suite still fails.
n=$(mk needs); rm -f "$n"/scripts/test-*-web.py "$n/scripts/test-plasmoid.sh"
mkdir -p "$work/needs-bin"; printf '#!/bin/sh\nexit 0\n' >"$work/needs-bin/google-chrome"; cp "$work/needs-bin/google-chrome" "$work/needs-bin/ss"; chmod +x "$work/needs-bin/"*
real_suites() { (cd "$n" && env -u KAGENT_GATE_CMD_SUITES PATH="$work/needs-bin:$PATH" bash scripts/gate.sh --serial-steps --only suites 2>&1); }
echo "print('2/2 checks')" >"$n/scripts/test-fine-web.py"; printf '# gate-needs: python 99.1\nthis is not python\n' >"$n/scripts/new_lib.py"
echo 'import new_lib' >"$n/scripts/test-late-web.py"; printf '# gate-needs: no_such_package 3\nraise SystemExit(1)\n' >"$n/scripts/test-pack-web.py"
printf "# gate-needs: python 3.6\nprint('1/1 checks')\n" >"$n/scripts/test-old-web.py"
out=$(real_suites); rc=$?
check "suites that cannot run here are left out with what they need, and the gate passes" "$([ $rc = 0 ] && has "$out" 'ok 2 suites, 3 checks, 2 cannot run here' && has "$(tail -1 <<<"$out")" '1 suite that needs python 99.1 or newer (this is 3.' && has "$(tail -1 <<<"$out")" ': late' && has "$(tail -1 <<<"$out")" '1 suite that needs no_such_package 3 or newer (not installed): pack' && echo 0 || echo 1)" "$out"
echo 'this is not python' >"$n/scripts/test-broken-web.py"; out=$(real_suites); rc=$?
check "a suite that does not run and does not say why is a failure" "$([ $rc = 1 ] && has "$out" 'SUITES FAILED 1 of 3: test-broken-web.py, 2 cannot run here' && has "$out" 'suite test-late-web.py: cannot run here: needs python 99.1' && echo 0 || echo 1)" "$out"
cat >"$work/needs-bin/cargo" <<'EOF'
#!/bin/bash
printf 'git 2.99 or newer (this is 2.34)\t%s\n' one two >"$KAGENT_TESTS_NOT_RUN"; echo "test result: ok. 7 passed"
EOF
chmod +x "$work/needs-bin/cargo"
out=$(cd "$n" && env -u KAGENT_GATE_CMD_TESTS PATH="$work/needs-bin:$PATH" bash scripts/gate.sh --serial-steps --only tests 2>&1); rc=$?
check "Rust tests that cannot run here are taken off the count and named in the last line" "$([ $rc = 0 ] && has "$out" '5 tests passed, 2 cannot run here' && has "$(tail -1 <<<"$out")" '2 tests that need git 2.99 or newer (this is 2.34)' && echo 0 || echo 1)" "$out"

# Two scripts that say what they need before they start anything.
out=$(cd "$repo" && KAGENT_DIST="$c/none" timeout 30 python3 -B scripts/test-shell-web.py 2>&1); rc=$?
check "test-shell-web.py without a build names the folder and KAGENT_DIST" "$([ $rc = 1 ] && has "$out" "no build of the window in $c/none" && has "$out" 'KAGENT_DIST' && ! has "$out" 'Traceback' && echo 0 || echo 1)" "$out"
out=$(cd "$repo" && KAGENT_DIST="$c/none" timeout 30 python3 -B scripts/take-screenshots.py --help 2>&1); rc=$?
check "take-screenshots.py --help prints its use and takes nothing" "$([ $rc = 0 ] && has "$out" 'usage: take-screenshots.py' && has "$out" '--showcase' && echo 0 || echo 1)" "$out"
