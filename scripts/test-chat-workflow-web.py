#!/usr/bin/env python3
"""A workflow for a conversation (flows.md section 1), in headless Chrome against the mocked API (picker_web_lib.py). The Workflow chip
and its chooser (shipped first, search, None), the next message that starts a run through POST /api/runs and is not sent as a message,
`/run`, the refusals under the composer, the run cards with Open run and Stop, live by `runUpdated`. Dark and light at 1200x820 and
360x640. Screenshots go to /tmp/kagent-chat-workflow-shots/. Run from the repo root with KAGENT_DIST set to a build of web/."""
import asyncio, json, sys, tempfile
import picker_web_lib as lib
from picker_web_lib import Env, calls, report

PROJECT = "/home/me/code/app"
GOAL = "fix the slow start <img src=x onerror=window.__pwned=1>"
CHIP = "document.querySelector('.wf-chip')"
INPUT = "document.querySelector('.composer textarea')"
STEPS = [{"id": "plan", "role": "planner", "worker": {"kind": "subagent", "profile": "planner"}, "model": None, "gate": "owner"}]
WORKFLOWS = [
    {"name": "mine", "description": "My own: plan only.", "shipped": False, "steps": STEPS},
    {"name": "implement-review", "description": "Plan, build and review each task.", "shipped": True, "steps": STEPS},
    {"name": "plan-only", "description": "Only a plan.", "shipped": True, "steps": STEPS},
]


def run(rid, session, goal="an older goal", state="working", created="2026-11-28T10:00:00Z"):
    return {"id": rid, "title": goal, "workflow": "plan-only", "project": PROJECT, "state": state, "reason": "", "ticket": None, "goal": goal,
            "definition": {"name": "plan-only", "description": "", "steps": STEPS}, "originSession": session, "runSession": f"rs_{rid}", "planSummary": "",
            "tasks": [], "questions": [], "messages": [], "plannerSession": None, "rejections": 0, "report": "", "createdAt": created, "updatedAt": created}


async def submit(page, text):
    await page.js(f"""(() => {{ const t = {INPUT};
        Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, {json.dumps(text)});
        t.dispatchEvent(new Event('input', {{ bubbles: true }})); }})()""")
    await asyncio.sleep(0.2)
    await page.js("document.querySelector('.composer').requestSubmit()")
    await asyncio.sleep(0.5)


async def search(page, text):
    await page.js(f"""(() => {{ const t = document.querySelector('.wf-search');
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(t, {json.dumps(text)});
        t.dispatchEvent(new Event('input', {{ bubbles: true }})); }})()""")
    await asyncio.sleep(0.2)


async def open_chooser(page):
    await page.js(f"{CHIP}.click()")
    await page.until("document.querySelectorAll('.wf-row').length > 0 && !document.querySelector('.wf-note')", "the chooser")


def posted(prefix):
    return [c for c in calls() if c.startswith(prefix)]


def started():
    return [json.loads(c.split(" ", 2)[2]) for c in posted("POST /api/runs {")]


def messages():
    return posted("POST /api/sessions/s1/messages")


async def choose_and_start(env, results, t, theme):
    page = env.page
    lib.CALLS[:] = []
    await env.open(theme, workflows=WORKFLOWS, session={"project": PROJECT})
    results[f"{t}: without a choice the chip says Workflow and there is no card"] = await page.js(f"{CHIP}.textContent === 'Workflow' && !{CHIP}.classList.contains('on') && !document.querySelector('.wf-card')")
    await open_chooser(page)
    order = await page.js("[...document.querySelectorAll('.wf-row')].map(r => r.dataset.workflow)")
    results[f"{t}: None, then the shipped ones, then the own ones"] = order == ["", "implement-review", "plan-only", "mine"]
    results[f"{t}: each has its description under its name"] = "Plan, build and review each task." in await page.js("document.querySelector('[data-workflow=implement-review]').innerText")
    results[f"{t}: the search box has the focus"] = await page.js("document.activeElement === document.querySelector('.wf-search')")
    results[f"{t}: the chooser is inside the window"] = await page.js("(() => { const r = document.querySelector('.wf-pop').getBoundingClientRect(); return r.left >= 0 && r.right <= innerWidth && r.top >= 0; })()")
    await page.shot(f"chooser-{theme}")
    await search(page, "only a plan")
    results[f"{t}: the search reads the descriptions"] = await page.js("[...document.querySelectorAll('.wf-row')].map(r => r.dataset.workflow).join() === ',plan-only'")
    await page.key("Enter", "Enter", 13, text="\r")
    await asyncio.sleep(0.5)
    results[f"{t}: Enter picks the match and stores it"] = posted("POST /api/sessions/s1/workflow") == ['POST /api/sessions/s1/workflow {"name": "plan-only"}']
    results[f"{t}: picking closes the chooser and sends nothing"] = await page.js("!document.querySelector('.wf-pop')") and not messages() and not started()
    results[f"{t}: the chip shows the name"] = await page.js(f"{CHIP}.textContent === 'plan-only' && {CHIP}.classList.contains('on')")
    results[f"{t}: the placeholder says a run of it starts"] = await page.js(f"{INPUT}.placeholder") == "This message will start a run of plan-only"

    await submit(page, f"  {GOAL}  ")
    await page.until("!!document.querySelector('.wf-card')", "the card")
    results[f"{t}: the message starts a run with the goal, the folder and the conversation"] = started() == [{"workflow": "plan-only", "project": PROJECT, "goal": GOAL, "session": "s1"}]
    results[f"{t}: it is not sent as a message and the composer is empty"] = not messages() and await page.js(f"{INPUT}.value === ''")
    await page.until(f"document.querySelector('.wf-card-goal').textContent === {json.dumps(GOAL)}", "the goal on the card")
    card = await page.js("document.querySelector('.wf-card').innerText")
    results[f"{t}: the card shows the workflow, the state and the count"] = "plan-only" in card and "0/0 tasks done" in card and "lanning" in card
    results[f"{t}: a goal with markup is text"] = await page.js("!document.querySelector('.wf-card img') && window.__pwned === undefined")
    results[f"{t}: the choice stays"] = await page.js(f"{CHIP}.textContent === 'plan-only'")
    results[f"{t}: the card and the bar fit the width"] = await page.js("document.documentElement.scrollWidth <= innerWidth && (() => { const m = document.querySelector('.composer'); return m.scrollWidth <= m.clientWidth + 1; })()")
    await page.shot(f"card-{theme}")

    rid = next(iter(lib.RUNS))
    lib.RUNS[rid]["state"] = "working"
    lib.RUNS[rid]["tasks"] = [{"id": "T1", "state": "done"}, {"id": "T2", "state": "implementing"}]
    await page.js(f"window.__emit({{ type: 'runUpdated', runId: {json.dumps(rid)}, project: {json.dumps(PROJECT)}, state: 'working', done: 1, total: 2 }})")
    await page.until("document.querySelector('.wf-card').innerText.includes('1/2 tasks done')", "the live count")
    results[f"{t}: runUpdated moves the card"] = True
    await page.js("[...document.querySelectorAll('.wf-card button')].find(b => b.textContent === 'Stop').click()")
    await page.until("!/Stop/.test(document.querySelector('.wf-card-actions').textContent)", "the stopped card")
    results[f"{t}: Stop calls the stop route and goes away"] = f"POST /api/runs/{rid}/stop {{}}" in calls()
    # The two short tasks were for the card's count: the Runs view reads whole tasks.
    lib.RUNS[rid]["tasks"] = []
    await page.js("[...document.querySelectorAll('.wf-card button')].find(b => b.textContent === 'Open run').click()")
    await page.until(f"location.pathname === '/runs/{rid}'", "the run's place")
    await page.until("(document.querySelector('.rn-centre')?.innerText || '').includes('fix the slow start')", "the run in Runs")
    results[f"{t}: Open run shows that run in Runs"] = True


async def refusals(env, results, t, theme):
    page = env.page
    why = "three runs are active already"
    lib.CALLS[:] = []
    await env.open(theme, workflows=WORKFLOWS, session={"project": PROJECT, "workflow": "plan-only"}, run_error=why)
    await submit(page, "build it")
    await page.until("!!document.querySelector('.wf-under')", "the refusal")
    results[f"{t}: the daemon's sentence stands under the composer"] = await page.js("document.querySelector('.wf-under').textContent") == why
    results[f"{t}: a refused start gives the text back"] = await page.js(f"{INPUT}.value") == "build it" and not messages()

    lib.CALLS[:] = []
    await env.open(theme, workflows=WORKFLOWS, session={"workflow": "plan-only"})
    await submit(page, "build it")
    results[f"{t}: without a project folder nothing starts and the line says why"] = not started() and not messages() and "/project" in await page.js("document.querySelector('.wf-under')?.textContent || ''")
    results[f"{t}: and the text stays"] = await page.js(f"{INPUT}.value") == "build it"

    # A command and a skill go as they always do while a workflow is chosen.
    lib.CALLS[:] = []
    await env.open(theme, workflows=WORKFLOWS, session={"project": PROJECT, "workflow": "plan-only"})
    await submit(page, "/slow-machine why")
    results[f"{t}: a skill is still a message"] = len(messages()) == 1 and not started()
    await submit(page, "/home/me is full")
    results[f"{t}: a path is a goal, not a command"] = [b["goal"] for b in started()] == ["/home/me is full"]

    await open_chooser(page)
    results[f"{t}: the chosen one has the check mark"] = await page.js("!!document.querySelector('[data-workflow=plan-only] .pop-check') && document.querySelectorAll('.wf-row .pop-check').length === 1")
    await page.js("document.querySelector('.wf-row[data-workflow=\"\"]').click()")
    await asyncio.sleep(0.5)
    results[f"{t}: None clears the choice"] = 'POST /api/sessions/s1/workflow {"name": null}' in calls() and await page.js(f"{CHIP}.textContent === 'Workflow'")


async def slash(env, results, t, theme):
    page = env.page
    lib.CALLS[:] = []
    await env.open(theme, workflows=WORKFLOWS, session={"project": PROJECT})
    await submit(page, "/run plan-only")
    results[f"{t}: /run without a goal says how to write it"] = not started() and not messages() and "/run <workflow> <goal>" in await page.js("document.querySelector('.wf-under')?.textContent || ''")
    await submit(page, "/run implement-review tidy the logs\nand the cache")
    results[f"{t}: /run starts once with the rest as the goal"] = started() == [{"workflow": "implement-review", "project": PROJECT, "goal": "tidy the logs\nand the cache", "session": "s1"}]
    results[f"{t}: /run changes no stored choice"] = not posted("POST /api/sessions/s1/workflow") and await page.js(f"{CHIP}.textContent === 'Workflow'") and not messages()
    results[f"{t}: the refusal line is gone after it"] = await page.js("!document.querySelector('.wf-under')")

    lib.CALLS[:] = []
    runs = [run("run_b", "s1", "the later one", "done", "2026-11-28T11:00:00Z"), run("run_a", "s1", "the first one"), run("run_x", "s2", "another conversation")]
    await env.open(theme, workflows=WORKFLOWS, session={"project": PROJECT}, runs=runs)
    await page.until("document.querySelectorAll('.wf-card').length === 2", "the cards after a reload")
    results[f"{t}: this conversation's runs are there after a reload, oldest first"] = await page.js("[...document.querySelectorAll('.wf-card')].map(c => c.dataset.run).join() === 'run_a,run_b'")
    results[f"{t}: an ended run has no Stop"] = await page.js("document.querySelector('[data-run=run_b] .wf-card-actions').textContent === 'Open run'")


async def main():
    results = {}
    async with Env("kagent-chat-workflow", tempfile.gettempdir() + "/kagent-chat-workflow-shots") as env:
        for w, h in ((1200, 820), (360, 640)):
            for theme in ("dark", "light"):
                await env.size(w, h)
                t = f"{w}x{h} {theme}"
                await choose_and_start(env, results, t, theme)
                await refusals(env, results, t, theme)
                await slash(env, results, t, theme)
        # The one refusal the suite asks for is the browser's own line about a 409.
        errors = [e for e in env.page.errors if not ("/api/runs" in e and "status of 409" in e)]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
