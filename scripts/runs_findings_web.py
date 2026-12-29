"""Findings with their answers and the ladder on the runs board (workflows.md section 27.9), a part of test-runs-web.py: the ladder of each
task (recorded, missing, not reached; a waiting worker is not finished); each finding with its id, where, what,
the implementer's answer and its state; a declined one shows as resolved with the reason and has Reopen (it posts); a repeat held without
evidence says so; the reviewer's three axes; the decision card lists the open and the declined findings. Worker words are text. Dark,
light, 1200 and 360 px."""
import asyncio, re

import picker_web_lib as lib
from picker_web_lib import calls

P1 = "/home/me/code/kagent"
HOSTILE = "<img src=x onerror=window.__pwned=1>"
STEPS = [
    {"id": "build", "role": "implementer", "worker": {"kind": "subagent", "profile": "implementer"}, "model": None, "gate": None},
    {"id": "review", "role": "reviewer", "worker": {"kind": "subagent", "profile": "reviewer"}, "model": None, "gate": None},
    {"id": "wrap", "role": "orchestrator", "worker": None, "model": None, "gate": None},
]
AXES = {"risk": {"level": "medium", "why": "the new branch in parse() runs before the length check"}, "impact": {"level": "low", "why": "only the /health route changes"},
        "attention": {"level": "high", "why": "the retry loop in client.rs has no limit"}}


def f(id, what, file="", line=0, **kw):
    return {"severity": "must", "file": file, "line": line, "what": what, "why": "the reviewer says so", "id": id, **kw}


ROUNDS = [
    {"round": 1, "report": "r1", "verdict": "changes", "findings": [
        f("f1", "the loop never ends", "src/client.rs", 40, answer={"kind": "fixed", "why": "limited to three tries", "round": 2}),
        f("f2", "rename the cache to store", "src/cache.rs", answer={"kind": "declined", "why": f"a naming preference, not a defect {HOSTILE}", "round": 2}),
        {"severity": "should", "file": "b.rs", "line": 0, "what": "a nit", "why": "", "id": "f3"},
    ], "axes": AXES},
    {"round": 2, "report": "r2", "verdict": "changes", "findings": [
        f("f4", "the cache should be renamed to store", "src/cache.rs", repeats="f2", held="repeats declined f2 without evidence KAgent could verify"),
        f("f5", "the error of connect() is dropped", "src/client.rs", 12, by="engine"),
    ], "axes": AXES},
]


def task(id, title, state, rounds, **kw):
    t = {"id": id, "title": title, "description": "d", "doneWhen": ["x"], "dependsOn": [], "files": ["src/client.rs"], "ticket": None, "kaTicket": None, "state": state, "round": 3, "extraRounds": 0,
         "accepted": False, "error": "", "rounds": rounds, "workers": [], "progress": [], "changedFiles": ["src/client.rs"], "startedAt": None, "endedAt": None}
    t.update(kw)
    return t


def run(id, title, state, tasks, **kw):
    r = {"id": id, "title": title, "workflow": "implement-review", "project": P1, "state": state, "reason": "", "ticket": None, "goal": title, "definition": {"name": "implement-review", "description": "d", "steps": STEPS},
         "originSession": None, "runSession": "rs" + id[-1], "planSummary": "The plan.", "tasks": tasks, "questions": [], "messages": [], "plannerSession": None, "rejections": 0, "report": "",
         "createdAt": f"2026-12-16T0{id[-1]}:00:00Z", "updatedAt": f"2026-12-16T0{id[-1]}:30:00Z"}
    r.update(kw)
    return r


LADDER1 = {"rung": "committed", "edited": ["src/client.rs", "src/cache.rs"], "editedCount": 2, "checks": [], "commit": "abcdef1234567890abcdef1234567890abcdef12", "joined": None, "waiting": False}
LADDER2 = {"rung": "checked", "edited": ["src/retry.rs"], "editedCount": 1, "checks": [{"name": f"cargo test {HOSTILE}", "by": "worker", "passed": False, "counts": "3 passed, 1 failed", "round": 1}], "waiting": True}
FIND = run("run_ffff1", "Fix the client", "working", [task("T1", "The client", "needs_owner", ROUNDS, ladder=LADDER1), task("T2", "The retry", "implementing", [], round=1, ladder=LADDER2)])


def install():
    if getattr(lib, "_findings_wrapped", False):
        return
    inner = lib.runs_route

    def wrapped(method, path, body):
        m = re.fullmatch(r"/api/runs/([^/]+)/tasks/([^/]+)/findings/([^/]+)/reopen", path)
        if m and method == "POST":
            lib.CALLS.append(f"POST {path} {{}}")
            r = lib.RUNS[m.group(1)]
            t = next(x for x in r["tasks"] if x["id"] == m.group(2))
            for rd in t["rounds"]:
                for x in rd["findings"]:
                    if x.get("id") == m.group(3):
                        x["earlier"] = [x.pop("answer")]
                        x["reopened"] = {"at": "2026-12-16T11:00:00Z", "by": "owner"}
            t.update(state="changes", round=t["round"] + 1, extraRounds=t["extraRounds"] + 1)
            return 200, r
        return inner(method, path, body)

    lib.runs_route = wrapped
    lib._findings_wrapped = True


async def findings_checks(env, results, theme, cfg):
    install()
    page = env.page
    for w, h in ((1200, 820), (360, 740)):
        t = f"{theme} {w}px"
        await env.size(w, h)
        await env.open(theme, hash="&view=runs", **dict(cfg, runs=[FIND], run_children={}, run_diffs={}, details={}))
        await page.until("document.querySelectorAll('.rn-run').length === 1", "the run")
        await page.js("document.querySelector('.rn-run[data-run=run_ffff1]').click()")
        await page.until("!!document.querySelector('.rn-state-badge')", "the run opens")
        await page.js("[...document.querySelectorAll('[role=tab]')].find(b => b.textContent === 'Plan').click()")
        await page.until("!!document.querySelector('[data-findings=T1]')", "the findings of T1")
        await page.js("document.querySelector('[data-findings=T1]').open = true")
        rows = await page.js("[...document.querySelectorAll('[data-findings=T1] .rn-finding')].map(r => r.dataset.finding + '|' + r.dataset.state)")
        results[f"{t}: each finding has its id and the engine's state"] = rows == ["f1|answered", "f2|declined (resolved)", "f3|should", "f4|held: repeat without evidence", "f5|open"]
        f2 = await page.js("document.querySelector('[data-finding=f2] .rn-finding-answer').textContent")
        results[f"{t}: a declined finding shows as resolved with the implementer's reason, as text"] = f2.startswith("declined (round 2): a naming preference, not a defect") and HOSTILE in f2 and await page.js("window.__pwned === undefined && !document.querySelector('.rn-findings img')")
        results[f"{t}: a held repeat says why it did not go back"] = "repeats declined f2 without evidence KAgent could verify (repeats f2)" in await page.js("document.querySelector('[data-finding=f4]').textContent")
        results[f"{t}: a finding of KAgent's own checks is marked so"] = await page.js("document.querySelector('[data-finding=f5] .rn-finding-by').textContent") == "KAgent"
        axes = await page.js("[...document.querySelectorAll('[data-findings=T1] [data-axis]')].map(a => a.dataset.axis + ':' + a.dataset.level)")
        results[f"{t}: the reviewer's three axes with their levels"] = axes == ["risk:medium", "impact:low", "attention:high"] and "retry loop in client.rs" in await page.js("document.querySelector('[data-axis=attention] dd').textContent")
        reopen = await page.js("[...document.querySelectorAll('[data-findings=T1] button')].map(b => b.getAttribute('aria-label'))")
        results[f"{t}: only the declined finding has Reopen"] = reopen == ["Reopen f2 of T1"]
        card = await page.js("[...document.querySelectorAll('.rn-decision li')].map(l => l.dataset.state + '|' + l.textContent.slice(0, 40))")
        results[f"{t}: the decision card lists the declined finding with its reason and the open one"] = len(card) == 2 and card[0].startswith("declined (resolved)|f2 must: rename the cache") and card[1].startswith("open|f5 must")
        rungs = await page.js("[...document.querySelectorAll('[data-ladder=T1] [data-rung-item]')].map(r => r.dataset.rungItem + ':' + r.dataset.state)")
        results[f"{t}: the ladder says each rung from the records: committed, not checked, nothing pushed"] = rungs == ["edited:recorded", "checked:missing", "committed:recorded", "joined:not reached", "pushed:not reached", "merged_by_owner:not reached"]
        results[f"{t}: a missing check says tests not run, and the commit is named"] = "tests not run" in await page.js("document.querySelector('[data-ladder=T1] [data-rung-item=checked]').textContent") and "abcdef1" in await page.js("document.querySelector('[data-ladder=T1] [data-rung-item=committed]').textContent")
        results[f"{t}: a worker that ended without its return is waiting, not finished"] = await page.js("!!document.querySelector('[data-waiting=T2]') && !document.querySelector('[data-waiting=T1]')")
        failed = await page.js("document.querySelector('[data-ladder=T2] [data-rung-item=checked]').textContent")
        results[f"{t}: a failed test command of the worker is shown as failed, its words as text"] = "failed (3 passed, 1 failed), the worker's" in failed and HOSTILE in failed and await page.js("document.querySelector('[data-ladder=T2] [data-rung-item=checked]').dataset.failed === 'yes' && !document.querySelector('.rn-ladder img')")
        await lib.in_themes(page, results, f"{t}: the findings fit the width", "document.documentElement.scrollWidth <= innerWidth")
        await page.js("document.querySelector('[data-task-more=T1]').scrollIntoView()")
        await page.shot(f"findings-{w}-{theme}")
        if w == 1200:
            await page.js("document.querySelector('button[aria-label=\"Reopen f2 of T1\"]').click()")
            await page.until("!document.querySelector('button[aria-label=\"Reopen f2 of T1\"]')", "the reopen went through")
            await asyncio.sleep(0.2)
            results[f"{t}: Reopen posts and the finding is open again"] = "POST /api/runs/run_ffff1/tasks/T1/findings/f2/reopen {}" in calls() and await page.js("document.querySelector('[data-finding=f2]').dataset.state") == "reopened"
