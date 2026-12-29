"""The project's provider rule on the runs board (workflows.md section 21), a part of test-runs-web.py: at the plan gate the card shows the rule and
each worker it refuses with the reason, BEFORE approval; Approve is refused (409) while one is listed and the page says why; the reason is text, never
markup; a run under a rule that refuses nothing shows the rule only. Dark, light, 700 px. The mock refuses the approval as the daemon does."""
import asyncio, json

import picker_web_lib as lib
from picker_web_lib import calls

P1 = "/home/me/code/acme"
HOSTILE = "<img src=x onerror=window.__pwned=1>"
WHY = f"not sent: project acme allows only local providers; p::strong {HOSTILE} is at Cloud (https://cloud.example)"
STEPS = [
    {"id": "plan", "role": "planner", "worker": {"kind": "subagent", "profile": "planner"}, "model": None, "gate": "owner"},
    {"id": "build", "role": "implementer", "worker": {"kind": "subagent", "profile": "implementer"}, "model": None, "gate": None},
    {"id": "review", "role": "reviewer", "worker": {"kind": "subagent", "profile": "reviewer"}, "model": None, "gate": None},
]
TXT = lambda sel: f"document.querySelector({json.dumps(sel)}).textContent.trim()"


def task(id):
    return {"id": id, "title": f"Task {id}", "description": "d", "doneWhen": ["x"], "dependsOn": [], "files": [], "ticket": None, "kaTicket": None, "state": "waiting", "round": 0, "extraRounds": 0,
            "accepted": False, "error": "", "rounds": [], "workers": [], "progress": [], "changedFiles": [], "startedAt": None, "endedAt": None}


def run(id, title, rule):
    return {"id": id, "title": title, "workflow": "two", "project": P1, "state": "awaiting_approval", "reason": "", "ticket": None, "goal": title, "definition": {"name": "two", "description": "d", "steps": STEPS},
            "originSession": None, "runSession": "rs" + id[-1], "planSummary": "The plan.", "tasks": [task("T1"), task("T2")], "questions": [], "messages": [], "plannerSession": None, "rejections": 0,
            "report": "", "createdAt": f"2026-12-04T0{id[-1]}:00:00Z", "updatedAt": f"2026-12-04T0{id[-1]}:30:00Z", "providerRule": rule}


REFUSING = run("run_gggg1", "Ruled plan", {"text": "project acme allows only local providers", "refused": [{"task": "T2", "role": "implementer", "worker": "general", "why": WHY}]})
CLEAN = run("run_gggg2", "Clean plan", {"text": "project acme allows only local providers", "refused": []})


def install():
    if getattr(lib, "_rule_wrapped", False):
        return
    inner = lib.runs_route

    def wrapped(method, path, body):
        if method == "POST" and path == "/api/runs/run_gggg1/plan" and (body or {}).get("action") == "approve":
            lib.CALLS.append(f"POST {path} {json.dumps(body)}")
            return 409, {"error": {"code": "conflict", "message": "the project's provider rule refuses a worker of this plan; change the task's class, the plan or the rule: T2 implementer (general): " + WHY}}
        return inner(method, path, body)

    lib.runs_route = wrapped
    lib._rule_wrapped = True


async def rule_checks(env, results, theme, cfg):
    install()
    page = env.page
    t = f"{theme} 1200x820"
    await env.size(1200, 820)
    await env.open(theme, hash="&view=runs", **dict(cfg, runs=[REFUSING, CLEAN], run_children={}, run_diffs={}, details={}))
    await page.until("document.querySelectorAll('.rn-run').length === 2", "the runs")
    await page.js("document.querySelector('.rn-run[data-run=run_gggg1]').click()")
    await page.until("!!document.querySelector('.rn-approval [data-testid=run-provider-rule]')", "the rule on the gate")
    card = await page.js(TXT(".rn-approval [data-testid=run-provider-rule]"))
    refused = await page.js("[...document.querySelectorAll('[data-refused]')].map(l => l.dataset.refused + '|' + l.textContent.trim())")
    results[f"{t}: the plan gate shows the rule and the refused worker with its reason before approval"] = card.startswith("Provider rule: project acme allows only local providers.") and refused == [f"T2:implementer|T2 implementer (general): {WHY}"] and "Approval is refused while a worker is listed" in card
    results[f"{t}: the reason is text, never markup"] = await page.js("window.__pwned === undefined && document.querySelectorAll('[data-testid=run-provider-rule] img').length === 0")
    await page.shot(f"rule-gate-{theme}")
    asked = lambda: len([c for c in calls() if c.startswith("POST /api/runs/run_gggg1/plan")])
    before = asked()
    await page.js("[...document.querySelectorAll('.rn-approval .rn-actions button')].find(b => b.textContent === 'Approve plan').click()")
    await page.until("!!document.querySelector('.rn-error')", "the refusal")
    results[f"{t}: Approve is refused and the page says why"] = "provider rule refuses a worker" in await page.js(TXT(".rn-error")) and await page.js("!!document.querySelector('.rn-approval')")
    results[f"{t}: the approval was asked once"] = asked() - before == 1
    await page.js("document.querySelector('.rn-run[data-run=run_gggg2]').click()")
    await page.until("(document.querySelector('.rn-run-head h2') || {textContent: ''}).textContent.includes('Clean plan') && !!document.querySelector('[data-testid=run-provider-rule]')", "the clean run")
    results[f"{t}: a rule that refuses nothing is shown as the rule only"] = await page.js("document.querySelectorAll('[data-refused]').length === 0 && !document.querySelector('[data-testid=run-provider-rule]').classList.contains('refused')")
    await env.open(theme, hash="&view=runs", **dict(cfg, runs=[REFUSING], run_children={}, run_diffs={}, details={}))
    await env.size(700, 500)
    await page.until("document.querySelectorAll('.rn-run').length === 1", "the run narrow")
    await page.js("document.querySelector('.rn-run[data-run=run_gggg1]').click()")
    await page.until("!!document.querySelector('[data-refused]')", "the gate narrow")
    await asyncio.sleep(0.1)
    await lib.in_themes(page, results, f"{t.replace('1200x820', '700x500')}: the rule card fits the narrow width", "document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"rule-narrow-{theme}")
