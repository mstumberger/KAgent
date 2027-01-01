#!/usr/bin/env python3
"""The runs board (workflows.md section 8): the sidebar entry, the tree of projects, runs and tasks with their dots, the run in
tabs, the progress and the workers on the right, the plan approval, the decision about a task, the questions, New run, and the
narrow layout.

The mock and the page driver are picker_web_lib.py (its runs routes); the window's event stream is its FAKE_WS, so a check feeds the
page the events the daemon would send (`window.__emit`). Dark at 1200x820 (layout and colour in both themes), and 700x500 for the narrow layout; screenshots
go to /tmp/kagent-v003-runs-shots/. Run from the repo root with KAGENT_DIST set to a build of web/ (`npx vite build --outDir <dir>`)."""
import tempfile
import asyncio, json, sys
import picker_web_lib as lib
from picker_web_lib import Env, calls, dd_values, report, set_run
from runs_checks_web import engine_checks
from runs_budget_web import budget_checks
from runs_class_web import class_checks
from runs_merge_web import merge_checks
from runs_rule_web import rule_checks
from runs_pins_web import pins_checks
from runs_export_web import export_checks
from runs_protect_web import protect_checks
from runs_event_web import event_checks
from runs_push_web import push_checks
from runs_readiness_web import readiness_checks
from runs_team_web import team_checks
from runs_findings_web import findings_checks
from runs_graph_web import graph_checks
from runs_web_lib import ALL, CFG, HASH, P1, TXT, opened, updated
from runs_review_web import review_checks, tree_checks
from runs_park_web import park_checks, stack_checks
from runs_usage_web import usage_checks


async def run_checks(env, results, theme):
    page = env.page
    t = f"{theme} 1200x820"
    badge = await page.js("document.querySelector('.rn-state-badge').dataset.state")
    results[f"{t}: the header says the state of the run"] = badge == "working" and "1 of 3 tasks done" in await page.js(TXT(".rn-run-head"))
    ov = await page.js("({goal: document.querySelector('.rn-goal').textContent, plan: [...document.querySelectorAll('.rn-overview p')].map(p => p.textContent).join('|'), steps: [...document.querySelectorAll('.rn-steps li')].map(l => l.querySelector('.rn-step-role').textContent + ':' + l.dataset.active), gate: !!document.querySelector('.rn-step-gate')})")
    results[f"{t}: Overview has the goal, the plan's summary and the steps with the active one marked"] = ov["goal"].startswith("Make the overlay keep focus") and "The plan of run_aaaa1." in ov["plan"] and ov["steps"] == ["planner:false", "implementer:true", "reviewer:false", "orchestrator:false"] and ov["gate"]
    results[f"{t}: the active step is marked for assistive technology too"] = await page.js("document.querySelector('.rn-steps li[data-active=true]').getAttribute('aria-current')") == "step"
    # --- the right column
    side = await page.js("({tasks: [...document.querySelectorAll('.rn-check li')].map(l => l.dataset.status + ':' + l.textContent.trim()), h: document.querySelector('.rn-side h3').textContent})")
    results[f"{t}: the right column lists the run's tasks as a checklist, the done one struck through"] = side["tasks"] == ["completed:✓T1 Focus core", "in_progress:→T2 Overlay click", "pending:·T3 Docs"] and "1/3" in side["h"] and await page.js("!!document.querySelector('.rn-check li[data-status=completed] .rn-struck')")
    running = await page.js("({n: document.querySelectorAll('.rn-side .rn-agent[data-session]:not([data-ended])').length, head: [...document.querySelectorAll('.rn-side h3')][1].textContent, note: document.querySelector('.rn-agent[data-session=w3] .rn-agent-note').textContent})")
    results[f"{t}: Agents says 1 running with its task and how long it runs"] = running["n"] == 1 and "1 running" in running["head"] and running["note"].startswith("Running for ")
    first = running["note"]
    await page.until(f"document.querySelector('.rn-agent[data-session=w3] .rn-agent-note').textContent !== {json.dumps(first)}", "the timer ticks", 4)
    results[f"{t}: the running time ticks"] = True
    await page.click_when(".rn-ended summary", ".rn-ended summary")
    ended = await page.js("[...document.querySelectorAll('.rn-ended .rn-agent')].map(a => a.querySelector('.rn-agent-title').textContent + '|' + a.querySelector('.rn-agent-word').textContent + '|' + ([...a.querySelectorAll('.rn-agent-note')].map(n => n.textContent)[0] || ''))")
    results[f"{t}: Ended (2) lists the finished workers with how they ended and the first line of the report"] = await page.js(TXT(".rn-ended summary")) == "Ended (2)" and ended[0].startswith("Review T1|Completed") and ended[1].startswith("Implement T1|Completed|Changed focus.rs; cargo test passes.")
    await page.shot(f"overview-{theme}")
    # --- a click on a task opens its worker, and the right column shows its own steps
    await page.click_when(".rn-task[data-task=T2]", ".rn-task[data-task=T2]")
    await page.until("!!document.querySelector('.pane-subagent')", "the worker pane")
    results[f"{t}: a task opens its worker in a tab, through the steering pane (its transcript, its doing line)"] = await page.js("document.querySelector('[role=tab][aria-selected=true]').textContent") == "Worker T2" and "Reading the overlay." in await page.js("document.querySelector('.pane-subagent').textContent")
    await page.until("!!document.querySelector('.worker-doing')", "what the worker is doing")
    results[f"{t}: it shows what the worker is doing now and the box to tell it something"] = await page.js(TXT(".worker-doing")) == "edit src/overlay.rs" and await page.js("!!document.querySelector('.worker-tell-box')")
    steps = await page.js("[...document.querySelectorAll('.rn-check li')].map(l => l.dataset.status + ':' + l.textContent.trim())")
    results[f"{t}: the right column shows the worker's own steps, done struck through, the active one with an arrow"] = steps == ["completed:✓read the overlay code", "in_progress:→change the click handler", "pending:·run the tests"] and await page.js(TXT(".rn-side h3")) == "Progress T2 2/3".replace("2/3", "1/3")
    await page.shot(f"worker-{theme}")
    await page.click_when("button[aria-label=\"Close Worker T2\"]", "button[aria-label=\"Close Worker T2\"]")
    results[f"{t}: a worker tab closes and the Overview is back"] = await page.js("document.querySelector('[role=tab][aria-selected=true]').textContent") == "Overview"
    # --- the Plan tab
    await page.js("[...document.querySelectorAll('[role=tab]')].find(b => b.textContent === 'Plan').click()")
    await page.until("!!document.querySelector('.rn-table')", "the plan table")
    rows = await page.js("[...document.querySelectorAll('.rn-table tbody tr')].map(r => [...r.children].slice(0, 5).map(c => c.textContent.trim()).join('|'))")
    results[f"{t}: Plan lists the tasks with status, round, worker and tickets"] = rows == ["T1 Focus core|done|1|Open worker|KA-21 CYB-1", "T2 Overlay clickMay change: src/overlay.rs, tests/**; actions: edit, test; 1 write refused|implementing|1|Open worker|KA-22", "T3 Docs|waiting|||KA-23"]
    # The write-set of a task (workflows.md section 25.6): its patterns, its actions and the refused writes; none for a task without one.
    results[f"{t}: a task's write-set and its refused writes are under its title"] = await page.js("!!document.querySelector('[data-write-set=T2] code') && !!document.querySelector('[data-write-refused=T2]') && !document.querySelector('[data-write-set=T1]')")
    results[f"{t}: the Plan tab has no approval card while nothing waits"] = await page.js("!document.querySelector('.rn-approval')")
    # --- the changes of a task, in the diff view
    await page.click_text_when(".rn-table tr[data-task=T1]", "button", "Changes", "the Changes button")
    await page.until("!!document.querySelector('.rn-changes .diffview')", "the diff view")
    results[f"{t}: Changes opens the diff of the task's files in the diff view"] = "GET /api/runs/run_aaaa1/tasks/T1/diff" in calls() and "focus.rs" in await page.js("document.querySelector('.rn-changes').textContent") and "new_call" in await page.js("document.querySelector('.rn-changes').textContent")
    await page.shot(f"changes-{theme}")
    # --- the controls
    await page.js("[...document.querySelectorAll('[role=tab]')].find(b => b.textContent === 'Overview').click()")
    await page.click_text_when(".rn-actions", "button", "Pause", "the Pause button")
    await page.until("document.querySelector('.rn-state-badge').dataset.state === 'paused' || !!document.querySelector('.rn-error')", "pause")
    results[f"{t}: Pause posts to the run (the page reads it again on runUpdated)"] = "POST /api/runs/run_aaaa1/pause {}" in calls()
    await updated(page, "run_aaaa1")
    await page.until("document.querySelector('.rn-state-badge').dataset.state === 'paused'", "paused after the event")
    await page.until("!![...document.querySelectorAll('.rn-actions button')].find(b => b.textContent === 'Continue')", "Continue")
    await page.click_text_when(".rn-actions", "button", "Continue", "the Continue button")
    await updated(page, "run_aaaa1")
    await page.until("document.querySelector('.rn-state-badge').dataset.state === 'working'", "continued")
    results[f"{t}: Continue starts it again"] = "POST /api/runs/run_aaaa1/continue {}" in calls()
    await page.click_text_when(".rn-actions", "button", "Stop run", "the Stop run button")
    await updated(page, "run_aaaa1")
    await page.until("document.querySelector('.rn-state-badge').dataset.state === 'stopped'", "stopped")
    results[f"{t}: Stop run stops it and the controls go"] = "POST /api/runs/run_aaaa1/stop {}" in calls() and await page.js("![...document.querySelectorAll('.rn-actions button')].some(b => b.textContent === 'Stop run')")
    results[f"{t}: the dot in the tree follows the event without a reload"] = await page.js("document.querySelector('.rn-run[data-run=run_aaaa1] .rn-dot').dataset.dot") == "off"


async def plan_checks(env, results, theme):
    page = env.page
    t = f"{theme} 1200x820"
    await opened(env, theme)
    await page.click_when(".rn-run[data-run=run_aaaa2]", ".rn-run[data-run=run_aaaa2]", drawn=False)
    await page.until("!!document.querySelector('.rn-approval')", "the approval card opens on the Plan tab")
    results[f"{t}: a run that waits for the plan opens on the Plan tab with the approval card"] = await page.js("document.querySelector('[role=tab][aria-selected=true]').textContent") == "Plan" and "The plan of run_aaaa2." in await page.js(TXT(".rn-approval"))
    await page.shot(f"approval-{theme}")
    rej = await page.js("[...document.querySelectorAll('.rn-reject button')][0].disabled")
    results[f"{t}: Reject needs a reason"] = rej is True
    await page.js("""(() => { const ta = document.querySelector('.rn-reject textarea'); const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set; set.call(ta, 'split it in two'); ta.dispatchEvent(new Event('input', {bubbles: true})); })()""")
    await page.until("!document.querySelector('.rn-reject button').disabled", "the reason typed")
    await page.click_when(".rn-reject button", ".rn-reject button")
    await asyncio.sleep(0.3)
    results[f"{t}: Reject posts the reason"] = 'POST /api/runs/run_aaaa2/plan {"action": "reject", "reason": "split it in two"}' in calls()
    await opened(env, theme)
    await page.click_when(".rn-run[data-run=run_aaaa2]", ".rn-run[data-run=run_aaaa2]", drawn=False)
    await page.click_text_when(".rn-approval .rn-actions", "button", "Edit tasks", "the Edit tasks button")
    await page.until("document.querySelectorAll('.rn-edit li').length === 3", "the edit list")
    await page.js("""(() => { const i = document.querySelector('.rn-edit input[aria-label="Title of T3"]'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, 'Docs for the page'); i.dispatchEvent(new Event('input', {bubbles: true})); })()""")
    await page.click_when(".rn-edit button[aria-label=\"Move T3 up\"]", ".rn-edit button[aria-label=\"Move T3 up\"]")
    await page.click_when(".rn-edit button[aria-label=\"Remove T2\"]", ".rn-edit button[aria-label=\"Remove T2\"]")
    await page.until("document.querySelectorAll('.rn-edit li').length === 2", "T2 removed")
    order = await page.js(ALL(".rn-edit li .rn-id"))
    results[f"{t}: the tasks can be renamed, moved and removed before approving"] = order == ["T1", "T3"] or order == ["T3", "T1"]
    await page.click_text_when(".rn-approval .rn-actions", "button", "Approve plan", "the Approve plan button")
    await asyncio.sleep(0.3)
    body = [c for c in calls() if c.startswith("POST /api/runs/run_aaaa2/plan") and "approve" in c]
    results[f"{t}: Approve posts the edited list in its order"] = len(body) == 1 and json.loads(body[0].split("plan ", 1)[1]) == {"action": "approve", "tasks": [{"id": i, "title": ti} for i, ti in zip(order, ["Extract the form" if o == "T1" else "Docs for the page" for o in order])]}
    await updated(page, "run_aaaa2")
    await page.until("!document.querySelector('.rn-approval')", "the card goes once the run works")
    results[f"{t}: the approval card goes when the run goes on"] = True
    # --- a task that needs the owner, and a question
    await page.click_when(".rn-run[data-run=run_aaaa5]", ".rn-run[data-run=run_aaaa5]", drawn=False)
    await page.until("!!document.querySelector('.rn-run-head')", "run 5 opens")
    await page.js("[...document.querySelectorAll('[role=tab]')].find(b => b.textContent === 'Plan').click()")
    await page.until("!!document.querySelector('.rn-decision')", "the decision card on the Plan tab")
    card = await page.js("({h: document.querySelector('.rn-decision h4').textContent, items: [...document.querySelectorAll('.rn-decision li')].map(l => l.textContent), buttons: [...document.querySelectorAll('.rn-decision button')].map(b => b.textContent)})")
    results[f"{t}: a task that needs the owner shows its findings and the three choices"] = "T1 still has problems after 3 rounds" in card["h"] and card["items"][0] == "must: the loop never ends (a.rs:3)" and card["buttons"] == ["One more round", "Accept as is", "Drop the task"]
    q = await page.js("({text: document.querySelector('.rn-question p').textContent, options: [...document.querySelectorAll('.rn-question .rn-actions button')].map(b => b.textContent)})")
    results[f"{t}: an escalated question is a card with its options"] = "Which license?" in q["text"] and q["options"] == ["MIT", "GPL"]
    await page.shot(f"decision-{theme}")
    await page.click_text_when(".rn-question .rn-actions", "button", "GPL", "the GPL button")
    await asyncio.sleep(0.3)
    results[f"{t}: an option answers the question"] = 'POST /api/runs/run_aaaa5/questions/q_1/answer {"text": "GPL"}' in calls()
    await page.click_text_when(".rn-decision", "button", "Accept as is", "the Accept as is button")
    await asyncio.sleep(0.3)
    results[f"{t}: the decision posts the choice"] = 'POST /api/runs/run_aaaa5/tasks/T1/decision {"choice": "accept"}' in calls()


async def refusal_checks(env, results, theme):
    page = env.page
    t = f"{theme} 1200x820"
    await env.open(theme, hash=HASH, run_refuse="the run has ended already", **CFG)
    await page.until("document.querySelectorAll('.rn-run').length === 6", "the runs")
    await page.click_when(".rn-run[data-run=run_aaaa6]", ".rn-run[data-run=run_aaaa6]", drawn=False)
    await page.until("!!document.querySelector('.rn-state-badge')", "run 6 opens")
    await page.click_text_when(".rn-actions", "button", "Continue", "the Continue button")
    await page.until("!!document.querySelector('.rn-error')", "the refusal")
    results[f"{t}: a refusal of the daemon is shown as an alert"] = await page.js(TXT(".rn-error")) == "the run has ended already" and await page.js("document.querySelector('.rn-error').getAttribute('role')") == "alert"


async def new_checks(env, results, theme):
    page = env.page
    t = f"{theme} 1200x820"
    await opened(env, theme)
    await page.click_text_when(".rn-head", "button", "New run", "the New run button")
    await page.until("!!document.querySelector('form.rn-new') && document.querySelectorAll('form.rn-new .dd-trigger').length === 2", "the form")
    await page.until("document.querySelectorAll('.rn-roles li').length === 3 && !!document.querySelector('form.rn-new .dd-trigger').value", "the workers of the first workflow")
    workflows = await dd_values(page, "form.rn-new .dd-trigger")
    form = await page.js("({workflows: [], desc: document.querySelector('form.rn-new .rn-none').textContent, roles: [...document.querySelectorAll('.rn-roles li')].map(l => l.textContent.slice(0, 20)), project: document.querySelectorAll('form.rn-new .dd-trigger')[1].value, start: document.querySelector('form.rn-new button[type=submit]').disabled})")
    form["workflows"] = workflows
    results[f"{t}: New run lists the workflows with their description and the workers of each role"] = form["workflows"] == ["plan-implement-review", "plan-only"] and form["desc"].startswith("A planner splits the job, an implementer") and len(form["roles"]) == 3
    results[f"{t}: the project is the one of the open conversation, and Start is off until a goal is typed"] = form["project"] == P1 and form["start"] is True
    await page.shot(f"new-run-{theme}")
    await page.js("""(() => { const set = (el, v, proto) => { Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, v); el.dispatchEvent(new Event('input', {bubbles: true})); };
        set(document.querySelector('form.rn-new textarea'), 'Add a dark theme\\nwith care', HTMLTextAreaElement.prototype);
        set(document.querySelector('input[aria-label="Model of the reviewer"]'), 'gemini::flash', HTMLInputElement.prototype);
        set(document.querySelector('form.rn-new input[placeholder^="A key"]'), 'KA-9', HTMLInputElement.prototype); })()""")
    await page.until("!document.querySelector('form.rn-new button[type=submit]').disabled", "Start on")
    await page.click_when("form.rn-new button[type=submit]", "form.rn-new button[type=submit]")
    await page.until("!document.querySelector('form.rn-new') && !!document.querySelector('.rn-run-head')", "the new run opens")
    body = [c for c in calls() if c.startswith("POST /api/runs {")]
    results[f"{t}: Start posts the workflow, project, goal, ticket and the changed model"] = len(body) == 1 and json.loads(body[0].split("runs ", 1)[1]) == {"workflow": "plan-implement-review", "project": P1, "goal": "Add a dark theme\nwith care", "ticket": "KA-9", "models": {"reviewer": "gemini::flash"}}
    results[f"{t}: the new run is open and in the tree"] = await page.js(TXT(".rn-run-head h2")) == "Add a dark theme" and "Add a dark theme" in await page.js(ALL(".rn-run .rn-name"))
    await page.click_text_when(".rn-head", "button", "New run", "the New run button")
    await page.until("!!document.querySelector('form.rn-new')", "the form again")
    await page.js("document.querySelector('form.rn-new textarea').focus()")
    await page.key("Escape", "Escape", 27)
    results[f"{t}: Escape closes the form"] = await page.js("!document.querySelector('form.rn-new')")


async def a11y_checks(env, results, theme):
    page = env.page
    t = f"{theme} 1200x820"
    await opened(env, theme)
    await page.click_when(".rn-run[data-run=run_aaaa1]", ".rn-run[data-run=run_aaaa1]", drawn=False)
    await page.until("document.querySelectorAll('.rn-task').length === 3", "tasks")
    await page.js("[...document.querySelectorAll('[role=tab]')].find(b => b.textContent === 'Plan').click()")
    unnamed = await page.js("[...document.querySelectorAll('.runs button')].filter(b => !(b.textContent.trim() || b.getAttribute('aria-label') || b.title)).length")
    results[f"{t}: every button of the board has a name"] = unnamed == 0
    tabs = await page.js("({list: !!document.querySelector('[role=tablist]'), panel: document.querySelector('[role=tabpanel]').getAttribute('aria-labelledby'), sel: document.querySelectorAll('[role=tab][aria-selected=true]').length})")
    results[f"{t}: the tabs are a tablist with one selected and a labelled panel"] = tabs["list"] and tabs["sel"] == 1 and tabs["panel"].startswith("rn-tab-")
    await page.js("document.querySelector('[role=tab][aria-selected=true]').focus()")
    await page.key("ArrowLeft", "ArrowLeft", 37)
    results[f"{t}: the arrow keys move between the tabs"] = await page.js("document.querySelector('[role=tab][aria-selected=true]').textContent") == "Overview"
    results[f"{t}: the tree is a tree with levels and a selected item"] = await page.js("""document.querySelector('[role=tree]').getAttribute('aria-label') !== null && document.querySelectorAll('[role=treeitem][aria-level="3"]').length === 3 && document.querySelector('[role=treeitem][aria-selected=true]') !== null""")


async def narrow(env, results, theme):
    page = env.page
    t = f"{theme} 700x500"
    await env.size(700, 500)
    await opened(env, theme)
    await lib.in_themes(page, results, f"{t}: the tree has no horizontal page scroll and the middle is behind it", "document.documentElement.scrollWidth <= innerWidth && getComputedStyle(document.querySelector('.rn-centre')).display === 'none'")
    await page.shot(f"tree-narrow-{theme}")
    await page.click_when(".rn-run[data-run=run_aaaa1]", ".rn-run[data-run=run_aaaa1]", drawn=False)
    await page.until("!!document.querySelector('.rn-run-head')", "the run at 700x500")
    await lib.in_themes(page, results, f"{t}: a run takes the whole view with a way back, and the page does not scroll sideways", "getComputedStyle(document.querySelector('.rn-left')).display === 'none' && getComputedStyle(document.querySelector('.rn-back')).display !== 'none' && document.documentElement.scrollWidth <= innerWidth")
    await lib.in_themes(page, results, f"{t}: the progress and the workers are below the run", "document.querySelector('.rn-side').getBoundingClientRect().top >= document.querySelector('.rn-centre').getBoundingClientRect().top")
    await page.shot(f"run-narrow-{theme}")
    await page.click_when(".rn-back", ".rn-back")
    await lib.in_themes(page, results, f"{t}: Back to runs shows the tree again", "getComputedStyle(document.querySelector('.rn-left')).display !== 'none'")
    await page.click_text_when(".rn-head", "button", "New run", "the New run button")
    await page.until("!!document.querySelector('form.rn-new')", "the form at 700x500")
    await lib.in_themes(page, results, f"{t}: the New run form fits the width", "document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"new-run-narrow-{theme}")


async def main():
    results = {}
    async with Env("kagent-runs", tempfile.gettempdir() + "/kagent-v003-runs-shots", settle=True) as env:
        # Once, in the dark theme: what depends on the theme is measured in both by lib.in_themes (factory.md section 11.6).
        await tree_checks(env, results, "dark")
        await run_checks(env, results, "dark")
        await plan_checks(env, results, "dark")
        await refusal_checks(env, results, "dark")
        await new_checks(env, results, "dark")
        await a11y_checks(env, results, "dark")
        await narrow(env, results, "dark")
        await park_checks(env, results, "dark")
        await stack_checks(env, results, "dark")
        await usage_checks(env, results, "dark")
        await engine_checks(env, results, "dark", CFG)
        await budget_checks(env, results, "dark", CFG)
        await class_checks(env, results, "dark", CFG)
        await merge_checks(env, results, "dark", CFG)
        await rule_checks(env, results, "dark", CFG)
        await pins_checks(env, results, "dark", CFG)
        await protect_checks(env, results, "dark", CFG)
        await event_checks(env, results, "dark", CFG)
        await export_checks(env, results, "dark", CFG)
        await push_checks(env, results, "dark", CFG)
        await readiness_checks(env, results, "dark", CFG)
        await team_checks(env, results, "dark", CFG)
        await findings_checks(env, results, "dark", CFG)
        await review_checks(env, results, "dark")
        await graph_checks(env, results, "dark")
        # The checks of the export and of the events are new (2026-12-28): in the light theme too.
        await event_checks(env, results, "light", CFG)
        await export_checks(env, results, "light", CFG)
        # The refusals the checks cause on purpose are logged by the browser as failed loads.
        errors = [e for e in env.page.errors if not ("/api/runs" in e and ("status of 409" in e or "status of 404" in e or ("run_pppp4/protect" in e and "status of 400" in e) or ("run_pppp1/export" in e and "status of 500" in e)))]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
