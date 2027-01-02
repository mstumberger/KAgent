#!/usr/bin/env python3
"""Whether a change can matter to the Rust steps of scripts/gate.sh: clippy, tests, window, release (docs/specs/factory.md section 11.2.1).

Usage: gate_rust.py --root DIR --base COMMIT   what the change since COMMIT touches
       gate_rust.py --root DIR --check         does this file name every path outside crates/ and window/ that Rust reads? (the links step)
       gate_rust.py --root DIR --check --stale and is every entry still true? (scripts/test-gate.sh: an old entry only costs time)
The first form prints `UNREAD <commit> <n>` and exits 0 only when it is SURE that no changed file is read by a Rust step; a second line
`SCAN` says that a changed file is read by one test alone (SCANNED), which the gate then runs. In every other case, and on any doubt, it
prints `RUN <why>` and every step runs. Both forms print the findings of the check and exit 1 when there are any.

The rule is turned round on purpose: a path is Rust-relevant UNLESS it is under UNREAD and not in READ. A new folder, a file at the root, a
script, a skill, a workflow, a setting: all of them run every step without being named here."""
import argparse, os, re, subprocess, sys

# The only places that are not read by Rust code or its tests, but for READ. Everything else is Rust-relevant: crates/, window/, Cargo.*,
# .cargo/, rust-toolchain*, .gitignore, and also config/, workflows/, assets/ (compiled in), skills/, scripts/, plasmoid/, extension/,
# integrations/ (tests read them).
UNREAD = ("web/", "docs/", "README.md", "GLOSSARY.md", "CONTRIBUTING.md", "SECURITY.md", "AGENTS.md")
# (path, or a folder with its slash; the Rust file that reads it; how)
READ = [
    ("web/src/settings/coders/models.json", "crates/kagentd/src/tickets/desk/recommend.rs", "compiled into the daemon (include_str!)"),
    ("web/src/settings/registry.ts", "crates/kagentd/src/ui/tests.rs", "a test compares the daemon's list of settings pages with it"),
    ("web/public/whats-new/", "crates/kagentd/src/whats_new/tests.rs", "a test looks for every picture of the list"),
    ("docs/whats-new/list.json", "crates/kagentd/src/whats_new/mod.rs", "compiled into the daemon (include_str!)"),
    ("docs/WHATS-NEW.md", "crates/kagent-core/tests/whats_new.rs", "a test reads it"),
    ("docs/specs/alerts.md", "crates/kagentd/src/watch/ack/tests.rs", "a test compares the code with it (include_str!)"),
    ("docs/specs/flows.md", "crates/kagent-core/src/workflow/flow/check_tests.rs", "a test checks the example of it"),
    ("docs/specs/pr-readiness.md", "crates/kagentd/src/readiness/gh_tests.rs", "a test compares the code with it (include_str!)"),
    ("docs/specs/remote.md", "crates/kagent-core/src/remote/tests.rs", "a test compares the code with it (include_str!)"),
    ("docs/specs/remote-vectors.json", "crates/kagentd/src/remote/tests_vectors.rs", "a test reads it"),
    ("docs/specs/security-checks.md", "crates/kagentd/src/seccheck/tests_host_said.rs", "a test compares the code with it (include_str!)"),
    ("docs/GUIDE.md", "crates/kagentd/src/seccheck/tests_guide.rs", "a test compares the hardening guide with it"),
]
# crates/kagent-gateway/tests/program.rs asks git for these names in the WHOLE repository (no signing key, no password of one).
READ_NAMES = (".jks", ".keystore", ".p12", ".pfx", ".pepk", ".gradle", ".kts", ".properties", ".sh", ".py", ".yml")
# Read by one test and by nothing else: crates/kagentd/tests/no_token_address.rs (no address with the token in it). The gate runs that test alone.
SCANNED = ("web/src/",)

# Every Rust file that makes the path of the repository's root, and what it reads from there. A new one fails the check until someone has
# read it, put what it reads into READ or SCANNED, and listed it here.
ROOT_READERS = {
    "crates/kagentd/build.rs": "git status of crates/ and Cargo.*, the commit's name",
    "crates/kagentd/tests/no_token_address.rs": "web/src (SCANNED), scripts, plasmoid, extension, integrations, window/src, skills, workflows, config",
    "crates/kagentd/src/readiness/walk_tests.rs": "crates",
    "crates/kagentd/src/backup/tests_stores.rs": "crates",
    "crates/kagent-core/tests/testprog_guard.rs": "crates, window",
    "crates/kagent-core/tests/open_flags_guard.rs": "crates, window",
    "crates/kagent-core/tests/self_test/gate.rs": "crates, window",
    "crates/kagent-core/src/gitsafe_tests.rs": "crates",
    "crates/kagent-core/src/gitsafe/push_tests.rs": "crates",
    "crates/kagent-core/src/workflow/push_step_tests.rs": "crates",
    "crates/kagent-gateway/tests/program.rs": "the names of READ_NAMES, through git",
}
# A text in the code that looks like a read of an UNREAD path and is none: (file, text, why).
NO_READ = {
    ("crates/kagent-core/src/agent/results/file.rs", "../.."): "a bad id that a test refuses",
    ("crates/kagentd/src/paths.rs", "web/dist"): "the page the running daemon serves: build output that git ignores",
    ("crates/kagentd/tests/no_token_address.rs", "web/src"): "SCANNED",
    ("crates/kagentd/tests/no_token_address.rs", "web/src/old.ts"): "a file in the test's temporary folder",
    ("crates/kagentd/tests/no_token_address.rs", "docs"): "a folder the walk leaves out",
    ("crates/kagentd/tests/no_token_address.rs", "README.md"): "named, not read",
    ("crates/kagentd/tests/no_token_address.rs", "AGENTS.md"): "named, not read",
}

STRING = re.compile(r'"((?:[^"\\\n]|\\.)*)"')
UP = re.compile(r"^/?(?:\.\.?(?:/|$))*\.\.(?:/|$)")
ROOT_BY_PARENTS = re.compile(r"ancestors\(\)|parent\(\)[^;]{0,60}parent\(\)|join\(\"\.\.\"\)\s*\.join\(\"\.\.\"\)")


class Doubt(Exception):
    """The answer is not certain: every step runs."""


def under(path, places):
    return any(path == p or (p.endswith("/") and path.startswith(p)) for p in places)


def unread(path):
    """True when no Rust step reads this file, but for the one test of SCANNED."""
    return under(path, UNREAD) and not under(path, [r[0] for r in READ]) and not path.endswith(READ_NAMES)


def names_unread(text):
    """A text of the code that names an UNREAD path which READ does not cover (`docs` and `docs/specs` cover files nobody listed)."""
    first = text.split("/")[0]
    tops = {p.split("/")[0] for p in UNREAD}
    return first in tops and not under(text, [r[0] for r in READ]) and not under(text + "/", [r[0] for r in READ])


def git(root, *args):
    run = subprocess.run(["git", "--no-optional-locks", "-C", root, "-c", "core.fsmonitor=false", *args], capture_output=True)
    if run.returncode != 0:
        raise Doubt(f"git {args[0]} failed: {run.stderr.decode(errors='replace').strip()[:200]}")
    return run.stdout


def names(raw):
    return [os.fsdecode(n) for n in raw.split(b"\0") if n]


def changed(root, base):
    """(the base's commit, every path that differs from it): committed, staged, edited, deleted, renamed (both names) and untracked."""
    commit = git(root, "rev-parse", "--verify", "-q", f"{base}^{{commit}}").decode().strip()
    head = git(root, "rev-parse", "--verify", "-q", "HEAD^{commit}").decode().strip()
    if commit == head:
        raise Doubt("HEAD is the base")
    if git(root, "merge-base", commit, head).decode().strip() != commit:
        raise Doubt("the base is not an ancestor of HEAD")
    if any(n[:1] != "H" for n in names(git(root, "ls-files", "-v", "-z")) if n[:1].islower() or n[:1] == "S"):
        raise Doubt("git was told not to look at some files (assume-unchanged or skip-worktree)")
    files = names(git(root, "diff", "--name-only", "-z", "--no-renames", "--no-ext-diff", "--no-relative", "--ignore-submodules=none", commit, "--"))
    # The repository's own .gitignore only: a file that a private exclude list hides still counts.
    files += names(git(root, "ls-files", "-o", "-z", "--exclude-per-directory=.gitignore"))
    if not files:
        raise Doubt("no changed file was found")
    return commit, sorted(set(files))


def sources(root):
    for top in [t for t in ("crates", "window") if os.path.lexists(os.path.join(root, t))]:
        for folder, dirs, files in os.walk(os.path.join(root, top), onerror=stop):
            dirs[:] = [d for d in dirs if d not in ("target", "gen", "node_modules")]
            for f in files:
                if f.endswith(".rs") or f in ("Cargo.toml", "tauri.conf.json"):
                    path = os.path.join(folder, f)
                    with open(path, encoding="utf-8", errors="replace") as h:
                        yield os.path.relpath(path, root), h.read()


def stop(error):
    raise Doubt(str(error))


def findings(root, stale=False):
    """What Rust reads of the repository that this file does not know, and with `stale` the entries that no longer hold."""
    out, seen = [], {}
    for path, text in sources(root):
        seen[path] = text
        strings = {re.sub(r":\d+$", "", s).rstrip("/") or s for s in STRING.findall(text)}
        roots = path in ROOT_READERS
        ups = 1 if path.startswith("window/") else 2  # from the crate's folder, where a test runs, to the root
        if not roots and (path, "../..") not in NO_READ:
            if any(UP.match(s) and not UP.sub("", s) and s.count("..") >= ups for s in strings) or ("CARGO_MANIFEST_DIR" in text and ROOT_BY_PARENTS.search(text)):
                out.append(f"{path}: makes the path of the repository's root: read it, then add it to ROOT_READERS (and what it reads to READ)")
        for s in strings:
            up = UP.match(s)
            name = UP.sub("", s) if up else s
            if (up or roots) and names_unread(name) and (path, name) not in NO_READ:
                out.append(f"{path}: reads {name}, which no entry of READ covers")
    for name, reader, _ in READ if stale else ():
        if os.path.basename(name.rstrip("/")) not in seen.get(reader, ""):
            out.append(f"{reader} no longer reads {name}: correct READ")
    for reader in ROOT_READERS if stale else ():
        if reader not in seen:
            out.append(f"{reader} is gone: take it out of ROOT_READERS")
    return sorted(set(out))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", required=True)
    ap.add_argument("--base")
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--stale", action="store_true")
    a = ap.parse_args()
    try:
        found = findings(a.root, a.stale)
        if found:
            print("RUN scripts/gate_rust.py does not know every file that Rust reads:")
            print("\n".join(found))
            return 1
        if a.check:
            print(f"{len(READ)} files outside crates/ and window/, {len(ROOT_READERS)} readers of the root")
            return 0
        if not a.base:
            raise Doubt("no base")
        commit, files = changed(a.root, a.base)
        read = [f for f in files if not unread(f)]
        if read:
            print(f"RUN {len(read)} changed files can be read by a Rust step, the first: {read[0]!r}")
            return 0
        print(f"UNREAD {commit[:12]} {len(files)}")
        if any(under(f, SCANNED) for f in files):
            print("SCAN")
        return 0
    except (Doubt, OSError) as e:
        print(f"RUN {e}")
        return 1 if a.check else 0


if __name__ == "__main__":
    sys.exit(main())
