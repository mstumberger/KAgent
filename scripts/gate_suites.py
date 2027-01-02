#!/usr/bin/env python3
"""The suites step of scripts/gate.sh (docs/specs/factory.md section 11.6): every UI and voice suite, `--jobs` (1 to 8) at once, each with ports of
its own, against the fresh web/dist and the debug daemon the gate built.

Ports: a gate run has the block of 200 from 20000 + n * 200, n being pid % 60 or the next one whose ports nothing listens on; slot k has KAGENT_TEST_PORT = block + 10 * k and may use that port, +1, +100
and +101 (so 8 slots end at block + 171 and never meet). KAGENT_TEST_CDP = 9400 + n * 8 + k: 9400 to 9879, the same stride for every
`--jobs`, so two runs with different numbers never meet either. The `--serial` suites run after the others, one at a time;
only a suite of BESIDE_SERIAL may still be running then. The LONG suites start first.

Usage: gate_suites.py --root DIR --work DIR [--jobs 2] [--timeout 900] [--changed FILE] [--serial a.py,b.py] [--serial-after FILE] [--all-failed]
`--all-failed` (the gate's --keep-going): the output of EVERY failed suite is printed, each under a line naming the suite and cut to its FAIL lines
and its last 60 lines; without it only the first failed suite's whole output is printed.
`--changed FILE` (the gate's --fast): the file holds the changed paths, one per line; only the suites they touch run.
`--serial-after FILE` (the gate's lanes): the serial suites wait until FILE exists, which the gate makes when no other step runs; the seconds of that
wait go to WORK/waited.
Prints one summary line last (`SUITES ok 54 suites, 6841 checks` or `SUITES FAILED ...`) and, before it, the whole output of the FIRST suite
that failed. Exit status 0 when every suite passed.
A suite whose own file or library says `# gate-needs: python 3.12` (or a Python package and its first version that will do) among its first ten
lines, on a machine that has less, is not run: neither a pass nor a failure. Its line says what it needs, and WORK/suites.notrun says it for the gate.
A suite has `--timeout` seconds, or what a line `# gate-timeout: N` among its first ten says. A suite out of time is ended with its whole
process group: SIGTERM, `--grace` seconds in which its traps run, then SIGKILL for what is left. SIGTERM to this script (the gate stops its lanes)
does the same to every suite that runs, with STOP_GRACE seconds, and no other suite starts."""
import argparse, concurrent.futures, glob, importlib, importlib.metadata, os, re, signal, socket, subprocess, sys, threading, time

MAX_JOBS = 8
STOP_GRACE = 6  # below the 10 s that the gate gives this script
VOICE = ["test-live.py", "test-pipeline.py"]
# Shell suites with no daemon and no browser (the install script against a temporary home, the preflight script against made-up machines).
SHELL = ["test-install.sh", "test-plasmoid.sh", "test-preflight.sh"]
# Suites that start the debug daemon on a temporary home and speak plain HTTP to it, with no browser.
DAEMON = ["test-v004-daemon.py"]
# Longest first, so that no long suite starts when the others are done: every suite of about a minute or more, by the times measured 2026-12-29 with
# eight at once (158 s down to 59 s). KAGENT_GATE_TIMES of the gate gives the times to renew it with.
LONG = ["test-settings-agent-web.py", "test-install.sh", "test-sidebar-web.py", "test-install-stops-fail.sh", "test-install-stops-int.sh", "test-install-stops-kill.sh",
        "test-settings-layout-web.py", "test-settings-work-web.py", "test-shell-web.py", "test-work-web.py", "test-settings-split-web.py", "test-network-web.py"]
# May still be running while the serial suites run: a shell script that mostly waits, with no browser and no daemon.
BESIDE_SERIAL = ["test-install.sh"]
# Serial suites that run beside each other, and beside no other suite: both wait on the clock and hardly compute.
PAIRS = [("test-live.py", "test-pipeline.py")]


def suites(root):
    names = sorted(os.path.basename(p) for p in glob.glob(os.path.join(root, "scripts", "test-*-web.py")))
    names += sorted(os.path.basename(p) for p in glob.glob(os.path.join(root, "scripts", "test-install-stops-*.sh")))  # the parts of test-install.sh that run beside it
    return names + [v for v in VOICE + SHELL + DAEMON if os.path.exists(os.path.join(root, "scripts", v))]


def limit_of(root, name, default):
    """The seconds a suite may run: its own `# gate-timeout: N` header line, else the default."""
    with open(os.path.join(root, "scripts", name), errors="replace") as f:
        head = "".join(f.readline() for _ in range(10))
    m = re.search(r"^# gate-timeout: (\d+)\s*$", head, re.M)
    return int(m.group(1)) if m else default


def version_of(name):
    """The version of Python or of an installed package as numbers, or None."""
    if name == "python":
        return sys.version_info[:3]
    try:
        text = importlib.metadata.version(name)
    except importlib.metadata.PackageNotFoundError:  # a copy on PYTHONPATH has no such data: what the module says of itself
        try:
            text = str(getattr(importlib.import_module(name), "__version__", "0"))
        except ImportError:
            return None
    return tuple(int(n) for n in re.findall(r"\d+", text)[:3])


def lacking(root, name):
    """What this machine lacks for a suite (`python 3.12 or newer (this is 3.10)`), by the `# gate-needs:` lines of it and its libraries; "" when nothing."""
    out = set()
    for path in [f"scripts/{name}", *sorted(libraries_of(root, name))]:
        with open(os.path.join(root, path), errors="replace") as f:
            head = "".join(f.readline() for _ in range(10))
        for what, need in re.findall(r"^# gate-needs: (\S+) (\d+(?:\.\d+)*)\s*$", head, re.M):
            have, parts = version_of(what), tuple(int(n) for n in need.split("."))
            if have is None:
                out.add(f"{what} {need} or newer (not installed)")
            elif have[: len(parts)] < parts:
                out.add(f"{what} {need} or newer (this is {'.'.join(str(n) for n in have[:2])})")
    return "; ".join(sorted(out))


def not_run(work, blocked):
    """Say each suite that cannot run here, and write the one line for the gate: how many, which, and what they need."""
    for n, why in blocked.items():
        print(f"suite {n}: cannot run here: needs {why}")
    by_why = {}
    for n, why in blocked.items():
        by_why.setdefault(why, []).append(re.sub(r"^test-|(-web)?\.(py|sh)$", "", n))
    with open(os.path.join(work, "suites.notrun"), "w") as f:
        f.write(" and ".join(f"{len(ns)} {'suite that needs' if len(ns) == 1 else 'suites that need'} {why}: {' '.join(ns)}" for why, ns in by_why.items()))


def group_gone(proc, seconds):
    """True when no process of the suite's group is left, waiting up to `seconds` for that."""
    end = time.monotonic() + seconds
    while True:
        proc.poll()  # a suite that ended is reaped here, or it would still count as a member
        try:
            os.killpg(proc.pid, 0)
        except ProcessLookupError:
            return True
        if time.monotonic() >= end:
            return False
        time.sleep(0.05)


def signal_group(proc, sig):
    try:
        os.killpg(proc.pid, sig)
    except ProcessLookupError:
        pass  # the last one ended meanwhile


class Stopped(Exception):
    """SIGTERM came."""


running, starting, stopping = set(), threading.Lock(), threading.Event()


def on_term(_sig, _frame):
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
    raise Stopped()


def end_all():
    """End every suite that runs, and let no other start."""
    with starting:
        stopping.set()
        procs = list(running)
    for p in procs:
        signal_group(p, signal.SIGTERM)
    end = time.monotonic() + STOP_GRACE
    for p in procs:
        if not group_gone(p, max(0, end - time.monotonic())):
            signal_group(p, signal.SIGKILL)


def run_suite(cmd, limit, grace, **popen):
    """The exit status of the suite, or the words of its timeout. It has a session of its own, so its group is it and its children."""
    with starting:
        if stopping.is_set():
            return "not started"
        proc = subprocess.Popen(cmd, start_new_session=True, **popen)
        running.add(proc)
    try:
        return proc.wait(timeout=limit)
    except subprocess.TimeoutExpired:
        signal_group(proc, signal.SIGTERM)
        if not group_gone(proc, grace):
            signal_group(proc, signal.SIGKILL)
        proc.wait()
        return "timed out after %d s" % limit
    finally:
        with starting:
            running.discard(proc)


def imports_of(root, name):
    text = open(os.path.join(root, "scripts", name), errors="replace").read()
    libs = re.findall(r"^\s*(?:import|from)\s+([A-Za-z_][A-Za-z0-9_]*)", text, re.M)
    return {f"scripts/{lib}.py" for lib in libs if os.path.exists(os.path.join(root, "scripts", lib + ".py"))}


def libraries_of(root, name):
    """Every library a suite reaches: those it imports, those they import, and so on (libraries that import each other are read once)."""
    found, todo = set(), [name]
    while todo:
        new = imports_of(root, todo.pop()) - found
        found |= new
        todo += [os.path.basename(lib) for lib in new]
    return found


def touched(root, names, changed):
    """The suites whose sources changed: the suite, a library it reaches, or a name of a changed web/src path found in it."""
    daemon_changed = any(c.startswith(("crates/", "Cargo.")) for c in changed)
    tokens = set()
    for c in changed:
        if c.startswith("web/src/"):
            parts = c[len("web/src/"):].rsplit(".", 1)[0].split("/")
            tokens.update(p.lower() for p in parts if len(p) >= 4 and p not in ("index", "views", "components", "styles"))
    out = []
    for n in names:
        text = open(os.path.join(root, "scripts", n), errors="replace").read().lower()
        if (daemon_changed and n in VOICE + DAEMON) or f"scripts/{n}" in changed or libraries_of(root, n) & set(changed) or any(re.search(r"\b" + re.escape(t) + r"\b", text) for t in tokens):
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


def ports_of(n, jobs):
    """Every port the slots of block n may use (the module docstring)."""
    block = 20000 + n * 200
    return [block + 10 * k + d for k in range(jobs) for d in (0, 1, 100, 101)] + [9400 + n * MAX_JOBS + k for k in range(jobs)]


def free_block(start, jobs):
    """The first block from `start` on whose ports nothing listens: another program's port inside a block (an IDE's helper on 30000, seen
    2026-12-29) made every suite of that slot fail at its start. None when all 60 are taken."""
    for i in range(60):
        n = (start + i) % 60
        try:
            for port in ports_of(n, jobs):
                with socket.socket() as s:
                    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
                    s.bind(("127.0.0.1", port))
        except OSError:
            continue
        return n
    return None


def waited(path, note):
    """Wait until `path` exists, and write the whole seconds of the wait to `note`. No limit: the steps it waits for have their own end."""
    t0 = time.monotonic()
    while not os.path.exists(path):
        time.sleep(0.1)
    with open(note, "w") as f:
        f.write(str(int(time.monotonic() - t0)))


def groups(serial):
    """The serial suites in the order they run: the members of a pair together, every other one alone."""
    out = []
    for n in serial:
        if not any(n in g for g in out):
            out.append(next(([m for m in p if m in serial] for p in PAIRS if n in p), [n]))
    return out


def run_all(names, parallel, serial, one, a):
    pool = concurrent.futures.ThreadPoolExecutor(max_workers=a.jobs)
    futures = {n: pool.submit(one, n) for n in parallel}
    for n in parallel:
        if n not in BESIDE_SERIAL:
            futures[n].result()
    if a.serial_after and any(n in serial for n in names):
        waited(a.serial_after, os.path.join(a.work, "waited"))
    for group in groups([n for n in names if n in serial]):
        # Never in this thread: SIGTERM is taken here, and must not meet a half started suite.
        for f in [pool.submit(one, n) for n in group]:
            f.result()
    for n in parallel:
        futures[n].result()
    pool.shutdown()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", required=True)
    ap.add_argument("--work", required=True)
    ap.add_argument("--jobs", type=int, default=2)
    ap.add_argument("--timeout", type=int, default=900)
    ap.add_argument("--grace", type=float, default=10)
    ap.add_argument("--changed")
    ap.add_argument("--serial", default="")
    ap.add_argument("--serial-after")
    ap.add_argument("--all-failed", action="store_true")
    a = ap.parse_args()
    if not 1 <= a.jobs <= MAX_JOBS:
        ap.error("--jobs takes a number from 1 to %d" % MAX_JOBS)
    names = suites(a.root)
    if a.changed:
        changed = {l.strip() for l in open(a.changed) if l.strip()}
        names = touched(a.root, names, changed)
    if not names:
        print("SUITES ok 0 suites (none touched by the change)")
        return 0
    blocked = {n: why for n in names if (why := lacking(a.root, n))}
    names = [n for n in names if n not in blocked]
    not_run(a.work, blocked)
    serial = [n for n in a.serial.split(",") if n]
    # Ports of this gate and of each slot: see the module docstring.
    n = free_block(os.getpid() % 60, a.jobs)
    if n is None:
        print("SUITES failed: no block of test ports is free (each of the 60 blocks from 20000 has a port another program listens on)")
        return 1
    block = 20000 + n * 200
    slots = [{"KAGENT_TEST_PORT": str(block + 10 * k), "KAGENT_TEST_CDP": str(9400 + n * MAX_JOBS + k)} for k in range(a.jobs)]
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
        with open(out, "w") as f:
            rc = run_suite(cmd, limit_of(a.root, name, a.timeout), a.grace, cwd=a.root, env=env, stdout=f, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
        with lock:
            free.append(slot)
            done[0] += 1
            if sys.stderr.isatty():
                print(f"\r[gate] suites {done[0]}/{len(names)}", end="", file=sys.stderr, flush=True)
        text = open(out, errors="replace").read()
        m = re.findall(r"(\d+)/(\d+) checks", text)
        passed, total = (int(m[-1][0]), int(m[-1][1])) if m else (0, 0)
        results[name] = (rc, passed, total, time.time() - t0, out)

    parallel = [n for n in LONG if n in names and n not in serial] + [n for n in names if n not in serial and n not in LONG]
    signal.signal(signal.SIGTERM, on_term)
    try:
        run_all(names, parallel, serial, one, a)
    except Stopped:
        end_all()
        sys.stdout.flush()
        os._exit(143)  # the threads still wait for their suites
    signal.signal(signal.SIGTERM, signal.SIG_DFL)
    bad = [n for n in names if results[n][0] != 0]
    tail = f", {len(blocked)} cannot run here" if blocked else ""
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
        print(f"SUITES FAILED {len(bad)} of {len(names)}: {', '.join(bad)}" + tail)
        return 1
    print(f"SUITES ok {len(names)} suites, {sum(results[n][1] for n in names)} checks" + tail)
    return 0


if __name__ == "__main__":
    sys.exit(main())
