#!/usr/bin/env python3
"""The Compare page (workflows.md section 22): the form (2 to 4 workers, a limit for each candidate), the running state with neutral labels, the
facts side by side, "Show which model" (off by default: the answer carries the mapping only when asked for), the diff of a candidate, Keep (a label
and nothing else), Stop, the card of check commands, cleanup, and that candidate runs are not in the runs tree. Dark and light at 1200x820, 700x500
narrow. The mock is a stand-in for the daemon's routes; the page's own checks only read what the mock answers.

Run from the repo root with KAGENT_DIST set to a build of web/ (`npx vite build --outDir <dir>`); screenshots go to /tmp/kagent-v003-compare-shots/."""
import tempfile
import asyncio, json, sys
import picker_web_lib as lib
from picker_web_lib import Env, calls, report

P1 = "/home/me/code/kagent"
T0 = "2026-11-28T09:00:00Z"
HOSTILE = "<img src=x onerror=window.__pwned=1>"
TXT = lambda sel: f"document.querySelector({json.dumps(sel)}).textContent.trim()"
ALL = lambda sel, f="e => e.textContent.trim()": f"[...document.querySelectorAll({json.dumps(sel)})].map({f})"
STEPS = [
    {"id": "build", "role": "implementer", "worker": {"kind": "subagent", "profile": "implementer"}, "model": None, "gate": None},
    {"id": "review", "role": "reviewer", "worker": {"kind": "subagent", "profile": "reviewer"}, "model": None, "gate": None},
]
PLANNED = [{"id": "plan", "role": "planner", "worker": {"kind": "subagent", "profile": "planner"}, "model": None, "gate": "owner"}] + STEPS
WORKFLOWS = [
    {"name": "plan-implement-review", "description": "With a planner: not for a comparison.", "shipped": True, "steps": PLANNED},
    {"name": "implement-review", "description": "One implementer, one reviewer.", "shipped": True, "steps": STEPS},
]
WORKERS = {"subagent": ["planner", "implementer", "reviewer", "general"], "coder": [{"name": "claude-plan", "mode": "plan"}, {"name": "claude-edit", "mode": "edit"}]}
TOTALS = lambda requests, i, o, seconds: {"requests": requests, "inputTokens": i, "outputTokens": o, "cost": None, "seconds": seconds, "unreportedRequests": 0, "unpricedRequests": 0, "refused": 0}
ZERO = {"limit": 0, "budget": 0, "stall": 0}


def cand(label, run, **kw):
    c = {"label": label, "state": "started", "reason": "", "run": run, "runState": "working", "taskState": "implementing", "done": False, "accepted": False, "rounds": 1, "verdict": None, "findings": [],
         "checks": None, "branch": f"kagent/{run}/cand-{label}", "lines": None, "usage": TOTALS(None, None, None, 0), "taskUsage": TOTALS(None, None, None, 0), "parks": dict(ZERO), "waiting": None, "error": ""}
    c.update(kw)
    return c


MAPPING = {"A": {"kind": "subagent", "profile": "implementer", "model": "acme::alpha-9"}, "B": {"kind": "coder", "profile": "claude-edit"}, "C": {"kind": "subagent", "profile": "implementer", "model": "ownprov::kimi-k2"}}
CANDS = [
    cand("A", "run_cmp_a", runState="done", taskState="done", done=True, rounds=2, verdict="pass", checks={"run": 3, "passed": 3, "failed": 0, "commit": "a" * 40, "lines": []},
         lines={"files": 5, "added": 40, "removed": 10}, usage=TOTALS(12, 1000, 200, 330)),
    cand("B", "run_cmp_b", taskState="in review", rounds=1, verdict="changes", checks={"run": 3, "passed": 2, "failed": 1, "commit": "b" * 40, "lines": [{"name": "unit tests", "required": True, "outcome": "failed"}]},
         findings=[{"severity": "must", "file": "a.rs", "line": 3, "what": "the loop never ends", "why": "it hangs"}, {"severity": "should", "file": "", "line": 0, "what": HOSTILE, "why": ""}],
         lines={"files": 2, "added": 7, "removed": 1}, usage=TOTALS(None, None, None, 0), parks={"limit": 1, "budget": 0, "stall": 0}),
    cand("C", "run_cmp_c", runState="working", taskState="parked", waiting="waiting for you: the task is at its budget", rounds=0),
]
SECRET = ["acme", "alpha-9", "claude-edit", "ownprov", "kimi-k2"]


def comparison(id="cmp_11111111", state="running", cands=None, **kw):
    c = {"id": id, "project": P1, "workflow": "implement-review", "title": "Add the health route", "goal": "Add GET /health", "state": state, "reason": "", "base": {"branch": "main", "sha": "c" * 40, "dirty": False},
         "budget": {"requests": 40, "minutes": 30}, "kept": None, "halted": False, "pendingChecks": [], "candidates": json.loads(json.dumps(cands or CANDS)), "createdAt": T0}
    c.update(kw)
    return c


def row(c):
    return {"id": c["id"], "title": c["title"], "project": c["project"], "workflow": c["workflow"], "state": c["state"], "kept": c["kept"], "candidates": [{"label": k["label"], "state": k["state"], "run": k["run"]} for k in c["candidates"]], "createdAt": c["createdAt"]}


def tree_run(cid, label, run_id):
    return {"id": run_id, "title": "Add the health route", "workflow": "implement-review", "project": P1, "state": "working", "reason": "", "ticket": None, "goal": "g", "definition": {"name": "implement-review", "description": "d", "steps": STEPS},
            "originSession": None, "runSession": "rs" + run_id[-1], "planSummary": "", "tasks": [{"id": "T1", "title": "t", "description": "", "doneWhen": [], "dependsOn": [], "files": [], "ticket": None, "kaTicket": None, "state": "implementing", "round": 1, "extraRounds": 0,
            "accepted": False, "error": "", "rounds": [], "workers": [], "progress": [], "changedFiles": [], "startedAt": None, "endedAt": None}], "questions": [], "messages": [], "plannerSession": None, "rejections": 0, "report": "",
            "comparison": {"id": cid, "label": label}, "createdAt": "2026-11-28T08:00:00Z", "updatedAt": "2026-11-28T08:30:00Z"}


ORDINARY = dict(tree_run("x", "A", "run_plain1"), title="An ordinary run", comparison=None)
RUNS = [tree_run("cmp_11111111", k["label"], k["run"]) for k in CANDS] + [ORDINARY]
DIFF = {"project": P1, "from": "base", "files": ["src/health.rs"], "diff": {"files": [{"path": "src/health.rs", "oldPath": None, "status": "added", "binary": False, "tooLarge": False, "added": 1, "removed": 0,
        "hunks": [{"oldStart": 0, "oldLines": 0, "newStart": 1, "newLines": 1, "header": "", "lines": [{"kind": "add", "old": None, "new": 1, "text": "fn health() {}"}]}]}], "added": 1, "removed": 0, "truncated": False}}

STATE = {"cmps": {}}


def route(method, path, body):
    q = lib.QUERY["v"]
    err = lambda s, c, m: (s, {"error": {"code": c, "message": m}})
    if path == "/api/workflows" and method == "GET":
        return 200, {"workflows": WORKFLOWS, "invalid": [], "workers": WORKERS}
    if not path.startswith("/api/compare"):
        return None
    cmps = STATE["cmps"]
    if path == "/api/compare" and method == "GET":
        return 200, {"comparisons": [row(c) for c in cmps.values()]}
    if path == "/api/compare" and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body)}")
        n = len(body["workers"])
        if not 2 <= n <= 4 or not body.get("budget"):
            return err(400, "invalid_input", "workers: 2 to 4 and a limit are needed")
        # The labels are given at random: the mock reverses what was typed.
        cands = [cand("ABCD"[i], None, state="queued", runState=None, taskState=None, rounds=0, branch=None) for i in range(n)]
        STATE["map_new"] = {"ABCD"[i]: body["workers"][n - 1 - i] for i in range(n)}
        c = comparison("cmp_22222222", "running", cands, title=body["goal"].splitlines()[0], budget=body["budget"])
        cmps[c["id"]] = c
        return 201, c
    if path == "/api/compare/estimate" and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body)}")
        part = lambda role, cost, **kw: {"role": role, "model": "", "runs": 0, "few": True, "inputTokens": None, "outputTokens": None, "cost": cost, **kw}
        unknown = lambda why: {"state": "unknown", "reason": why}
        cands = [
            {"worker": body["workers"][0], "parts": [part("implementer", {"state": "known", "micro": 3500000, "currency": "USD"}, runs=2, inputTokens=1000, outputTokens=200), part("reviewer", {"state": "free"}, runs=7, few=False, inputTokens=5, outputTokens=5)], "total": {"state": "known", "micro": 3500000, "currency": "USD"}},
            {"worker": body["workers"][1], "parts": [part("implementer", unknown("no price is set for ownprov::kimi-k2"))], "total": unknown("no price is set for ownprov::kimi-k2")},
        ]
        return 200, {"workflow": body["workflow"], "candidates": cands, "total": unknown("no price is set for ownprov::kimi-k2"), "basis": "The mean tokens of recorded runs. Not a promise or a limit."}
    import re
    m = re.fullmatch(r"/api/compare/([^/]+)(?:/(stop|continue|keep|cleanup|checks/approve))?", path)
    if not m:
        return None
    c = cmps.get(m.group(1))
    if not c:
        return err(404, "not_found", f"no comparison '{m.group(1)}'")
    what = m.group(2)
    if method == "DELETE" and not what:
        lib.CALLS.append(f"DELETE {path}")
        if c["state"] in ("running", "awaiting_checks"):
            return err(409, "conflict", "the comparison is still running or waiting for its checks: stop it first")
        del cmps[c["id"]]
        return 200, {"deleted": c["id"]}
    if not what:
        lib.CALLS.append(f"GET {path}{'?' + q if q else ''}")
        out = json.loads(json.dumps(c))
        if "reveal=1" in q:
            for k in out["candidates"]:
                k["worker"] = (c.get("mapping") or MAPPING).get(k["label"])
        return 200, out
    lib.CALLS.append(f"POST {path} {json.dumps(body)}")
    if what == "stop":
        c["state"] = "stopped"
        for k in c["candidates"]:
            if k["state"] == "queued":
                k["state"] = "stopped"
    elif what == "keep":
        c["kept"] = body.get("label")
    elif what == "cleanup":
        return 200, {"removed": [{"label": "B", "task": "T1", "path": "/x/b"}], "kept": [{"label": "C", "task": "T1", "path": "/x/c", "why": "the task is parked: it will go on there"}]}
    elif what == "checks/approve":
        if sorted(body["hashes"]) != sorted(p["hash"] for p in c["pendingChecks"]):
            return err(409, "conflict", "the commands changed: read the card again")
        c.update(state="running", pendingChecks=[])
        for k in c["candidates"]:
            k.update(state="started", run="run_cmp_" + k["label"].lower(), runState="working", taskState="implementing")
    return 200, c


lib.ROUTES.append(route)


def cfg(cmps, **kw):
    STATE["cmps"] = {c["id"]: json.loads(json.dumps(c)) for c in cmps}
    return dict(runs=RUNS, workflows=WORKFLOWS, run_children={}, run_diffs={"run_cmp_a/T1": DIFF}, details={}, projects=[{"path": P1, "name": "kagent", "agentsMd": True}], dirs={P1}, **kw)


async def form_checks(env, results, theme):
    page, t = env.page, f"{theme} 1200x820"
    await env.size(1200, 820)
    await env.open(theme, hash="&view=runs", **cfg([]))
    await page.until("document.querySelectorAll('.rn-run').length === 1", "the runs")
    await page.js("[...document.querySelectorAll('.rn-head button')].find(b => b.textContent === 'Compare').click()")
    await page.until("!!document.querySelector('form[aria-label=Compare]')", "the form")
    results[f"{t}: Compare opens the form; the workflow with a planner is not offered"] = await page.js("[...document.querySelectorAll('form[aria-label=Compare] button[role=combobox], form[aria-label=Compare] [role=combobox]')].length >= 0") and "plan-implement-review" not in await page.js("document.querySelector('form[aria-label=Compare]').innerText")
    submit = "[...document.querySelectorAll('form[aria-label=Compare] button[type=submit]')][0]"
    results[f"{t}: Start is off with no task and no limit"] = await page.js(f"{submit}.disabled")
    results[f"{t}: two workers to begin, none can be removed, up to four can be added"] = await page.js("document.querySelectorAll('[data-worker]').length === 2 && document.querySelectorAll('button[aria-label^=\"Remove worker\"]').length === 0")
    for _ in range(2):
        await page.js("[...document.querySelectorAll('form[aria-label=Compare] button')].find(b => b.textContent === 'Add a worker').click()")
    results[f"{t}: at four the Add button is gone and each can be removed"] = await page.js("document.querySelectorAll('[data-worker]').length === 4 && ![...document.querySelectorAll('form button')].some(b => b.textContent === 'Add a worker') && document.querySelectorAll('button[aria-label^=\"Remove worker\"]').length === 4")
    await page.js("document.querySelector('button[aria-label=\"Remove worker 3\"]').click(); document.querySelector('button[aria-label=\"Remove worker 3\"]').click()")
    fill = """(sel, v) => { const e = document.querySelector(sel); const set = Object.getOwnPropertyDescriptor(e.constructor.prototype, 'value').set; set.call(e, v); e.dispatchEvent(new Event('input', {bubbles: true})); }"""
    await page.js(f"({fill})('form[aria-label=Compare] textarea', 'Add GET /health\\nit answers ok')")
    await page.js(f"({fill})('input[aria-label=\"Model of worker 1\"]', 'acme::alpha-9')")
    await page.js(f"({fill})('input[aria-label=\"Model of worker 2\"]', 'ownprov::kimi-k2')")
    results[f"{t}: with a task but no limit Start stays off"] = await page.js(f"{submit}.disabled")
    await page.js(f"({fill})('input[aria-label=\"Requests for each candidate\"]', '40')")
    await page.js(f"({fill})('input[aria-label=\"Minutes for each candidate\"]', '30')")
    await page.js("[...document.querySelectorAll('form[aria-label=Compare] button')].find(b => b.textContent === 'Estimate the cost').click()")
    await page.until("!!document.querySelector('[data-estimate]')", "the estimate")
    results[f"{t}: Estimate posts the workflow and the workers only"] = 'POST /api/compare/estimate {"workflow": "implement-review", "workers": [{"kind": "subagent", "profile": "implementer", "model": "acme::alpha-9"}, {"kind": "subagent", "profile": "implementer", "model": "ownprov::kimi-k2"}]}' in calls()
    results[f"{t}: a known cost is 'about', a missing price is 'unknown' with its reason and the sum is unknown, never a number"] = (await page.js(TXT("[data-est-total='0']"))) == "about 3.50 USD" and (await page.js(TXT("[data-est-total='1']"))).startswith("unknown: no price is set") and (await page.js(TXT("[data-est-sum]"))).startswith("All together: unknown") and "free (a model on this machine)" in await page.js(TXT("[data-est-part='0-reviewer']"))
    results[f"{t}: the estimate says how many recorded runs it comes from and that it is not a promise"] = "from 2 recorded runs (few)" in await page.js(TXT("[data-est-part='0-implementer']")) and "Not a promise" in await page.js(TXT("[data-estimate]"))
    await page.shot(f"compare-form-estimate-{theme}")
    await env.size(360, 740)
    results[f"{t.split()[0]} 360x740: the form and the estimate do not overflow sideways"] = await page.js("document.documentElement.scrollWidth <= window.innerWidth + 1 && document.querySelector('form[aria-label=Compare]').scrollWidth <= window.innerWidth + 1")
    await env.size(1200, 820)
    await page.js(f"({fill})('input[aria-label=\"Model of worker 2\"]', 'ownprov::kimi-k2 ')")
    results[f"{t}: a change of the workers drops the old estimate"] = not await page.js("!!document.querySelector('[data-estimate]')")
    await page.shot(f"compare-form-{theme}")
    unnamed = await page.js("[...document.querySelectorAll('form[aria-label=Compare] button, form[aria-label=Compare] input, form[aria-label=Compare] textarea')].filter(b => b.type !== 'submit' && !(b.textContent.trim() || b.getAttribute('aria-label') || (b.closest('label') || {textContent: ''}).textContent.trim())).length")
    results[f"{t}: every control of the form has a name"] = unnamed == 0
    await page.js(f"{submit}.click()")
    await page.until("!!document.querySelector('.cmp-table')", "the comparison page")
    posted = [c for c in calls() if c.startswith("POST /api/compare ")]
    body = json.loads(posted[0].split("/api/compare ", 1)[1]) if posted else {}
    results[f"{t}: Start posts the workflow, the project, the task, the limit and the workers"] = body == {"workflow": "implement-review", "project": P1, "goal": "Add GET /health\nit answers ok", "budget": {"requests": 40, "minutes": 30},
        "workers": [{"kind": "subagent", "profile": "implementer", "model": "acme::alpha-9"}, {"kind": "subagent", "profile": "implementer", "model": "ownprov::kimi-k2"}]}
    labels = await page.js(ALL(".cmp-table thead th[data-label]", "e => e.dataset.label"))
    results[f"{t}: the candidates are shown by labels, queued until they start"] = labels == ["A", "B"] and "waiting for a free slot" in await page.js(TXT("[data-fact=status] td[data-label=A]"))
    everything = await page.js("document.body.innerText")
    results[f"{t}: nothing says which model is which until asked"] = not any(w in everything for w in ("alpha-9", "kimi-k2")) and await page.js("document.querySelectorAll('[data-who]').length === 0")


async def facts_checks(env, results, theme):
    page, t = env.page, f"{theme} 1200x820"
    await env.size(1200, 820)
    c = comparison()
    await env.open(theme, hash="&view=runs", **cfg([c]))
    await page.until("document.querySelectorAll('.rn-run').length === 1 && !!document.querySelector('[data-compare]')", "the list")
    results[f"{t}: candidates are not in the runs tree, an ordinary run is; the comparison is listed"] = await page.js(ALL(".rn-run .rn-name")) == ["An ordinary run"] and await page.js(TXT("[data-compare] .rn-name")) == "Add the health route"
    await page.js("document.querySelector('[data-compare=cmp_11111111]').click()")
    await page.until("document.querySelectorAll('.cmp-table thead th[data-label]').length === 3", "the table")
    cell = lambda fact, label: TXT(f"[data-fact={fact}] td[data-label={label}]")
    results[f"{t}: three candidates by label, state in words"] = await page.js(ALL(".cmp-table thead th[data-label]", "e => e.dataset.label")) == ["A", "B", "C"] and await page.js(cell("status", "A")) == "done" and await page.js(cell("status", "B")) == "in review"
    results[f"{t}: rounds, verdict, checks, files and lines are the facts of each"] = (await page.js(cell("rounds", "A")), await page.js(cell("files", "A")), await page.js(cell("lines", "A")), await page.js(cell("lines", "B"))) == ("2", "5", "+40 / -10", "+7 / -1") \
        and (await page.js(cell("verdict", "A"))).startswith("pass") and (await page.js(cell("verdict", "B"))).startswith("changes requested") and (await page.js(cell("checks", "A"))).startswith("3 passed, 0 failed") and "unit tests" in await page.js(cell("checks", "B"))
    results[f"{t}: what was not reported says so, never 0"] = await page.js(cell("requests", "B")) == "not reported" and await page.js(cell("tokens", "B")) == "not reported" and await page.js(cell("requests", "A")) == "12 requests" and await page.js(cell("tokens", "A")) == "1000 in / 200 out" and await page.js(cell("minutes", "A")) == "5.5 min"
    results[f"{t}: parks, stalls and a task that waits for the owner are shown"] = "1 at a usage limit" in await page.js(cell("parks", "B")) and "at its budget" in await page.js(cell("waiting", "C"))
    results[f"{t}: a candidate that has no worktree yet shows dashes"] = await page.js(cell("lines", "C")) == "-"
    texts = await page.js("({img: document.querySelectorAll('.cmp-table img').length, pwned: window.__pwned === undefined, shown: document.querySelector('.cmp-findings').textContent})")
    results[f"{t}: a finding is text, never markup"] = texts["img"] == 0 and texts["pwned"] and "<img src=x" in texts["shown"] and "the loop never ends" in texts["shown"]
    page_text = (await page.js("document.querySelector('.cmp').innerText")).lower()
    results[f"{t}: no winner, score, rank, best or price anywhere"] = not any(w in page_text for w in ("winner", "score", "rank", "best", "price", "$"))
    results[f"{t}: the switch is off and the page has not asked for the mapping"] = await page.js("document.querySelector('.cmp-switch input').checked === false") and not any("reveal=1" in c for c in calls()) and not any(w in page_text for w in SECRET)
    await page.shot(f"compare-blind-{theme}")
    await page.js("document.querySelector('.cmp-switch input').click()")
    await page.until("document.querySelectorAll('[data-who]').length === 3", "the mapping")
    who = await page.js(ALL("[data-who]", "e => e.dataset.who + '=' + e.textContent.trim()"))
    results[f"{t}: Show which model asks for the mapping and shows it under each label"] = who == ["A=subagent:implementer, acme::alpha-9", "B=coder:claude-edit", "C=subagent:implementer, ownprov::kimi-k2"] and any("reveal=1" in c for c in calls())
    await page.shot(f"compare-revealed-{theme}")
    await page.js("document.querySelector('.cmp-switch input').click()")
    await page.until("document.querySelectorAll('[data-who]').length === 0", "the mapping hidden again")
    again = await page.js("document.querySelector('.cmp').innerText")
    results[f"{t}: switched off the mapping is gone from the page"] = not any(w in again for w in SECRET)
    # The diff of a candidate, in the diff view.
    await page.js("[...document.querySelectorAll('[data-pick=A] button')].find(b => b.textContent.startsWith('Changes')).click()")
    await page.until("(document.querySelector('.rn-changes')?.innerText || '').includes('fn health')", "the text of the diff")
    results[f"{t}: the changes of a candidate are read from its run's diff and shown in the diff view"] = "GET /api/runs/run_cmp_a/tasks/T1/diff" in calls() and "fn health" in await page.js("document.querySelector('.rn-changes').innerText")
    # Keep is a label.
    await page.js("document.querySelector('[data-pick=B] button[aria-label=\"Keep B\"]').click()")
    await page.until("!!document.querySelector('[data-kept-badge=B]')", "the kept badge")
    results[f"{t}: Keep posts the label, marks the column and changes nothing else"] = 'POST /api/compare/cmp_11111111/keep {"label": "B"}' in calls() and await page.js("document.querySelector('[data-pick=B] button[aria-pressed=true]') !== null") and await page.js("document.querySelectorAll('[data-kept-badge]').length === 1")
    await page.js("document.querySelector('[data-pick=B] button[aria-label=\"Kept: B\"]').click()")
    await page.until("!document.querySelector('[data-kept-badge]')", "kept cleared")
    results[f"{t}: pressing it again clears the mark"] = 'POST /api/compare/cmp_11111111/keep {"label": null}' in calls()
    await page.js("[...document.querySelectorAll('.cmp button')].find(b => b.textContent === 'Stop all candidates').click()")
    await page.until("document.querySelector('.rn-state-badge').textContent.trim() === 'stopped'", "stopped")
    results[f"{t}: Stop posts once and the comparison is stopped"] = calls().count("POST /api/compare/cmp_11111111/stop {}") == 1 and not await page.js("[...document.querySelectorAll('.cmp button')].some(b => b.textContent === 'Stop all candidates')")
    await page.js("[...document.querySelectorAll('.cmp button')].find(b => b.textContent === 'Remove the other worktrees').click()")
    await page.until("!!document.querySelector('[data-cleanup-note]')", "the cleanup note")
    note = await page.js(TXT("[data-cleanup-note]"))
    results[f"{t}: cleanup says what it removed, what it kept and why, and that no branch was deleted"] = "Removed 1 worktree" in note and "C (the task is parked" in note and "No branch was deleted" in note
    unnamed = await page.js("[...document.querySelectorAll('.cmp button, .cmp input')].filter(b => !(b.textContent.trim() || b.getAttribute('aria-label') || (b.closest('label') || {textContent: ''}).textContent.trim())).length")
    results[f"{t}: every control of the page has a name"] = unnamed == 0
    await env.size(700, 500)
    await page.js("window.dispatchEvent(new Event('resize'))")
    await asyncio.sleep(0.3)
    results[f"{theme} 700x500: the table scrolls inside itself and the page does not"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"compare-narrow-{theme}")
    # Delete (workflows.md section 22.8): only once it is over, with a confirm; Cancel sends nothing.
    delete_btn = "[...document.querySelectorAll('.cmp button')].find(b => b.textContent === 'Delete this comparison')"
    await env.size(1200, 820)
    await page.js(f"{delete_btn}.click()")
    await page.until("!!document.querySelector('[role=alertdialog]')", "the confirm")
    await page.js("[...document.querySelectorAll('[role=alertdialog] button')].find(b => b.textContent === 'Cancel').click()")
    await page.until("!document.querySelector('[role=alertdialog]')", "the confirm closed")
    results[f"{t}: Delete asks first and Cancel sends nothing"] = not any(c.startswith("DELETE") for c in calls())
    await page.js(f"{delete_btn}.click()")
    await page.until("!!document.querySelector('[role=alertdialog]')", "the confirm again")
    await page.js("[...document.querySelectorAll('[role=alertdialog] button')].find(b => b.textContent === 'Delete').click()")
    await page.until("!document.querySelector('.cmp') && !document.querySelector('[data-compare=cmp_11111111]')", "the comparison gone from the page")
    results[f"{t}: Confirm deletes the record and the page drops it from the list"] = "DELETE /api/compare/cmp_11111111" in calls()


async def checks_card(env, results, theme):
    page, t = env.page, f"{theme} 1200x820"
    await env.size(1200, 820)
    pending = [{"name": "unit", "argv": ["cargo", "test", "--workspace"], "cwd": None, "timeout": 600, "env": [], "required": True, "hash": "h" * 64, "files": []}]
    c = comparison("cmp_33333333", "awaiting_checks", [cand(l, None, state="queued", runState=None, taskState=None, rounds=0, branch=None) for l in "AB"], pendingChecks=pending)
    await env.open(theme, hash="&view=runs", **cfg([c]))
    await page.until("!!document.querySelector('[data-compare]')", "the list")
    await page.js("document.querySelector('[data-compare=cmp_33333333]').click()")
    await page.until("!!document.querySelector('.rn-checks-card')", "the card")
    results[f"{t}: unapproved check commands are shown verbatim before anything starts"] = "cargo test --workspace" in await page.js(TXT(".rn-check-argv")) and "nothing has started yet" in await page.js(TXT(".rn-checks-card")) and "waiting for a free slot" in await page.js(TXT("[data-fact=status] td[data-label=A]"))
    results[f"{t}: a comparison that waits for its checks cannot be deleted"] = not await page.js("[...document.querySelectorAll('.cmp button')].some(b => b.textContent === 'Delete this comparison')")
    await page.shot(f"compare-checks-{theme}")
    await page.js("[...document.querySelectorAll('.rn-checks-card button')].find(b => b.textContent === 'Approve and start').click()")
    await page.until("!document.querySelector('.rn-checks-card')", "approved")
    results[f"{t}: Approve posts exactly the hashes of the card and the candidates start"] = f'POST /api/compare/cmp_33333333/checks/approve {{"hashes": ["{"h" * 64}"]}}' in calls() and "implementing" in await page.js(TXT("[data-fact=status] td[data-label=A]"))


async def main():
    results = {}
    async with Env("kagent-compare", tempfile.gettempdir() + "/kagent-v003-compare-shots") as env:
        for theme in ("dark", "light"):
            await form_checks(env, results, theme)
            await facts_checks(env, results, theme)
            await checks_card(env, results, theme)
        errors = [e for e in env.page.errors if not ("/api/compare" in e and ("status of 409" in e or "status of 404" in e or "status of 400" in e))]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
