#!/usr/bin/env python3
"""Why does the same llama-server command give about 61 or about 36 tokens per second? (local-models.md section 13G)

The OWNER runs this on a quiet machine, one labelled run per condition, turning ONE condition on or off between runs by hand:

    python3 -I scripts/llama-probe.py --server http://127.0.0.1:8080 --label quiet
    (start a browser video, then)
    python3 -I scripts/llama-probe.py --server http://127.0.0.1:8080 --label browser-video
    python3 -I scripts/llama-probe.py --report

A run sends 3 short completions (a fixed harmless prompt, at most 256 tokens, temperature 0, seed 42, no prompt cache) to the address given,
and records around them what could explain a slow state: the GPU (nvidia-smi, the two read-only queries), the processes that hold
graphics memory, CPU governor and frequencies, load and the top CPU users, temperatures, power profile, swap activity, and the speed the
server itself reports (`timings`). `--report` compares the labelled runs and names the condition with the largest effect.
It starts, stops and changes nothing: no server, no setting, no process. The address must be on this machine (an IP literal in 127.0.0.0/8
or ::1, or localhost); no proxy, no redirect. An API key, if the server needs one, is read from the variable LLAMA_PROBE_API_KEY and never printed.
Output: plans/facts-llama-speed.md (`--out` changes it). Exit 0 ok, 1 self-test or report problem, 2 usage or connection error.
"""
import argparse
import importlib.util
import ipaddress
import json
import os
import re
import statistics
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request

_spec = importlib.util.spec_from_file_location("llama_probe_sys", os.path.join(os.path.dirname(os.path.abspath(__file__)), "llama_probe_sys.py"))
S = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(S)

PROMPT = "Write a short paragraph about how a lighthouse helps ships find their way at night."
MAX_TOKENS, MAX_REPEATS = 256, 10
LABEL = re.compile(r"^[a-z0-9][a-z0-9._-]{0,39}$")
START, END = "<!-- report:start -->", "<!-- report:end -->"
NOISE_PERCENT = 5.0
CONDITIONS = """Conditions to turn on or off, ONE at a time (label each run; `quiet` first, with nothing else running):
  quiet            nothing but the desktop; no build, no video, no other model
  other-gpu-app    another program holding video memory, e.g. the python with a model on card 0 (nvidia-smi shows it)
  browser-video    a video playing in the browser, hardware decoding on
  build            a compile running (cargo build) on all cores
  power-saver / power-performance   the desktop power profile switched by hand
  governor-powersave / governor-performance   the CPU governor as your own tool sets it
  compositor-off   desktop effects suspended (KDE: Alt+Shift+F12), if you use them
  server-flags     the server restarted by YOU with one flag changed (--split-mode, --no-mmap, -t); say which in --note
Between runs wait until the GPU is idle again (nvidia-smi utilization 0). Run the same label twice if a result looks odd."""


def loopback(url):
    p = urllib.parse.urlparse(url)
    if p.scheme != "http" or p.username or p.password or not p.hostname:
        return False
    if p.hostname == "localhost":
        return True
    try:
        return ipaddress.ip_address(p.hostname).is_loopback
    except ValueError:
        return False


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        raise urllib.error.HTTPError(req.full_url, code, "redirects are refused: the prompt goes only to the address given", headers, fp)


OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())


def complete(server, n_predict, model=None, timeout=300):
    if not loopback(server):
        raise ValueError(f"{server} is not an http address on this machine: the probe talks only to loopback")
    body = {"prompt": PROMPT, "n_predict": min(int(n_predict), MAX_TOKENS), "temperature": 0, "seed": 42, "cache_prompt": False, "stream": False}
    if model:
        body["model"] = model
    headers = {"Content-Type": "application/json"}
    if os.environ.get("LLAMA_PROBE_API_KEY"):
        headers["Authorization"] = "Bearer " + os.environ["LLAMA_PROBE_API_KEY"]
    req = urllib.request.Request(server.rstrip("/") + "/completion", data=json.dumps(body).encode(), method="POST", headers=headers)
    with OPENER.open(req, timeout=timeout) as r:
        t = json.loads(r.read()).get("timings") or {}
    return {k: t.get(k) for k in ("predicted_per_second", "prompt_per_second", "predicted_n", "prompt_n")}


def record_run(server, label, repeats, n_predict, model=None, note="", runner=S.run_program, proc_root="/proc", sys_root="/sys"):
    before = S.snapshot(runner, proc_root, sys_root)
    ticks0, t0 = S.proc_ticks(proc_root), time.time()
    reps = [complete(server, n_predict, model) for _ in range(repeats)]
    ticks1, t1 = S.proc_ticks(proc_root), time.time()
    after = S.snapshot(runner, proc_root, sys_root)
    swap = {k: after["vmstat"].get(k, 0) - before["vmstat"].get(k, 0) for k in before["vmstat"]}
    return {"label": label, "note": note, "time": time.strftime("%Y-%m-%d %H:%M:%S"), "repeats": reps, "seconds": round(t1 - t0, 1),
            "swap_pages_during": swap, "cpu_users": S.top_cpu(ticks0, ticks1, t1 - t0), "before": before, "after": after}


def speeds(run, key="predicted_per_second"):
    return [r[key] for r in run["repeats"] if isinstance(r.get(key), (int, float))]


def run_markdown(run):
    g, p = speeds(run), speeds(run, "prompt_per_second")
    rows = "\n".join(f"| {i + 1} | {r.get('predicted_per_second')} | {r.get('prompt_per_second')} | {r.get('predicted_n')} |" for i, r in enumerate(run["repeats"]))
    return (f"\n## Run: {run['label']} ({run['time']})\n\n{('Note: ' + run['note']) if run['note'] else ''}\n\n"
            f"| repeat | generation tok/s | prompt tok/s | tokens made |\n|---|---|---|---|\n{rows}\n\n"
            f"Median generation {statistics.median(g) if g else 'none'} tok/s, prompt {statistics.median(p) if p else 'none'} tok/s.\n\n"
            f"```json\n{json.dumps(run, sort_keys=True)}\n```\n")


def append_run(path, run):
    os.makedirs(os.path.dirname(os.path.abspath(path)), exist_ok=True)
    if not os.path.exists(path):
        with open(path, "w", encoding="utf-8") as f:
            f.write(f"# Llama speed probe (scripts/llama-probe.py)\n\n{START}\nNo report yet: run `python3 -I scripts/llama-probe.py --report`.\n{END}\n")
    with open(path, "a", encoding="utf-8") as f:
        f.write(run_markdown(run))


def load_runs(path):
    with open(path, encoding="utf-8") as f:
        return [json.loads(b) for b in re.findall(r"```json\n(.*?)\n```", f.read(), re.S)]


def facts_line(run):
    b, a = run["before"], run["after"]
    gpus = b["gpu"]["gpus"]
    gpu = "GPU not measured"
    if isinstance(gpus, list) and gpus:
        gpu = "; ".join(f"gpu{int(g.get('index', 0))} util {g.get('utilization.gpu')}% pstate {g.get('pstate')} sm {g.get('clocks.sm')} MHz "
                        f"mem {g.get('memory.used')} MiB" for g in gpus)
    apps = b["gpu"].get("compute_apps")
    napps = len(apps) if isinstance(apps, list) else "?"
    cpu = b["cpu"]
    mhz = cpu["mhz"]["mean"] if isinstance(cpu["mhz"], dict) else "?"
    top = ", ".join(f"{u['name']} {u['cpu_percent']}%" for u in run["cpu_users"]["top"][:3])
    return (f"{gpu}; compute apps {napps}; load {b['load']}; governor {cpu['governors']}, mean {mhz} MHz; profile {cpu['platform_profile']}; "
            f"swap pages {run['swap_pages_during']}; top CPU: {top}; after: {a['gpu']['gpus'][0].get('pstate') if isinstance(a['gpu']['gpus'], list) and a['gpu']['gpus'] else '?'}")


def report(runs):
    by = {}
    for r in runs:
        by.setdefault(r["label"], []).append(r)
    stats = {}
    for label, rs in by.items():
        v = [x for r in rs for x in speeds(r)]
        if v:
            stats[label] = {"median": statistics.median(v), "spread": max(v) - min(v), "n": len(v), "run": rs[-1]}
    if len(stats) < 2:
        return "Report: need at least two labelled runs with a measured speed (a `quiet` one first)."
    base = "quiet" if "quiet" in stats else max(stats, key=lambda k: stats[k]["median"])
    b = stats[base]
    lines = [f"Baseline: `{base}`, median {b['median']:.1f} tok/s (spread {b['spread']:.1f}, {b['n']} repeats).", "",
             "| condition | median tok/s | spread | change against baseline |", "|---|---|---|---|"]
    effects = {}
    for label, s in sorted(stats.items(), key=lambda kv: -kv[1]["median"]):
        eff = 100.0 * (b["median"] - s["median"]) / b["median"] if b["median"] else 0.0
        effects[label] = eff
        lines.append(f"| {label} | {s['median']:.1f} | {s['spread']:.1f} | {'baseline' if label == base else f'{-eff:+.1f} %'} |")
    others = {k: v for k, v in effects.items() if k != base}
    worst = max(others, key=others.get)
    w = stats[worst]
    lines.append("")
    if others[worst] < NOISE_PERCENT or abs(b["median"] - w["median"]) <= max(b["spread"], w["spread"]):
        lines.append(f"Largest effect: `{worst}` with {-others[worst]:+.1f} % ({b['median']:.1f} to {w['median']:.1f} tok/s), but it is within the "
                     f"noise (below {NOISE_PERCENT:.0f} % or within the spread of a label): NO condition is named. Repeat the runs, or try other conditions.")
    else:
        lines.append(f"Largest effect: `{worst}` slows generation by {others[worst]:.1f} % ({b['median']:.1f} to {w['median']:.1f} tok/s).")
    lines += ["", f"Facts of `{base}`: {facts_line(b['run'])}", f"Facts of `{worst}`: {facts_line(w['run'])}", "",
              "This names a condition that goes with the slow state; it does not prove the cause. Turn it off again and check that the speed comes back."]
    return "\n".join(lines)


def write_report(path):
    text = report(load_runs(path))
    with open(path, encoding="utf-8") as f:
        doc = f.read()
    i, j = doc.find(START), doc.find(END)
    new = f"{START}\n\n## Report ({time.strftime('%Y-%m-%d %H:%M:%S')})\n\n{text}\n\n{END}"
    with open(path, "w", encoding="utf-8") as f:
        f.write(doc[:i] + new + doc[j + len(END):] if 0 <= i < j else doc + "\n" + new + "\n")
    return text


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", help="http://127.0.0.1:PORT of a llama-server that the owner started")
    ap.add_argument("--label", help="the condition of this run, e.g. quiet, browser-video")
    ap.add_argument("--note", default="", help="free text, e.g. the server flag you changed")
    ap.add_argument("--model", help="model name when the server is a router")
    ap.add_argument("--repeats", type=int, default=3)
    ap.add_argument("--tokens", type=int, default=128, help=f"tokens to make per completion (at most {MAX_TOKENS})")
    ap.add_argument("--out", default="plans/facts-llama-speed.md")
    ap.add_argument("--report", action="store_true", help="compare the labelled runs in the output file")
    ap.add_argument("--conditions", action="store_true", help="print the list of conditions and stop")
    ap.add_argument("--self-test", action="store_true")
    a = ap.parse_args(argv)
    if a.self_test:
        spec = importlib.util.spec_from_file_location("llama_probe_test", os.path.join(os.path.dirname(os.path.abspath(__file__)), "llama_probe_test.py"))
        t = importlib.util.module_from_spec(spec)
        sys.modules["llama_probe_test"] = t
        spec.loader.exec_module(t)
        return t.self_test(sys.modules[__name__])
    if a.conditions:
        print(CONDITIONS)
        return 0
    if a.report:
        if not os.path.exists(a.out):
            print(f"no file {a.out}: record runs first", file=sys.stderr)
            return 2
        print(write_report(a.out))
        return 0
    if not a.server or not a.label:
        print("--server and --label are needed (or --report, --conditions, --self-test)", file=sys.stderr)
        return 2
    if not LABEL.match(a.label) or not 1 <= a.repeats <= MAX_REPEATS or not 1 <= a.tokens <= MAX_TOKENS:
        print(f"label: lower case letters, digits, . _ - (40 at most); repeats 1 to {MAX_REPEATS}; tokens 1 to {MAX_TOKENS}", file=sys.stderr)
        return 2
    if not loopback(a.server):
        print("the server must be an http address on this machine (127.x.x.x, ::1 or localhost)", file=sys.stderr)
        return 2
    try:
        run = record_run(a.server, a.label, a.repeats, a.tokens, a.model, a.note)
    except (OSError, ValueError, urllib.error.URLError) as e:
        print(f"the run failed: {type(e).__name__}: {e}", file=sys.stderr)
        return 2
    append_run(a.out, run)
    print(f"run `{a.label}` recorded in {a.out}: generation {speeds(run)} tok/s")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
