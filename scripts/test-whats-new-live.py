#!/usr/bin/env python3
"""The live walk of What's new (docs/specs/whats-new.md section 10): every entry of the newest version walked against a real
throwaway daemon and the real page, with fakes for everything outside. Exit status 1 on any fail.

Usage: python3 scripts/test-whats-new-live.py [--only id,id] [--shots DIR] [--keep-home]
Builds nothing: target/debug/kagentd and web/dist must be fresh. Ports 7931 to 7949 (KAGENT_TEST_PORT moves the block)."""
import argparse, asyncio, glob, json, os, sys, tempfile, time, traceback

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from whats_new_live import walks
from whats_new_live.harness import ROOT, Failed, NotLive, Stack


def entries():
    """(version, {id: area}) of the newest version's entry files."""
    versions = sorted(glob.glob(f"{ROOT}/docs/whats-new/v*"), key=lambda p: [int(x) for x in os.path.basename(p)[1:].split(".")])
    newest = versions[-1]
    found = {os.path.basename(f)[:-5]: json.load(open(f))["area"] for f in glob.glob(f"{newest}/*.json") if not f.endswith("/version.json")}
    order = [s["area"] for s in json.load(open(f"{newest}/version.json"))["summaries"]]
    return os.path.basename(newest), dict(sorted(found.items(), key=lambda kv: (order.index(kv[1]) if kv[1] in order else 99, kv[0])))


async def run(args):
    version, found = entries()
    registry = walks.registry()
    missing = [i for i in found if i not in registry]
    unknown = [i for i in registry if i not in found]
    wanted = [i for i in found if not args.only or i in args.only.split(",")]
    rows = []
    shots = args.shots or tempfile.gettempdir() + "/kagent-wnl-shots"
    started = time.time()
    async with Stack(shots) as stack:
        for eid in wanted:
            walk = registry.get(eid)
            if not walk:
                rows.append((eid, found[eid], "fail", "no walk and no reason: add one in scripts/whats_new_live/"))
                continue
            t0 = time.time()
            stack.errors()
            try:
                # Each walk starts like a new window: what an earlier one left in the page's storage (a tab, a panel) is gone.
                await stack.fresh_page()
                note = await asyncio.wait_for(walk(stack), 120)
                errors = stack.errors()
                if errors:
                    raise Failed(f"page errors: {errors[:3]}")
                rows.append((eid, found[eid], "pass", note or ""))
            except NotLive as e:
                rows.append((eid, found[eid], "not walkable live", f"{e.why}; checked: {e.checked}"))
            except Exception as e:
                why = " ".join(str(e).split())[:600] or type(e).__name__
                rows.append((eid, found[eid], "fail", why))
                if not isinstance(e, Failed):
                    traceback.print_exc()
            try:
                await stack.shot(eid)
            except Exception as e:
                print(f"no screenshot of {eid}: {e}", file=sys.stderr)
            print(f"[{rows[-1][2]}] {eid} ({time.time() - t0:.0f} s)", flush=True)
        if args.keep_home:
            print("daemon log:\n" + stack.log_tail(60))
    print(f"\nLive walk of What's new {version}\n")
    print("| entry | area | result | why |\n|---|---|---|---|")
    for eid, area, result, why in rows:
        print(f"| {eid} | {area} | {result} | {why.replace('|', '/')} |")
    count = lambda r: sum(1 for x in rows if x[2] == r)
    print(f"\n{count('pass')} walked and passed, {count('fail')} failed, {count('not walkable live')} not walkable live, {len(rows)} of {len(found)} entries, {time.time() - started:.0f} s; screenshots in {shots}")
    if unknown:
        print(f"FAIL walks for entries that do not exist: {', '.join(unknown)}")
    if missing and not args.only:
        print(f"FAIL entries with no walk and no reason: {', '.join(missing)}")
    return 1 if count("fail") or unknown or (missing and not args.only) else 0


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--only")
    ap.add_argument("--shots")
    ap.add_argument("--keep-home", action="store_true", help="print the end of the daemon's log before the temporary home is removed")
    sys.exit(asyncio.run(run(ap.parse_args())))


main()
