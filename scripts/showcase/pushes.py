"""Showcase scenes of the area Workflows and coding agents, part two: the ladder of a pushed task and the watch of its pull request, on the
run page. The run is the one of the UI suite runs_readiness_web.py (itself the one of runs_push_web.py) with its hostile test text replaced."""
import json
from datetime import datetime, timedelta, timezone
import picker_web_lib as lib
from showcase import borrow, scene

rd, _ = borrow("runs_readiness_web.py")
SHA = "0123456789abcdef0123456789abcdef01234567"
LADDER = {"rung": "pushed", "edited": ["src/health.rs", "src/router.rs", "tests/health.rs"], "editedCount": 3, "commit": SHA, "joined": SHA, "pushed": "origin kagent/run_ffff1/t2",
          "waiting": False, "checks": [{"name": "cargo test", "by": "engine", "passed": True, "counts": "42 passed", "round": 1}]}


def clean_run():
    r = rd.run()
    t2 = next(e for e in r["pushes"] if e["task"] == "T2")
    t2["facts"]["commits"] = [{"sha": SHA, "subject": "KAgent: add the health route"}]
    t2["pullRequest"].update(url="https://github.com/owner/repo/pull/7", fingerprint="p2")
    t2["pullRequest"]["request"].update(body="Task T2: add the health route.\nKAgent never merges.\n", title="KAgent: add the health route")
    r["pushes"] = [t2]
    r.update(title="Add the health route", goal="Add the health route")
    for t in r["tasks"]:
        t.update(title=f"Task {t['id']}", state="done")
    r["tasks"] = [dict(r["tasks"][1], title="Add the health route", ladder=LADDER)]
    return r


def cfg():
    return dict(runs=[clean_run()], run_children={}, run_diffs={}, details={})


def no_comparisons(method, path, body):
    if path == "/api/compare" and method == "GET":
        return 200, {"comparisons": []}
    return None


def no_watch():
    lib.READINESS = None


def watching():
    w = rd.watch("T2", 7, "blocked", reasons=["2 checks are failing"], names=["unit-tests", "lint"],
                 checked=(datetime.now(timezone.utc) - timedelta(minutes=3)).strftime("%Y-%m-%dT%H:%M:%SZ"))
    w.update(repo="owner/repo", repoShown="owner/repo", link="https://github.com/owner/repo/pull/7")
    rd.STATE["watches"] = {"T2": w}
    lib.READINESS = rd.overview()


async def open_run(page):
    await page.until("document.querySelectorAll('.rn-run').length === 1", "the runs")
    await page.js("document.querySelector('.rn-run[data-run=run_ffff1]').click()")
    await page.until("!!document.querySelector('.rn-push[data-push=T2]')", "the push card")


async def to_ladder(page):
    await open_run(page)
    await page.js("[...document.querySelectorAll('[role=tab]')].find(b => b.textContent === 'Plan').click()")
    await page.until("!!document.querySelector('[data-ladder=T2] [data-rung-item=pushed]')", "the ladder")
    await page.js("document.querySelector('[data-ladder=T2]').scrollIntoView({block: 'center'})")


async def to_watch(page):
    await open_run(page)
    await page.until("!!document.querySelector('[data-watch-verdict]')", "the watch")
    await page.js("document.querySelector('.rn-push[data-push=T2]').scrollIntoView({block: 'start'})")


SCENES = [
    scene("pushed-rung-1", "pushed", hash="&view=runs", before=no_watch, after=to_ladder, sidebar=False, handlers=[no_comparisons], **cfg()),
    scene("pr-readiness-1", "unit-tests", hash="&view=runs", before=watching, after=to_watch, sidebar=False, handlers=[no_comparisons], **cfg()),
]
