#!/usr/bin/env python3
"""Measure the speed of the conversation view (docs/specs/ui-performance.md section 2): a 400 message conversation opened, a 6000
character answer streamed in 300 pieces, the switch to another view and back. Prints a table, writes JSON.

    scripts/perf-web.py [--runs N] [--out FILE] [--dist DIR]

--dist names a build made with `vite build --mode perf` (it has the render counter); without it one is built in a temporary
directory. Run from the repo root. Several runs print each and the best of them for the timings."""
import tempfile
import argparse
import asyncio
import json
import sys
import perf_web_lib as pl

ap = argparse.ArgumentParser()
ap.add_argument("--runs", type=int, default=1)
ap.add_argument("--out", default=tempfile.gettempdir() + "/kagent-perf.json")
ap.add_argument("--dist")
args = ap.parse_args()
dist = args.dist or pl.build_perf()
try:
    results = asyncio.run(pl.runs(dist, args.runs))
finally:
    pl.cleanup(dist, not args.dist)
for i, r in enumerate(results):
    print(f"--- run {i + 1}")
    print(pl.table(r))
json.dump(results, open(args.out, "w"), indent=1)
print(f"written {args.out}")
sys.exit(0)
