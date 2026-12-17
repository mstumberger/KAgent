#!/usr/bin/env python3
"""Run one engine over the test set on ONE pinned CPU core; write results/<engine>.json.

    python3 run.py ENGINE [--cpu N] [--runs 3] [--only PREFIX]

Per image: one warm-up read, then `runs` timed reads; the stored text is the last read.
Resumable: images already in the results file are skipped. Needs the venv of README.md.
"""
import argparse, json, os, resource, statistics, sys, time
from pathlib import Path

ap = argparse.ArgumentParser()
ap.add_argument("engine"); ap.add_argument("--cpu", type=int, default=5); ap.add_argument("--runs", type=int, default=3)
ap.add_argument("--only", default="")
a = ap.parse_args()
os.sched_setaffinity(0, {a.cpu})
for k in ("OMP_NUM_THREADS", "OPENBLAS_NUM_THREADS", "MKL_NUM_THREADS", "ORT_NUM_THREADS"):
    os.environ[k] = "1"
sys.path.insert(0, str(Path(__file__).parent))
from engines import ENGINES  # noqa: E402

here = Path(__file__).parent
man = json.loads((here / "manifest.json").read_text())
out = here / "results" / f"{a.engine}.json"; out.parent.mkdir(exist_ok=True)
res = json.loads(out.read_text()) if out.exists() else dict(engine=a.engine, images={})
t0 = time.perf_counter(); eng = ENGINES[a.engine](); res["init_s"] = round(time.perf_counter() - t0, 3)
res["version"] = eng.version(); res["cpu"] = a.cpu; res["cpus_allowed"] = sorted(os.sched_getaffinity(0))
for im in man["images"]:
    if not im["name"].startswith(a.only) or im["name"] in res["images"]:
        continue
    p = here / im["file"]; r = eng.read(p, im["lang"]); times = []  # the first read is the warm-up
    for _ in range(a.runs):
        t = time.perf_counter(); r = eng.read(p, im["lang"]); times.append(time.perf_counter() - t)
    res["images"][im["name"]] = dict(times=[round(x, 4) for x in times], median=round(statistics.median(times), 4), **r)
    print(a.engine, im["name"], res["images"][im["name"]]["median"], flush=True)
    out.write_text(json.dumps(res, ensure_ascii=False, indent=1))
own, kids = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss, resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
res["peak_rss_mb"] = round(max(own, kids) / 1024, 1); res["peak_rss_self_mb"] = round(own / 1024, 1); res["peak_rss_child_mb"] = round(kids / 1024, 1)
out.write_text(json.dumps(res, ensure_ascii=False, indent=1))
