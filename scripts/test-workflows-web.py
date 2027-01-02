#!/usr/bin/env python3
"""Workflows (workflows.md section 12; W6): Settings -> Workflows (the list, the detail, Duplicate, the step form with the daemon's sentence
under the step it names, Delete with a confirm, the Schedule card) and the Tasks page showing a scheduled workflow, in headless Chrome
against the mocked API.

The mock and the page driver are picker_web_lib.py; this suite adds the routes of the definitions and of the schedules to it (its `ROUTES`
hook), with state: a write changes what the next read answers. Dark at 1200x820 (layout and colour in both themes), and 700x500; screenshots go to
/tmp/kagent-v003-workflows-shots/. Run from the repo root with KAGENT_DIST set to a build of web/ (`npx vite build --outDir <dir>`).
Nothing real is touched: the definitions, the tasks and the daemon are the mock's."""
import tempfile
import asyncio, copy, json, sys
import picker_web_lib as lib
from picker_web_lib import Env, calls, report
from picker_page_web_lib import dd_set
from workflows_checks_web import checks_checks
from workflows_budget_web import budget_checks
from workflows_push_web import push_card_checks
from workflows_readiness_web import readiness_card_checks
from workflows_score_web import score_checks
from workflows_triggers_web import fresh_triggers, trigger_checks, trigger_route

HASH = "&view=settings&section=workflows"
PUBLISH = "&view=settings&section=workflow-publish"
SCORE = "&view=settings&section=workflow-scorecard"
NOW = "2026-11-30T10:00:00Z"
W = lambda profile, kind="subagent": {"kind": kind, "profile": profile}
STEP = lambda id, role, **kw: {"id": id, "role": role, "worker": None, "model": None, "gate": None, "for_each": None, "parallel": None, "on_changes": None, "do": None, "output": None, "isolation": None, **kw}


def definition(name, description, full=True):
    steps = [STEP("plan", "planner", worker=W("planner"), gate="owner", output="plan")] if full else []
    steps += [STEP("build", "implementer", worker=W("implementer"), for_each="task", parallel=2),
              STEP("review", "reviewer", worker=W("reviewer"), for_each="task", on_changes={"back_to": "build", "max_rounds": 3, "then": "owner"}),
              STEP("wrap", "orchestrator", do="summary")]
    return {"name": name, "description": description, "steps": steps}


WORKERS = {"subagent": ["general", "explore", "planner", "implementer", "reviewer"], "coder": [{"name": "claude-plan", "mode": "plan"}, {"name": "claude-edit", "mode": "edit"}]}
S = {}


def fresh():
    S.clear()
    fresh_triggers()
    S.update({"defs": {"plan-implement-review": (definition("plan-implement-review", "A strong model plans, a worker implements each task, another reviews."), True),
                       "implement-review": (definition("implement-review", "No planner: the job is the one task.", False), True),
                       "nightly-check": (definition("nightly-check", "My nightly dependency check."), False)},
              "invalid": [{"file": "broken.yaml", "reason": "steps[0].worker.profile: no profile 'ghost'"}],
              "schedules": {}, "fail": None})
    S["tasks"] = [{"id": "task_note", "title": "Water the plants", "what": "Water them", "kind": "remind", "schedule": {"type": "cron", "expr": "0 8 * * *"}, "deliver": ["desktop"], "onApproval": "deny", "session": "new", "timeoutMin": 30, "enabled": True,
                   "createdAt": NOW, "nextRun": "2026-12-01T08:00:00Z", "lastRun": None, "lastStatus": None, "lastResult": None, "lastSession": None, "sessionId": None, "runs": [], "done": False, "scheduleText": "cron 0 8 * * *",
                   "policy": {"missed": "catch_up_one", "overlap": "skip", "cooldownSec": 1800, "cooldownFrom": "finish", "failedCounts": False},
                   "decisions": [{"at": "2026-11-30T08:00:10Z", "slot": "2026-11-30T08:00:00Z", "decision": "cooldown", "reason": "less than 30 min since the last run finished"}]}]
    S["schedules"]["nightly-check"] = {"id": "task_wf_nightly-check", "enabled": True, "scheduleText": "weekdays at 02:00", "goal": "Check the dependencies and report.", "project": "/home/me/code/kagent", "nextRun": "2026-12-01T02:00:00Z", "problem": None,
                                       "decisions": [{"at": "2026-11-29T02:00:10Z", "slot": "2026-11-29T02:00:00Z", "decision": "overlap", "reason": "run_99999999 of this schedule is still going (working)", "run": "run_99999999"}],
                                       "runs": [{"at": "2026-11-30T02:00:00Z", "status": "ok", "result": "started run_ab12cd34", "runId": "run_ab12cd34", "runState": "working"},
                                                {"at": "2026-11-29T02:00:00Z", "status": "ok", "result": "skipped: run_99999999 of this schedule is still going (working)", "runId": None, "runState": None}]}


def rows():
    return [{"name": n, "description": d["description"], "shipped": sh, "steps": d["steps"], "checks": d.get("checks", []), "budget": d.get("budget", {}), "schedule": S["schedules"].get(n)} for n, (d, sh) in S["defs"].items()]


def err(status, code, message):
    return status, {"error": {"code": code, "message": message}}


def task_row():
    s = S["schedules"].get("nightly-check")
    if not s:
        return []
    return [{"id": s["id"], "title": "Workflow: nightly-check", "what": s["goal"], "kind": "workflow", "schedule": {"type": "cron", "expr": "0 2 * * 1-5"}, "deliver": ["desktop"], "onApproval": "deny", "session": "new", "timeoutMin": 10, "enabled": s["enabled"],
             "createdAt": NOW, "nextRun": s["nextRun"], "lastRun": NOW, "lastStatus": "ok", "lastResult": "started run_ab12cd34", "lastSession": None, "sessionId": None, "runs": [], "done": False, "scheduleText": s["scheduleText"],
             "workflow": {"name": "nightly-check", "project": s["project"]}}]


def route(method, path, body):
    if (answer := trigger_route(method, path, body)) is not None:
        return answer
    body = body or {}
    if path == "/api/workflows" and method == "GET":
        return 200, {"workflows": rows(), "invalid": S["invalid"], "workers": WORKERS}
    if path == "/api/workflows" and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body)}")
        d = body["definition"]
        if S["fail"]:
            return err(400, "invalid_input", S["fail"])
        if d["name"] in S["defs"]:
            return err(409, "conflict", f"a workflow named '{d['name']}' exists already")
        S["defs"][d["name"]] = (d, False)
        return 201, {"name": d["name"]}
    if path.startswith("/api/workflows/"):
        rest = path[len("/api/workflows/"):].split("/")
        name = rest[0]
        if len(rest) == 1 and method == "PUT":
            lib.CALLS.append(f"PUT {path} {json.dumps(body)}")
            if S["defs"][name][1]:
                return err(409, "conflict", "shipped workflows are read-only: duplicate it to change it")
            if S["fail"]:
                return err(400, "invalid_input", S["fail"])
            S["defs"][name] = (body["definition"], False)
            return 200, {"name": name}
        if len(rest) == 1 and method == "DELETE":
            lib.CALLS.append(f"DELETE {path}")
            S["defs"].pop(name, None)
            S["schedules"].pop(name, None)
            S["invalid"] = [i for i in S["invalid"] if i["file"] != f"{name}.yaml"]
            return 200, {}
        if rest[1:] == ["duplicate"] and method == "POST":
            lib.CALLS.append(f"POST {path} {json.dumps(body)}")
            copy_name = f"{name}-copy"
            d = copy.deepcopy(S["defs"][name][0])
            d["name"] = copy_name
            S["defs"][copy_name] = (d, False)
            return 201, {"name": copy_name}
        if rest[1:] == ["schedule"] and method == "PUT":
            lib.CALLS.append(f"PUT {path} {json.dumps(body)}")
            if not body["schedule"].strip():
                return err(400, "invalid_input", "schedule: say when")
            S["schedules"][name] = {"id": f"task_wf_{name}", "enabled": body.get("enabled", True), "scheduleText": body["schedule"], "goal": body["goal"], "project": body["project"], "nextRun": "2026-12-01T08:30:00Z", "problem": None, "runs": [],
                                    # a save keeps the log, as the daemon does
                                    "decisions": S["schedules"].get(name, {}).get("decisions", []), "policy": body.get("policy")}
            return 200, {"schedule": S["schedules"][name]}
        if rest[1:] == ["schedule"] and method == "DELETE":
            lib.CALLS.append(f"DELETE {path}")
            S["schedules"].pop(name, None)
            return 200, {}
    if path == "/api/tasks" and method == "GET":
        return 200, {"tasks": task_row() + S["tasks"]}
    if path.startswith("/api/tasks/preview") and method == "GET":
        return 200, {"schedule": {"type": "cron", "expr": "0 9 * * *"}, "scheduleText": "daily at 09:00", "nextRun": "2026-12-01T09:00:00Z"}
    if path == "/api/tasks" and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body)}")
        return 201, {"tasks": task_row() + S["tasks"]}
    if path == "/api/tasks/task_note" and method == "PUT":
        lib.CALLS.append(f"PUT {path} {json.dumps(body)}")
        return 200, {"tasks": task_row() + S["tasks"]}
    if path.startswith("/api/tasks/task_wf_") and method == "PUT":
        lib.CALLS.append(f"PUT {path} {json.dumps(body)}")
        S["schedules"]["nightly-check"]["enabled"] = body["enabled"]
        return 200, {"tasks": task_row()}
    return None


lib.ROUTES.append(route)

SET = "(sel, v) => { const i = document.querySelector(sel); const proto = i.tagName === 'TEXTAREA' ? HTMLTextAreaElement : i.tagName === 'SELECT' ? HTMLSelectElement : HTMLInputElement; Object.getOwnPropertyDescriptor(proto.prototype, 'value').set.call(i, v); i.dispatchEvent(new Event(i.tagName === 'SELECT' ? 'change' : 'input', {bubbles: true})); }"
BTN = lambda text: f"[...document.querySelectorAll('button')].find(b => b.textContent.trim() === {json.dumps(text)})"


async def put(page, sel, value):
    await page.js(f"({SET})({json.dumps(sel)}, {json.dumps(value)})")


async def click(page, text):
    await page.js(f"{BTN(text)}.click()")
    await asyncio.sleep(0.25)


async def pick(page, name):
    await page.js(f"[...document.querySelectorAll('.pv-nav-item')].find(b => b.querySelector('.sb-name').firstChild.textContent === {json.dumps(name)}).click()")
    await asyncio.sleep(0.2)


async def settings_checks(env, results, theme):
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    fresh()
    await env.open(theme, hash=HASH)
    await page.until("document.querySelectorAll('.pv-nav-item').length >= 4", "the list")
    names = await page.js("[...document.querySelectorAll('.pv-nav-item .sb-name')].map(e => e.textContent.replace(/(Shipped|Yours|not valid)/, ' $1').trim())")
    results[f"{t}: the list has the shipped and the own workflows, with a badge, and the file that is not valid"] = names == ["plan-implement-review Shipped", "implement-review Shipped", "nightly-check Yours", "broken.yaml not valid"]
    results[f"{t}: a banner says that a file will never run"] = "will never run" in await page.js("document.querySelector('[data-error=invalid-files]').textContent")
    results[f"{t}: a scheduled workflow has a dot in the list"] = await page.js("document.querySelectorAll('.pv-nav-item .wf-dot').length") == 1
    # a shipped one: steps, Duplicate, no Edit and no Delete
    await pick(page, "plan-implement-review")
    steps = await page.js("[...document.querySelectorAll('.wf-table tbody tr')].map(r => r.dataset.step)")
    results[f"{t}: the detail shows the steps"] = steps == ["plan", "build", "review", "wrap"]
    buttons = await page.js("[...document.querySelectorAll('.sb-detail > .row button')].map(b => b.textContent.trim())")
    results[f"{t}: a shipped workflow can be duplicated and not edited or deleted"] = buttons == ["Open in Flows", "Duplicate"]
    results[f"{t}: a shipped workflow still has a Schedule card"] = await page.js("!!document.querySelector('form[aria-label=\"Schedule of plan-implement-review\"]')")
    await page.shot(f"detail-{theme}")
    # Duplicate opens the copy in the form
    await click(page, "Duplicate")
    await page.until("!!document.querySelector('form[aria-label=\"Edit plan-implement-review-copy\"]')", "the copy in the form")
    results[f"{t}: Duplicate posts it and opens the copy in the form, its name fixed"] = "POST /api/workflows/plan-implement-review/duplicate {}" in calls() and await page.js("document.querySelector('input[aria-label=\"Workflow name\"]').readOnly")
    ids = await page.js("[...document.querySelectorAll('.wf-step')].map(e => e.dataset.role)")
    results[f"{t}: the form has a card per step, in order"] = ids == ["planner", "implementer", "reviewer", "orchestrator"]
    results[f"{t}: the order of the roles is fixed, so the move buttons are off and say why"] = await page.js("[...document.querySelectorAll('.wf-step-actions button')].filter(b => b.textContent === 'Up' || b.textContent === 'Down').every(b => b.disabled && b.title.includes('fixed order'))")
    results[f"{t}: a reviewer has the rounds limit, and the planner the approval switch"] = await page.js("document.querySelector('input[aria-label=\"Review rounds\"]').value") == "3" and await page.js("document.querySelector('input[aria-label=\"You approve the plan\"]').checked")
    await page.shot(f"form-{theme}")
    # the daemon's sentence appears under the step it names
    S["fail"] = "steps[1].parallel: 1 to 8, not 12"
    await put(page, "input[aria-label=\"Step 2 workers at once\"]", "12")
    await click(page, "Save")
    await page.until("!!document.querySelector('.wf-step[data-role=implementer] [data-error]')", "the sentence")
    results[f"{t}: what the daemon refuses is shown under the step it names"] = "1 to 8, not 12" in await page.js("document.querySelector('.wf-step[data-role=implementer] [data-error]').textContent") and not await page.js("!!document.querySelector('[data-error=form]')")
    S["fail"] = "name: something that names no step"
    await click(page, "Save")
    await page.until("!!document.querySelector('[data-error=form]')", "the sentence above the form")
    results[f"{t}: a sentence that names no step is shown above the form"] = "names no step" in await page.js("document.querySelector('[data-error=form]').textContent")
    S["fail"] = None
    # remove and add a step, a worker that is a coding agent
    await page.click_when("button[aria-label=\"Remove step 1\"]", "button[aria-label=\"Remove step 1\"]")
    await asyncio.sleep(0.2)
    results[f"{t}: Remove drops a step and Add offers the role that is free"] = await page.js("[...document.querySelectorAll('.wf-step')].map(e => e.dataset.role)") == ["implementer", "reviewer", "orchestrator"] and await page.js(f"!!{BTN('Add planner step')}")
    await click(page, "Add planner step")
    results[f"{t}: a new step goes where its role belongs"] = await page.js("[...document.querySelectorAll('.wf-step')].map(e => e.dataset.role)") == ["planner", "implementer", "reviewer", "orchestrator"]
    await lib.dd_set(page, "button[aria-label=\"Step 2 worker\"]", "coder:claude-edit")
    results[f"{t}: a coding agent's step takes its tool's own model name, empty for the profile's"] = await page.js("(() => { const i = document.querySelector('.wf-step[data-role=implementer] input[list]'); return !!i && i.value === '' && [...i.list.options].map(o => o.value).includes('opus'); })()")
    await lib.dd_set(page, "button[aria-label=\"Step 2 worker\"]", "subagent:implementer")
    switch = "input[aria-label=\"Each task works in its own git worktree\"]"
    results[f"{t}: the implementer step has the switch for a git worktree per task, off by default, with what it needs"] = await page.js(f"document.querySelector('{switch}').checked") is False and "git repository with a commit" in await page.js("document.querySelector('.wf-step[data-role=implementer]').textContent") and "worktrees are not built" not in await page.js("document.body.textContent")
    await page.js(f"document.querySelector('{switch}').click()")
    protect = "textarea[aria-label=\"Step 2 protected paths\"]"
    await put(page, protect, "scripts/gate.sh\n\n tests/** \n")
    results[f"{t}: the implementer step alone has the field for protected paths, and it keeps the lines as they are typed"] = await page.js(f"document.querySelector('{protect}').value") == "scripts/gate.sh\n\n tests/** \n" and await page.js("document.querySelectorAll('.wf-step textarea').length") == 1
    await put(page, "input[aria-label=\"Review rounds\"]", "4")
    await put(page, "input[aria-label=\"Workflow description\"]", "My copy")
    await click(page, "Save")
    await page.until("!!document.querySelector('.sb-detail[data-workflow=\"plan-implement-review-copy\"]')", "the saved detail")
    put_call = next((c for c in reversed(calls()) if c.startswith("PUT /api/workflows/plan-implement-review-copy ")), "")
    sent = json.loads(put_call.split(" ", 2)[2])["definition"] if put_call else {}
    results[f"{t}: Save puts the whole definition (description, steps, rounds, the new planner step)"] = sent.get("description") == "My copy" and [s["role"] for s in sent.get("steps", [])] == ["planner", "implementer", "reviewer", "orchestrator"] and sent["steps"][2]["on_changes"]["max_rounds"] == 4 and sent["steps"][1]["isolation"] == "worktree"
    results[f"{t}: the protected paths are saved, one per line, without blank lines"] = bool(sent) and sent["steps"][1].get("protect") == ["scripts/gate.sh", "tests/**"]
    results[f"{t}: after Save the detail shows the copy as Yours"] = await page.js("document.querySelector('.sb-detail .ui-badge').textContent") == "Yours"
    # a new workflow
    await click(page, "New workflow")
    await page.until("!!document.querySelector('form[aria-label=\"New workflow\"]')", "the new form")
    await put(page, "input[aria-label=\"Workflow name\"]", "Bad Name")
    await click(page, "Save")
    results[f"{t}: a name that is not a file name is refused in the form, nothing is sent"] = "Lower case letters" in await page.js("document.querySelector('form').textContent") and not any(c.startswith("POST /api/workflows {") for c in calls())
    await put(page, "input[aria-label=\"Workflow name\"]", "fresh-one")
    await put(page, "input[aria-label=\"Workflow description\"]", "A new one")
    await click(page, "Save")
    await page.until("!!document.querySelector('.sb-detail[data-workflow=\"fresh-one\"]')", "the new workflow")
    results[f"{t}: a new workflow is posted"] = any(c.startswith("POST /api/workflows {") and '"fresh-one"' in c for c in calls())
    # delete with a confirm
    await click(page, "Delete")
    await page.until("!!document.querySelector('.ui-confirm')", "the confirm")
    results[f"{t}: Delete asks first, and Cancel keeps the file"] = "DELETE /api/workflows/fresh-one" not in calls()
    await click(page, "Cancel")
    await page.until("!document.querySelector('.ui-confirm')", "the confirm closed")
    await click(page, "Delete")
    await page.click_when(".ui-confirm .danger", ".ui-confirm .danger")
    await page.until("!document.querySelector('.pv-nav-item[aria-current=page] .sb-name') || !document.querySelector('.pv-nav-item[aria-current=page] .sb-name').textContent.includes('fresh-one')", "deleted")
    results[f"{t}: a confirmed Delete removes the file"] = "DELETE /api/workflows/fresh-one" in calls()
    # the file that is not valid
    await pick(page, "broken.yaml")
    results[f"{t}: a file that is not valid shows its reason and can be deleted"] = "no profile 'ghost'" in await page.js("document.querySelector('[data-broken]').textContent") and await page.js(f"!!{BTN('Delete file')}")


async def schedule_checks(env, results, theme):
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    fresh()
    await env.open(theme, hash=HASH)
    await page.until("document.querySelectorAll('.pv-nav-item').length >= 4", "the list")
    await pick(page, "nightly-check")
    await page.until("!!document.querySelector('.wf-runs')", "the runs")
    runs = await page.js("[...document.querySelectorAll('.wf-runs li')].map(l => l.textContent)")
    results[f"{t}: the schedule shows its last runs with the state of each"] = len(runs) == 2 and "run_ab12cd34 (working)" in runs[0] and "skipped" in runs[1]
    results[f"{t}: a run is a link to the Runs view"] = await page.js("document.querySelector('.wf-runs button.link').textContent.startsWith('Open run_ab12cd34')")
    await page.shot(f"schedule-{theme}")
    # switch off goes through the tasks route
    await page.click_when(".wf-schedule-switch input", ".wf-schedule-switch input")
    await asyncio.sleep(0.4)
    results[f"{t}: the switch is the task's switch"] = "PUT /api/tasks/task_wf_nightly-check {\"enabled\": false}" in calls()
    # change the schedule
    await put(page, "input[aria-label=\"Schedule\"]", "weekdays 08:30")
    await put(page, "textarea[aria-label=\"Goal\"]", "Review what changed overnight.")
    await click(page, "Save schedule")
    await asyncio.sleep(0.3)
    sent = next((json.loads(c.split(" ", 2)[2]) for c in reversed(calls()) if c.startswith("PUT /api/workflows/nightly-check/schedule ")), {})
    results[f"{t}: Save schedule puts when, goal, folder and the switch"] = sent.get("schedule") == "weekdays 08:30" and sent.get("goal") == "Review what changed overnight." and sent.get("project") == "/home/me/code/kagent"
    decided = await page.js("document.querySelector('[aria-label=\"Times that did not run\"]').textContent")
    results[f"{t}: the card lists the times that did not run, with the run"] = "overlap" in decided and "still going" in decided and "Open run_99999999" in decided
    await dd_set(page, "button[aria-label=\"If a time is missed\"]", "catch_up_one")
    await put(page, "input[aria-label=\"Minutes to wait after the last run\"]", "15")
    await click(page, "Save schedule")
    await asyncio.sleep(0.3)
    sent = next((json.loads(c.split(" ", 2)[2]) for c in reversed(calls()) if c.startswith("PUT /api/workflows/nightly-check/schedule ")), {})
    results[f"{t}: Save schedule puts the policy too"] = sent.get("policy") == {"missed": "catch_up_one", "overlap": "skip", "cooldownSec": 900, "cooldownFrom": "start", "failedCounts": True}
    # a schedule on a definition without one: made
    await pick(page, "implement-review")
    await asyncio.sleep(0.2)
    results[f"{t}: without a schedule the button says Make schedule and needs all three fields"] = await page.js("(() => { const b = [...document.querySelectorAll('.wf-schedule button')].find(x => x.textContent === 'Make schedule'); return !!b && b.disabled; })()")
    await put(page, "input[aria-label=\"Schedule\"]", "every monday 09:00")
    await put(page, "textarea[aria-label=\"Goal\"]", "Weekly review.")
    await put(page, "input[aria-label=\"Project folder\"]", "/home/me/code/kagent")
    await click(page, "Make schedule")
    await page.until("!!document.querySelector('.pv-nav-item .wf-dot')", "the dot")
    results[f"{t}: a schedule is made for a shipped workflow"] = any(c.startswith("PUT /api/workflows/implement-review/schedule ") for c in calls())
    # remove with a confirm
    await click(page, "Remove schedule")
    await page.click_when(".wf-confirm .danger", ".wf-confirm .danger")
    await asyncio.sleep(0.4)
    results[f"{t}: Remove schedule asks first and then deletes it"] = "DELETE /api/workflows/implement-review/schedule" in calls()
    # a schedule that does not run says why
    S["schedules"]["nightly-check"]["problem"] = "the workflow 'nightly-check' is not usable: it was deleted"
    await env.open(theme, hash=HASH)
    await page.until("document.querySelectorAll('.pv-nav-item').length >= 4", "the list again")
    await pick(page, "nightly-check")
    await page.until("!!document.querySelector('[data-error=problem]')", "the problem")
    results[f"{t}: a schedule whose workflow is gone says why it does not run"] = "it was deleted" in await page.js("document.querySelector('[data-error=problem]').textContent")


async def narrow_checks(env, results, theme):
    page = env.page
    t = f"700x500 {theme}"
    await env.size(700, 500)
    fresh()
    await env.open(theme, hash=HASH)
    await page.until("document.querySelectorAll('.pv-nav-item').length >= 4", "the list at 700x500")
    await lib.in_themes(page, results, f"{t}: the list does not scroll the page sideways", "document.documentElement.scrollWidth <= innerWidth")
    await pick(page, "nightly-check")
    await click(page, "Edit")
    await page.until("!!document.querySelector('.wf-step')", "the form at 700x500")
    await lib.in_themes(page, results, f"{t}: the form does not scroll the page sideways", "document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"narrow-form-{theme}")
    await click(page, "Cancel")
    await asyncio.sleep(0.2)
    await lib.in_themes(page, results, f"{t}: the detail with the schedule fits", "document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"narrow-detail-{theme}")


async def tasks_checks(env, results, theme):
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    fresh()
    await env.open(theme, hash="&view=tasks")
    await page.until("!!document.querySelector('.task[data-task=\"task_wf_nightly-check\"]')", "the task")
    await page.click_when(".task[data-task=\"task_wf_nightly-check\"] .task-main", ".task[data-task=\"task_wf_nightly-check\"] .task-main")
    await asyncio.sleep(0.2)
    results[f"{t}: the Tasks page shows the scheduled workflow, marked, with its switch"] = "Workflow" in await page.js("document.querySelector('.task .task-kind').textContent") and await page.js(f"!!{BTN('Pause')}")
    detail = await page.js("document.querySelector('.task-detail').textContent")
    results[f"{t}: it says it starts a run with no model and where it is changed"] = "Settings -> Workflows" in detail and "no model turn" in detail
    results[f"{t}: it has no Mark done, and has Open Workflows"] = await page.js(f"!{BTN('Mark done')} && !!{BTN('Open Workflows')}")
    await page.js(f"{BTN('Pause')}.click()")
    await asyncio.sleep(0.3)
    results[f"{t}: Pause is the task's switch"] = "PUT /api/tasks/task_wf_nightly-check {\"enabled\": false}" in calls()
    await page.shot(f"tasks-{theme}")
    results[f"{t}: the task form has no policy rows without a schedule"] = await page.js("!document.querySelector('.task-form .schedule-policy')")
    await put(page, "input[aria-label=\"When\"]", "daily 09:00")
    await put(page, "input[aria-label=\"What\"]", "Stretch")
    await dd_set(page, "button[aria-label=\"If the last run still goes\"]", "queue_one")
    await click(page, "Add task")
    added = next((json.loads(c.split(" ", 2)[2]) for c in reversed(calls()) if c.startswith("POST /api/tasks ")), {})
    results[f"{t}: a task with a schedule is added with its policy"] = added.get("policy", {}).get("overlap") == "queue_one"
    await page.click_when(".task[data-task=\"task_note\"] .task-main", ".task[data-task=\"task_note\"] .task-main")
    await asyncio.sleep(0.2)
    decided = await page.js("document.querySelector('.task-detail [aria-label=\"Times that did not run\"]').textContent")
    results[f"{t}: the row lists why a time did not run"] = "cooldown" in decided and "less than 30 min" in decided
    await page.js("document.querySelector('.schedule-policy-editor summary').click()")
    await click(page, "Save policy")
    results[f"{t}: Save policy puts the task's policy"] = any(c.startswith("PUT /api/tasks/task_note ") and "catch_up_one" in c for c in calls())
    # one row is open at a time: back to the workflow's
    await page.click_when(".task[data-task=\"task_wf_nightly-check\"] .task-main", ".task[data-task=\"task_wf_nightly-check\"] .task-main")
    await page.until(f"!!{BTN('Open Workflows')}", "the workflow's row again")
    await page.js(f"{BTN('Open Workflows')}.click()")
    await page.until("!!document.querySelector('.settings[data-section=workflows]')", "the Workflows page")
    results[f"{t}: Open Workflows opens the page"] = True


async def main():
    results = {}
    async with Env("kagent-workflows", tempfile.gettempdir() + "/kagent-v003-workflows-shots", settle=True) as env:
        # Once, in the dark theme: what depends on the theme is measured in both by lib.in_themes and lib.measured (factory.md section 11.6).
        await settings_checks(env, results, "dark")
        await schedule_checks(env, results, "dark")
        await narrow_checks(env, results, "dark")
        await tasks_checks(env, results, "dark")
        await checks_checks(env, results, "dark", S, fresh, put, click, pick, HASH)
        await budget_checks(env, results, "dark", S, fresh, put, click, pick, HASH)
        await score_checks(env, results, "dark", S, fresh, put, click, pick, SCORE)
        await push_card_checks(env, results, "dark", S, fresh, put, click, pick, PUBLISH)
        await readiness_card_checks(env, results, "dark", S, fresh, put, click, pick, PUBLISH)
        await trigger_checks(env, results, "dark", S, fresh, put, click, pick, HASH)
        # The checks of the triggers are new (2026-12-28): in the light theme too.
        await trigger_checks(env, results, "light", S, fresh, put, click, pick, HASH)
        # The browser logs the refusals of the daemon that the suite provokes on purpose (status 400 of a Save, and of a refused sandbox
        # folder); nothing else may be logged.
        errors = [e for e in env.page.errors if not ("status of 400" in e and ("/api/workflows/plan-implement-review-copy" in e or "/api/workflows/nightly-check" in e or "/api/checks/sandbox" in e))]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
