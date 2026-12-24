#!/usr/bin/env python3
"""The suites step of scripts/gate.sh (docs/specs/factory.md section 11.6): every UI and voice suite, at most two at once, each with ports of
its own, against the fresh web/dist and the debug daemon the gate built.

Usage: gate_suites.py --root DIR --work DIR [--jobs 2] [--timeout 900] [--changed FILE] [--serial a.py,b.py] [--all-failed]
`--all-failed` (the gate's --keep-going): the output of EVERY failed suite is printed, each under a line naming the suite and cut to its FAIL lines
and its last 60 lines; without it only the first failed suite's whole output is printed.
`--changed FILE` (the gate's --fast): the file holds the changed paths, one per line; only the suites they touch run.
Prints one summary line last (`SUITES ok 54 suites, 6841 checks` or `SUITES FAILED ...`) and, before it, the whole output of the FIRST suite
that failed. Exit status 0 when every suite passed."""
import argparse, concurrent.futures, glob, os, re, subprocess, sys, threading, time

VOICE = ["test-live.py", "test-pipeline.py"]
# Shell suites with no daemon and no browser (the install script against a temporary home).
SHELL = ["test-install.sh", "test-plasmoid.sh"]


def suites(root):
    names = sorted(os.path.basename(p) for p in glob.glob(os.path.join(root, "scripts", "test-*-web.py")))
    return names + [v for v in VOICE + SHELL if os.path.exists(os.path.join(root, "scripts", v))]


def imports_of(root, name):
    text = open(os.path.join(root, "scripts", name), errors="replace").read()
    libs = re.findall(r"^\s*(?:import|from)\s+([A-Za-z_][A-Za-z0-9_]*)", text, re.M)
    return {f"scripts/{lib}.py" for lib in libs if os.path.exists(os.path.join(root, "scripts", lib + ".py"))}


def touched(root, names, changed):
    """The suites whose sources changed: the suite, a library it imports (one level), or a name of a changed web/src path found in it."""
    daemon_changed = any(c.startswith(("crates/", "Cargo.")) for c in changed)
    tokens = set()
    for c in changed:
        if c.startswith("web/src/"):
            parts = c[len("web/src/"):].rsplit(".", 1)[0].split("/")
            tokens.update(p.lower() for p in parts if len(p) >= 4 and p not in ("index", "views", "components", "styles"))
    out = []
    for n in names:
        text = open(os.path.join(root, "scripts", n), errors="replace").read().lower()
        libs = imports_of(root, n)
        for lib in list(libs):
            libs |= imports_of(root, os.path.basename(lib))
        if (daemon_changed and n in VOICE) or f"scripts/{n}" in changed or libs & set(changed) or any(re.search(r"\b" + re.escape(t) + r"\b", text) for t in tokens):
            out.append(n)
    return out


TAIL = 60


def bounded(text):
    """The FAIL lines of a suite's output, then its last TAIL lines (a FAIL line inside the tail is not printed twice)."""
    lines = text.splitlines()
    tail = lines[-TAIL:]
    head = [l for l in lines[: len(lines) - len(tail)] if re.match(r"\s*(FAIL|ERRORS?)\b", l)]
    omitted = len(lines) - len(tail) - len(head)
    return "\n".join(head + ([f"... ({omitted} other lines left out)"] if omitted > 0 else []) + tail)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", required=True)
    ap.add_argument("--work", required=True)
    ap.add_argument("--jobs", type=int, default=2)
    ap.add_argument("--timeout", type=int, default=900)
    ap.add_argument("--changed")
    ap.add_argument("--serial", default="")
    ap.add_argument("--all-failed", action="store_true")
    a = ap.parse_args()
    names = suites(a.root)
    if a.changed:
        changed = {l.strip() for l in open(a.changed) if l.strip()}
        names = touched(a.root, names, changed)
    if not names:
        print("SUITES ok 0 suites (none touched by the change)")
        return 0
    serial = [n for n in a.serial.split(",") if n]
    # Ports of this gate: a block of 200 by its pid, two slots of 50 inside it (a suite uses base, +1, +100 and +101).
    block = 20000 + (os.getpid() % 60) * 200
    slots = [{"KAGENT_TEST_PORT": str(block + 50 * k), "KAGENT_TEST_CDP": str(9400 + (os.getpid() % 60) * 2 + k)} for k in range(max(1, a.jobs))]
    free, lock = list(range(len(slots))), threading.Lock()
    outdir = os.path.join(a.work, "suites")
    os.makedirs(outdir, exist_ok=True)
    results, done = {}, [0]

    def one(name):
        with lock:
            slot = free.pop(0)
        env = dict(os.environ, KAGENT_DIST=os.path.join(a.root, "web", "dist"), KAGENT_NO_BUILD="1", **slots[slot])
        env.pop("KAGENT_TEST_DAEMON_PORT", None)
        cmd = ["bash", f"scripts/{name}"] if name.endswith(".sh") else [sys.executable, f"scripts/{name}"]
        out = os.path.join(outdir, name + ".out")
        t0 = time.time()
        try:
            with open(out, "w") as f:
                rc = subprocess.run(cmd, cwd=a.root, env=env, stdout=f, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, timeout=a.timeout, start_new_session=True).returncode
        except subprocess.TimeoutExpired:
            rc = "timed out after %d s" % a.timeout
        with lock:
            free.append(slot)
            done[0] += 1
            if sys.stderr.isatty():
                print(f"\r[gate] suites {done[0]}/{len(names)}", end="", file=sys.stderr, flush=True)
        text = open(out, errors="replace").read()
        m = re.findall(r"(\d+)/(\d+) checks", text)
        passed, total = (int(m[-1][0]), int(m[-1][1])) if m else (0, 0)
        results[name] = (rc, passed, total, time.time() - t0, out)

    parallel = [n for n in names if n not in serial]
    with concurrent.futures.ThreadPoolExecutor(max_workers=max(1, a.jobs)) as pool:
        list(pool.map(one, parallel))
    for n in names:
        if n in serial:
            one(n)
    bad = [n for n in names if results[n][0] != 0]
    for n in names:
        rc, p, t, secs, _ = results[n]
        print(f"suite {n}: {'ok' if n not in bad else 'FAILED (' + str(rc) + ')'} {p}/{t} checks, {secs:.0f} s")
    if bad:
        if a.all_failed:
            for n in bad:
                print(f"\n===== the output of {n} (FAIL lines and the last {TAIL} lines) =====")
                print(bounded(open(results[n][4], errors="replace").read()))
        else:
            first = bad[0]
            print(f"\n===== the whole output of {first} =====")
            print(open(results[first][4], errors="replace").read())
        print(f"SUITES FAILED {len(bad)} of {len(names)}: {', '.join(bad)}")
        return 1
    print(f"SUITES ok {len(names)} suites, {sum(results[n][1] for n in names)} checks")
    return 0


sys.exit(main())
