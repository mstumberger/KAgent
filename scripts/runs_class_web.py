"""The class of a task on the runs board (workflows.md section 19), a part of test-runs-web.py: at the plan gate each task shows its class and the worker it
will get, the owner can change the class before he approves (the approval posts the classes), a class value that could not be read is shown as text, after
approval the classes are fixed (no picker) and the Plan tab has the Class column, the tree a chip on hard tasks; a definition with one worker shows a hard
task as "not used". Dark, light, 700 px. The mock applies the owner's classes the way the daemon does."""
import asyncio, json

import picker_web_lib as lib
from picker_web_lib import calls

P1 = "/home/me/code/kagent"
T0 = "2026-11-28T09:00:00Z"
TXT = lambda sel: f"document.querySelector({json.dumps(sel)}).textContent.trim()"
HOSTILE = "<img src=x onerror=window.__pwned=1>"
HARD = {"worker": {"kind": "subagent", "profile": "general"}, "model": "p::strong"}
STEPS = [
    {"id": "plan", "role": "planner", "worker": {"kind": "subagent", "profile": "planner"}, "model": None, "gate": "owner"},
    {"id": "build", "role": "implementer", "worker": {"kind": "subagent", "profile": "implementer"}, "model": "p::cheap", "gate": None, "hard": HARD},
    {"id": "review", "role": "reviewer", "worker": {"kind": "subagent", "profile": "reviewer"}, "model": None, "gate": None},
]
ONE = [dict(STEPS[0]), {k: v for k, v in STEPS[1].items() if k != "hard"}, STEPS[2]]


def assigned(steps, cls):
    b = steps[1]
    w, m = (b["hard"]["worker"], b["hard"]["model"]) if cls == "hard" and b.get("hard") else (b["worker"], b["model"])
    return {"worker": f"{w['kind']}:{w['profile']}", "model": m, "byClass": bool(b.get("hard"))}


def task(id, title, state, cls, steps, **kw):
    t = {"id": id, "title": title, "description": "d", "doneWhen": ["x"], "dependsOn": [], "files": [], "ticket": None, "kaTicket": None, "state": state, "round": 0, "extraRounds": 0, "accepted": False,
         "error": "", "rounds": [], "workers": [], "progress": [], "changedFiles": [], "startedAt": None, "endedAt": None, "class": cls, "classBy": "planner", "classFixed": state != "waiting", "assigned": assigned(steps, cls)}
    t.update(kw)
    return t


def run(id, title, state, steps, tasks, **kw):
    r = {"id": id, "title": title, "workflow": "two", "project": P1, "state": state, "reason": "", "ticket": None, "goal": title, "definition": {"name": "two", "description": "d", "steps": steps},
         "originSession": None, "runSession": "rs" + id[-1], "planSummary": "The plan.", "tasks": tasks, "questions": [], "messages": [], "plannerSession": None, "rejections": 0, "report": "",
         "createdAt": f"2026-11-28T0{id[-1]}:00:00Z", "updatedAt": f"2026-11-28T0{id[-1]}:30:00Z", "hasClasses": any(s.get("hard") for s in steps)}
    r.update(kw)
    return r


NOTE = f"class: '{HOSTILE}' is not routine or hard, read as routine"
GATE = run("run_ffff1", "Classed plan", "awaiting_approval", STEPS, [task("T1", "Mechanical part", "waiting", "routine", STEPS), task("T2", "Design part", "waiting", "hard", STEPS), task("T3", "Odd class", "waiting", "routine", STEPS, classNote=NOTE)])
SINGLE = run("run_ffff2", "One worker", "working", ONE, [task("T1", "Hard but unused", "implementing", "hard", ONE), task("T2", "Plain", "waiting", "routine", ONE)])


def install():
    if getattr(lib, "_class_wrapped", False):
        return
    inner = lib.runs_route

    def wrapped(method, path, body):
        out = inner(method, path, body)
        if out and method == "POST" and path.endswith("/plan") and (body or {}).get("action") == "approve" and out[0] == 200:
            r = out[1]
            edits = {t["id"]: t for t in (body.get("tasks") or [])}
            for t in r["tasks"]:
                want = edits.get(t["id"], {}).get("class")
                if want and want != t["class"]:
                    t.update({"class": want, "classBy": "owner", "assigned": assigned(r["definition"]["steps"], want)})
                t["classFixed"] = True
        return out

    lib.runs_route = wrapped
    lib._class_wrapped = True


async def class_checks(env, results, theme, cfg):
    install()
    page = env.page
    t = f"{theme} 1200x820"
    await env.size(1200, 820)
    await env.open(theme, hash="&view=runs", **dict(cfg, runs=[GATE, SINGLE], run_children={}, run_diffs={}, details={}))
    await page.until("document.querySelectorAll('.rn-run').length === 2", "the runs")
    await page.js("document.querySelector('.rn-run[data-run=run_ffff1]').click()")
    await page.until("document.querySelectorAll('[data-class-row]').length === 3", "the class rows of the plan gate")
    rows = await page.js("[...document.querySelectorAll('[data-class-row]')].map(r => r.dataset.classRow + ':' + r.querySelector('[aria-checked=true]').dataset.classChoice + ':' + r.querySelector('[data-assigned-now]').textContent)")
    results[f"{t}: the plan gate shows each task's class and the worker that class will get"] = rows == ["T1:routine:subagent implementer, p::cheap", "T2:hard:subagent general, p::strong", "T3:routine:subagent implementer, p::cheap"]
    note = await page.js(TXT("[data-class-note=T3]"))
    results[f"{t}: a class value that could not be read is shown as text, never as markup"] = note == NOTE and await page.js("window.__pwned === undefined && document.querySelectorAll('[data-class-note] img').length === 0")
    await page.shot(f"class-gate-{theme}")
    await page.js("document.querySelector('[data-class-row=T1] [data-class-choice=hard]').click()")
    await asyncio.sleep(0.1)
    results[f"{t}: changing a class changes the worker shown for it"] = await page.js(TXT("[data-class-row=T1] [data-assigned-now]")) == "subagent general, p::strong"
    await page.js("[...document.querySelectorAll('.rn-approval .rn-actions button')].find(b => b.textContent === 'Approve plan').click()")
    await asyncio.sleep(0.3)
    posted = [c for c in calls() if c.startswith("POST /api/runs/run_ffff1/plan") and "approve" in c]
    results[f"{t}: Approve posts the class of every task"] = len(posted) == 1 and json.loads(posted[0].split("plan ", 1)[1]) == {"action": "approve", "tasks": [{"id": "T1", "class": "hard"}, {"id": "T2", "class": "hard"}, {"id": "T3", "class": "routine"}]}
    await page.js('window.__emit({"type": "runUpdated", "runId": "run_ffff1", "project": "%s", "state": "working", "done": 0, "total": 3})' % P1)
    await page.until("!document.querySelector('.rn-approval')", "the card goes after approval")
    results[f"{t}: after approval nothing can change a class (no picker)"] = await page.js("document.querySelectorAll('.rn-classpick').length === 0")
    cells = await page.js("[...document.querySelectorAll('.rn-table tbody tr')].map(r => r.dataset.task + ':' + r.querySelector('.rn-class').textContent.trim())")
    results[f"{t}: the Plan tab has a Class column with the worker, and says what the owner set"] = cells[0].startswith("T1:hard subagent general, p::strong, set by you") and cells[1].startswith("T2:hard subagent general") and cells[2].startswith("T3:routine subagent implementer, p::cheap")
    chips = await page.js("[...document.querySelectorAll('.rn-task [data-class-chip]')].map(c => c.closest('.rn-task').dataset.task)")
    results[f"{t}: the tree marks the hard tasks"] = chips == ["T1", "T2"]
    await page.shot(f"class-plan-{theme}")
    await page.js("document.querySelector('.rn-run[data-run=run_ffff2]').click()")
    await page.until("(document.querySelector('.rn-run-head h2') || {textContent: ''}).textContent.includes('One worker')", "the one worker run")
    await page.js("[...document.querySelectorAll('[role=tab]')].find(b => b.textContent === 'Plan').click()")
    await page.until("!!document.querySelector('.rn-table')", "the plan")
    one = await page.js(TXT("[data-class-of=T1]"))
    results[f"{t}: a workflow with one worker shows a hard task as not used"] = "hard" in one and "not used" in one and await page.js("document.querySelectorAll('.rn-classpick').length === 0 && !document.querySelector('.rn-task [data-class-chip]')")
    unnamed = await page.js("[...document.querySelectorAll('.rn-plan button')].filter(b => !(b.textContent.trim() || b.getAttribute('aria-label'))).length")
    results[f"{t}: every control of the class UI has a name"] = unnamed == 0
    await env.open(theme, hash="&view=runs", **dict(cfg, runs=[GATE], run_children={}, run_diffs={}, details={}))
    await env.size(700, 500)
    await page.until("document.querySelectorAll('.rn-run').length === 1", "the run narrow")
    await page.js("document.querySelector('.rn-run[data-run=run_ffff1]').click()")
    await page.until("document.querySelectorAll('[data-class-row]').length === 3", "the gate narrow")
    await lib.in_themes(page, results, f"{t.replace('1200x820', '700x500')}: the class rows fit the narrow width", "document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"class-narrow-{theme}")
