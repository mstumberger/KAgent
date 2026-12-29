"""Budgets and the stall limit on the runs board (workflows.md section 17), a part of test-runs-web.py: the bars of the run and of each task (the
numbers the daemon computed), the overshoot line, the card of a task that waits at a budget or a stall with the owner's three choices (Raise posts the
new limit of the hold's scope, Another model needs a model and the raise with it, Stop drops the task), the chip on the board, dark, light, 700 px.

The mock has no routes for the two new POSTs of the daemon (picker_web_lib.py is not changed by this part): `runs_route` is wrapped here and
answers them the way the daemon does for a task parked with a hold."""
import asyncio, json, re

import picker_web_lib as lib
from picker_web_lib import calls, model

P1 = "/home/me/code/kagent"
T0 = "2026-11-28T09:00:00Z"
TXT = lambda sel: f"document.querySelector({json.dumps(sel)}).textContent.trim()"
STEPS = [
    {"id": "build", "role": "implementer", "worker": {"kind": "subagent", "profile": "implementer"}, "model": None, "gate": None},
    {"id": "review", "role": "reviewer", "worker": {"kind": "subagent", "profile": "reviewer"}, "model": None, "gate": None},
]
HOSTILE = "<img src=x onerror=window.__pwned=1>"


def hold(kind, scope, unit, used, limit, over=0):
    return {"kind": kind, "scope": scope, "unit": unit, "used": used, "limit": limit, "over": over}


def parked(id, title, h, reason, **kw):
    t = {"id": id, "title": title, "description": "d", "doneWhen": ["x"], "dependsOn": [], "files": [], "ticket": None, "kaTicket": None, "state": "parked", "round": 1, "extraRounds": 0, "accepted": False,
         "error": "", "rounds": [], "workers": [], "progress": [], "changedFiles": [], "startedAt": None, "endedAt": None,
         "park": {"reason": reason, "until": None, "since": T0, "stage": "implementing", "auto": False, "hold": h}}
    t.update(kw)
    return t


def working(id, title):
    return {"id": id, "title": title, "description": "d", "doneWhen": ["x"], "dependsOn": [], "files": [], "ticket": None, "kaTicket": None, "state": "implementing", "round": 1, "extraRounds": 0, "accepted": False,
            "error": "", "rounds": [], "workers": [], "progress": [], "changedFiles": [], "startedAt": None, "endedAt": None}


def row(limits, requests, tokens, seconds, warned=None):
    r = {"limits": limits, "used": {"requests": requests, "tokens": tokens, "seconds": seconds}}
    if warned is not None:
        r["warned"] = warned
    return r


def run(id, title, state, tasks, budget, **kw):
    r = {"id": id, "title": title, "workflow": "capped", "project": P1, "state": state, "reason": "", "ticket": None, "goal": title, "definition": {"name": "capped", "description": "d", "steps": STEPS},
         "originSession": None, "runSession": "rs" + id[-1], "planSummary": "", "tasks": tasks, "questions": [], "messages": [], "plannerSession": None, "rejections": 0, "report": "",
         "createdAt": f"2026-11-28T0{id[-1]}:00:00Z", "updatedAt": f"2026-11-28T0{id[-1]}:30:00Z", "budget": budget}
    r.update(kw)
    return r


T1H = hold("budget", "task", "requests", 40, 40)
T2H = hold("stall", "task", "minutes", 15, 15)
BUDGET = {"run": row({"requests": 400, "tokens": 2000000, "minutes": 120}, 112, 1800000, 4200, {"tokens": 90}),
          "tasks": {"T1": row({"requests": 40, "minutes": 30}, 40, 90000, 600), "T3": row({"requests": 40, "minutes": 30}, 3, 1000, 60)},
          "stall": {"minutes": 15, "requests": 25}}
CAPPED = run("run_eeee1", "Capped run", "working", [
    parked("T1", "Hits its budget", T1H, "budget: requests, used 40 of 40"),
    parked("T2", "Stalls", T2H, f"stalled: no progress for 15 minutes {HOSTILE}"),
    working("T3", "Still has room"),
], BUDGET, over=[{"task": "T9", "scope": "task", "unit": "tokens", "used": 312000, "limit": 300000}], reason="")
RUN_SCOPE = run("run_eeee2", "Run budget reached", "parked", [parked("T1", "Asks for more", hold("budget", "run", "requests", 400, 400), "budget: requests of the whole run, used 400 of 400")],
                {"run": row({"requests": 400}, 400, 0, 0), "tasks": {}, "stall": None}, reason="waiting for you: budget: requests of the whole run, used 400 of 400")
PLAIN = run("run_eeee3", "No limits", "working", [working("T1", "Plain")], None)


def install():
    """Answer the two POSTs of the daemon (section 17.6) the way it does, once."""
    if getattr(lib, "_budget_wrapped", False):
        return
    inner = lib.runs_route
    row_of = lib.run_row
    # The row of the list says which runs wait at a hold, as the daemon's summary does (the mock's own row does not know the field).
    lib.run_row = lambda r: {**row_of(r), "waiting": any(((t.get("park") or {}).get("hold")) for t in r["tasks"] if t["state"] == "parked")}

    def wrapped(method, path, body):
        m = re.fullmatch(r"/api/runs/([^/]+)/tasks/([^/]+)/(budget|model)", path)
        if not m or method != "POST":
            return inner(method, path, body)
        lib.CALLS.append(f"POST {path} {json.dumps(body)}")
        r = lib.RUNS.get(m.group(1))
        t = next((x for x in r["tasks"] if x["id"] == m.group(2)), None) if r else None
        err = lambda status, code, message: (status, {"error": {"code": code, "message": message}})
        h = ((t or {}).get("park") or {}).get("hold")
        if not t or not h:
            return err(409, "conflict", f"task {m.group(2)} is not waiting for you")
        if m.group(3) == "budget" and body.get("scope") != h["scope"]:
            return err(409, "conflict", "this task stopped at the other scope's budget")
        t["state"], t["park"] = t["park"]["stage"], None
        r["state"] = "working"
        if m.group(3) == "model":
            t.setdefault("models", {})["implementer"] = body["model"]
        return 200, r

    lib.runs_route = wrapped
    lib._budget_wrapped = True


async def budget_checks(env, results, theme, cfg):
    install()
    page = env.page
    t = f"{theme} 1200x820"
    await env.size(1200, 820)
    models = [model("anthropic", "Anthropic", "claude-opus-4-6"), model("gemini", "Google Gemini", "gemini-2.5-pro")]
    await env.open(theme, hash="&view=runs", **dict(cfg, runs=[CAPPED, RUN_SCOPE, PLAIN], run_children={}, run_diffs={}, details={}, models=models))
    await page.until("document.querySelectorAll('.rn-run').length === 3", "the runs")
    chips = await page.js("[...document.querySelectorAll('.rn-run')].map(r => r.dataset.run + ':' + (r.querySelector('[data-hold-chip=run]') ? r.querySelector('[data-hold-chip=run]').textContent : ''))")
    results[f"{t}: the board marks a run that waits at a budget or a stall, and only that one"] = sorted(chips) == ["run_eeee1:waits for you", "run_eeee2:waits for you", "run_eeee3:"]
    await page.click_when(".rn-run[data-run=run_eeee1]", ".rn-run[data-run=run_eeee1]")
    await page.until("!!document.querySelector('.rn-run-head')", "the run")
    tasks = await page.js("[...document.querySelectorAll('.rn-task')].map(r => r.dataset.task + ':' + (r.querySelector('[data-hold-chip]') ? r.querySelector('[data-hold-chip]').textContent : ''))")
    results[f"{t}: the tree says which task is at its budget and which stalled"] = tasks == ["T1:at its budget", "T2:stalled", "T3:"]
    await page.js("[...document.querySelectorAll('[role=tab]')].find(b => b.textContent === 'Plan').click()")
    await page.until("!!document.querySelector('.rn-table')", "the plan")
    bars = await page.js("""[...document.querySelectorAll('[data-budgets=run] .rn-bar')].map(b => b.dataset.unit + '|' + b.querySelector('.rn-bar-text').textContent + '|' + b.querySelector('[role=progressbar]').getAttribute('aria-valuenow') + '/' + b.querySelector('[role=progressbar]').getAttribute('aria-valuemax'))""")
    results[f"{t}: the run's bars say what is used of each limit, in minutes too"] = bars == ["requests|requests 112 of 400|112/400", "tokens|tokens 1800000 of 2000000|1800000/2000000", "minutes|minutes 70 of 120|70/120"]
    marks = await page.js("""[...document.querySelectorAll('[data-budgets=run] .rn-bar')].map(b => b.dataset.unit + ':' + (b.dataset.warned || '') + ':' + [...b.querySelectorAll('.rn-bar-mark')].map(m => m.dataset.level + '@' + m.style.left + '/' + m.title).join(','))""")
    results[f"{t}: a bar is marked where a notice was sent, and only that bar"] = marks == ["requests::", "tokens:90:90@90%/a notice was sent at 90%", "minutes::"]
    results[f"{t}: the stall limit is said"] = "Stall limit: 15 minutes without progress, 25 requests without progress" in await page.js(TXT("[data-stall]"))
    results[f"{t}: a limit that an answer went past is said as an overshoot"] = "Over its limit: task T9, tokens 312000 of 300000" in await page.js(TXT("[data-over=tokens]"))
    t1 = await page.js("[...document.querySelectorAll('[data-budget=task-T1] .rn-bar')].map(b => b.dataset.unit + ':' + b.dataset.full + ':' + b.querySelector('.rn-bar-text').textContent)")
    results[f"{t}: a task's bar is full at its limit, and a task without a hold has its own bars"] = t1 == ["requests:true:requests 40 of 40", "minutes:false:minutes 10 of 30"] and await page.js("!!document.querySelector('[data-budget=task-T3]')")
    results[f"{t}: the hold shows the daemon's reason, as text"] = await page.js(TXT(".rn-hold[data-task=T1] [data-hold-reason]")) == "budget: requests, used 40 of 40"
    stall = await page.js(TXT(".rn-hold[data-task=T2] [data-hold-reason]"))
    results[f"{t}: a stall reason with markup in it is text, never markup"] = stall.startswith("stalled: no progress for 15 minutes <img") and await page.js("window.__pwned === undefined && document.querySelectorAll('.rn-hold img').length === 0")
    results[f"{t}: a budget hold offers Raise, another model and Stop, a stall Continue instead of Raise"] = (
        await page.js("[...document.querySelectorAll('.rn-hold[data-task=T1] [data-choice]')].map(c => c.dataset.choice)") == ["raise", "model", "stop"]
        and await page.js("[...document.querySelectorAll('.rn-hold[data-task=T2] [data-choice]')].map(c => c.dataset.choice)") == ["continue", "model", "stop"])
    results[f"{t}: Raise starts at half as much again and is refused below what is used"] = (
        await page.js("document.querySelector('.rn-hold[data-task=T1] input').value") == "60"
        and not await page.js("document.querySelector('[aria-label=\"Raise the budget of T1\"]').disabled"))
    await page.js("(() => { const i = document.querySelector('.rn-hold[data-task=T1] input'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, '40'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await asyncio.sleep(0.1)
    results[f"{t}: a limit that is not above what is used cannot be sent"] = await page.js("document.querySelector('[aria-label=\"Raise the budget of T1\"]').disabled") and "above 40" in await page.js(TXT(".rn-hold[data-task=T1] [data-hint]"))
    await page.js("(() => { const i = document.querySelector('.rn-hold[data-task=T1] input'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, '80'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await asyncio.sleep(0.1)
    results[f"{t}: Another model waits for a model"] = await page.js("document.querySelector('[aria-label=\"Continue T1 with another model\"]').disabled")
    await page.shot(f"budget-hold-{theme}")
    # Another model: the chooser, then the button posts the model with the raise.
    await page.click_when(".rn-hold[data-task=T1] .mc-field button", ".rn-hold[data-task=T1] .mc-field button")
    await page.until("document.querySelectorAll('.mc-model').length > 0", "the chooser")
    await page.js("[...document.querySelectorAll('.mc-model')].find(r => r.textContent.includes('claude-opus-4-6')).click()")
    await asyncio.sleep(0.2)
    await page.click_when("[aria-label=\"Continue T1 with another model\"]", "[aria-label=\"Continue T1 with another model\"]")
    await page.until("document.querySelector('.rn-hold[data-task=T1]') === null", "the card goes when the task goes on")
    posted = [c for c in calls() if c.startswith("POST /api/runs/run_eeee1/tasks/T1/model ")]
    results[f"{t}: Continue with this model posts the model and the new limit"] = len(posted) == 1 and json.loads(posted[0].split(" ", 2)[2]) == {"model": "anthropic::claude-opus-4-6", "requests": 80}
    results[f"{t}: the task says which model the owner picked"] = "implementer anthropic::claude-opus-4-6" in await page.js(TXT("[data-models=T1]"))
    # Stop: Drop is the existing decision; Continue of a stall is the existing route.
    await page.click_when("[aria-label=\"Continue T2\"]", "[aria-label=\"Continue T2\"]")
    await page.until("document.querySelector('.rn-hold[data-task=T2]') === null", "the stalled task goes on")
    results[f"{t}: a stalled task is continued by the existing route"] = "POST /api/runs/run_eeee1/tasks/T2/continue {}" in calls()
    # A hold of the run: raise the run's limit.
    await page.click_when(".rn-run[data-run=run_eeee2]", ".rn-run[data-run=run_eeee2]")
    await page.until("document.querySelector('.rn-run-head h2') && document.querySelector('.rn-run-head h2').textContent.includes('Run budget')", "the run with a hold of the run")
    await page.js("[...document.querySelectorAll('[role=tab]')].find(b => b.textContent === 'Plan').click()")
    await page.until("!!document.querySelector('.rn-hold')", "the card of the run's hold")
    results[f"{t}: a hold of the whole run says so, and another model waits for the run to be raised"] = (
        "for the whole run" in await page.js(TXT(".rn-hold label")) and await page.js("document.querySelector('[aria-label=\"Continue T1 with another model\"]').disabled")
        and "Raise the run's budget first" in await page.js(TXT(".rn-hold [data-choice=model] [data-hint]")))
    await page.click_when("[aria-label=\"Raise the budget of T1\"]", "[aria-label=\"Raise the budget of T1\"]")
    await page.until("document.querySelector('.rn-hold') === null", "the run goes on")
    posted = [c for c in calls() if c.startswith("POST /api/runs/run_eeee2/tasks/T1/budget ")]
    results[f"{t}: Raise posts the scope of the hold and the new limit"] = len(posted) == 1 and json.loads(posted[0].split(" ", 2)[2]) == {"scope": "run", "requests": 600}
    # A run with no limits shows nothing of this.
    await page.click_when(".rn-run[data-run=run_eeee3]", ".rn-run[data-run=run_eeee3]")
    await page.until("document.querySelector('.rn-run-head h2') && document.querySelector('.rn-run-head h2').textContent.includes('No limits')", "the plain run")
    results[f"{t}: a run with no limits has no bars and no card"] = await page.js("!document.querySelector('.rn-budgets') && !document.querySelector('.rn-hold') && !document.querySelector('.rn-bar')")
    unnamed = await page.js("[...document.querySelectorAll('.rn-plan button, .rn-plan input')].filter(b => !(b.textContent.trim() || b.getAttribute('aria-label'))).length")
    results[f"{t}: every control of the budget has a name"] = unnamed == 0
    # Narrow.
    await page.click_when(".rn-run[data-run=run_eeee1]", ".rn-run[data-run=run_eeee1]")
    await page.until("(document.querySelector('.rn-run-head h2') || {textContent: ''}).textContent.includes('Capped')", "the run again")
    await env.size(700, 500)
    await page.js("window.dispatchEvent(new Event('resize'))")
    await asyncio.sleep(0.2)
    await page.js("[...document.querySelectorAll('[role=tab]')].find(b => b.textContent === 'Plan') && [...document.querySelectorAll('[role=tab]')].find(b => b.textContent === 'Plan').click()")
    await asyncio.sleep(0.2)
    await lib.in_themes(page, results, f"{t.replace('1200x820', '700x500')}: the bars and the card fit the narrow width", "document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"budget-narrow-{theme}")
