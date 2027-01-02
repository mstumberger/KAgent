#!/usr/bin/env python3
"""The Flows section (flow-canvas.md): the menu entry, the Map, the tabs, the picture of a workflow and its side panel, the links to
and from Settings -> Workflows, that nothing can be dragged or wired, and the empty and error states, in headless Chrome against the
mocked API. The pure functions (scripts/flows_unit.mjs, run with node) are counted with them.

The mock and the page driver are picker_web_lib.py; this suite answers the workflows, the triggers and the runs itself (its `ROUTES`
hook). The shipped definitions are scripts/fixtures/flows-shipped-workflows.json; the suite first checks that the test daemon answers
exactly them. Screenshots go to /tmp/kagent-flows-shots/. Run from the repo root with KAGENT_DIST set to a build of web/. Nothing
real is touched."""
import asyncio, json, os, subprocess, sys, tempfile
import picker_web_lib as lib
from picker_web_lib import Env, report

ROOT = os.getcwd()
SHIPPED = json.load(open(f"{ROOT}/scripts/fixtures/flows-shipped-workflows.json"))
SCHEDULE = {"id": "task_wf_nightly", "enabled": True, "scheduleText": "every day at 02:00", "goal": "g", "project": "/home/me/app", "nextRun": None, "problem": None, "runs": []}
MINE = {"name": "nightly", "description": "My nightly check.", "shipped": False, "checks": [], "budget": {}, "schedule": SCHEDULE,
        "steps": [{"id": "review", "role": "reviewer", "worker": {"kind": "subagent", "profile": "reviewer"}, "model": "anthropic::claude-x"},
                  {"id": "wrap", "role": "orchestrator", "do": "summary"}]}
BROKEN = {"name": "lost", "description": "Sends changes back to a step that is not there.", "shipped": False, "checks": [], "budget": {}, "schedule": None,
          "steps": [{"id": "review", "role": "reviewer", "on_changes": {"back_to": "gone", "max_rounds": 2, "then": "owner"}}]}


def trigger(id, workflow, source):
    return {"id": id, "name": id, "enabled": True, "workflow": workflow, "definitionHash": "h", "project": "/home/me/app", "goal": "g", "source": source, "policy": {}, "onApproval": "deny",
            "problem": None, "definitionChanged": False, "changed": None, "workflowProblem": None, "sourceText": "", "lastStart": None, "unstarted": [], "mismatch": None, "queued": None, "poll": None}


TRIGGERS = [trigger("trg_run", "review-only", {"type": "run", "workflows": ["plan-implement-review"], "outcomes": ["done"], "project": None}),
            trigger("trg_pr", "nightly", {"type": "github", "repositories": ["me/app"], "events": ["pr_updated"], "labels": [], "branches": [], "ignoreBots": True, "ignoreDrafts": True, "pollMinutes": 10})]
S = {}


def fresh(**kw):
    S.clear()
    S.update(workflows=SHIPPED + [MINE, BROKEN], invalid=[{"file": "typo.yaml", "reason": "steps[0].worker.profile: no profile 'ghost'"}], triggers=TRIGGERS, runs=[], fail=False, triggers_fail=False)
    S.update(kw)


def route(method, path, body):
    down = {"error": {"code": "unavailable", "message": "the daemon is not reachable"}}
    if path == "/api/workflows" and method == "GET":
        return (503, down) if S["fail"] else (200, {"workflows": S["workflows"], "invalid": S["invalid"], "workers": {"subagent": ["reviewer"], "coder": []}})
    if path == "/api/triggers" and method == "GET":
        return (500, down) if S["triggers_fail"] else (200, {"triggers": S["triggers"], "workflows": [], "permissionMode": "ask", "problem": None})
    if path.startswith("/api/triggers/") and path.endswith("/decisions"):
        return 200, {"decisions": []}
    if path == "/api/runs" and method == "GET":
        return 200, {"runs": S["runs"]}
    return None


NODES = "[...document.querySelectorAll('.flows .react-flow__node')].map((n) => n.dataset.id).sort()"
TABS = "[...document.querySelectorAll('.fl-tabs [role=tab]')].map((t) => t.dataset.tab)"
ACTIVE = "document.querySelector('.fl-tabs [role=tab][aria-selected=true]')?.dataset.tab"
NODE = lambda i: f"document.querySelector('.react-flow__node[data-id=\"{i}\"]')"
TAB = lambda n: f".fl-tabs [role=tab][data-tab=\"{n}\"]"
MAP_NODES = sorted([f"w:{w['name']}" for w in SHIPPED] + ["w:nightly", "w:lost", "sch:nightly", "trg:trg_pr"])


async def flows(env, theme="dark", path="flows/.map", ready=".flows .react-flow__node", **state):
    fresh(**state)
    await env.open(theme, path=path, ready=ready)
    await env.page.settle(1.0)


async def point(page, expr):
    return await page.js(f"(() => {{ const r = ({expr}).getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; }})()")


async def drag(page, x, y, dx, dy):
    await page.send("Input.dispatchMouseEvent", type="mouseMoved", x=x, y=y)
    await page.send("Input.dispatchMouseEvent", type="mousePressed", x=x, y=y, button="left", buttons=1, clickCount=1)
    for i in range(1, 6):
        await page.send("Input.dispatchMouseEvent", type="mouseMoved", x=x + dx * i / 5, y=y + dy * i / 5, button="left", buttons=1)
    await page.send("Input.dispatchMouseEvent", type="mouseReleased", x=x + dx, y=y + dy, button="left", clickCount=1)
    await page.settle(0.5)


async def menu_and_map(env, results):
    page = env.page
    fresh()
    await env.open("dark")
    loaded = "performance.getEntriesByType('resource').some((e) => /\\/assets\\/flows-[^/]*\\.js$/.test(e.name))"
    results["the canvas code is not loaded with the app"] = not await page.js(loaded)
    names = await page.js("[...document.querySelectorAll('.sb-nav-item')].map((b) => b.textContent.trim())")
    results["the menu has Flows under Runs"] = names.index("Flows") == names.index("Runs") + 1
    await page.click_text_when(".sb-nav", "span", "Flows", "the menu entry")
    await page.until("!!document.querySelector('.flows .react-flow__node')", "the Map")
    await page.settle(1.0)
    results["the entry opens the view on the Map, with its own address"] = await page.js("location.pathname") == "/flows/.map" and await page.js(ACTIVE) == ""
    results["the canvas code loads with the view"] = await page.js(loaded)
    results["the Map has the workflows, the schedule and the GitHub trigger"] = await page.js(NODES) == MAP_NODES
    results["the Map has its wires: schedule, GitHub and run trigger"] = await page.js("document.querySelectorAll('.flows .react-flow__edge').length") == 3
    results["the run trigger says its condition"] = "on ok" in await page.js("document.querySelector('.flows .react-flow__edges').textContent")
    results["the Map tab cannot be closed"] = await page.js("!document.querySelector('.fl-tabwrap:first-child .fl-tabx')")
    results["the attribution of the library is shown"] = await page.js("(() => { const a = document.querySelector('.react-flow__attribution a'); return !!a && a.getClientRects().length > 0; })()")
    results["there is a minimap and three buttons: zoom in, zoom out, fit"] = await page.js("!!document.querySelector('.react-flow__minimap') && document.querySelectorAll('.react-flow__controls button').length === 3")
    results["the buttons show their icons"] = await page.js("[...document.querySelectorAll('.react-flow__controls button svg')].every((s) => s.getBoundingClientRect().width >= 8)")
    results["dark: a node takes the panel colour of the theme"] = await page.js("getComputedStyle(document.querySelector('.fl-node .dg-shape')).fill === getComputedStyle(document.querySelector('.fl-canvas .react-flow')).backgroundColor")
    await page.shot("map-dark")


async def read_only(env, results):
    page = env.page
    await flows(env, path="flows/plan-implement-review")
    results["the canvas is in view mode"] = await page.js("document.querySelector('.fl-canvas').dataset.mode") == "view"
    results["no node is draggable or connectable"] = await page.js("!document.querySelector('.react-flow__node.draggable, .react-flow__handle.connectionindicator, .react-flow__handle.connectable, .react-flow__edgeupdater')")
    node = NODE("step:build")
    at = f"{node}.style.transform"
    before = await page.js(at)
    x, y = await point(page, node)
    view = "document.querySelector('.react-flow__viewport').style.transform"
    await drag(page, x, y, 120, 60)
    results["dragging a node does not move it"] = await page.js(at) == before
    handle = await point(page, f"{node}.querySelector('.react-flow__handle-bottom')")
    edges = await page.js("document.querySelectorAll('.react-flow__edge').length")
    await drag(page, *handle, 80, -90)
    results["dragging from a node's end draws no wire"] = await page.js("document.querySelectorAll('.react-flow__edge').length") == edges
    was = await page.js(view)
    await page.js("document.querySelector('.react-flow__controls-zoomin').click()")
    await page.settle(0.8)
    zoomed = await page.js(view)
    await page.js("document.querySelector('.react-flow__controls-fitview').click()")
    await page.settle(0.8)
    results["zoom in and Fit move the view"] = zoomed != was and await page.js(view) != zoomed
    await page.js(f"{node}.click()")
    await page.until("!!document.querySelector('.fl-side [data-field=worker]')", "the step's fields")
    await page.key("Delete", "Delete", 46)
    results["Delete removes nothing"] = await page.js(NODES) == sorted(["start", "step:plan", "gate:plan", "step:build", "step:review", "step:wrap", "end"])
    side = await page.js("document.querySelector('.fl-side').innerText")
    results["the side panel shows the step's fields"] = all(t in side for t in ("Step build", "subagent implementer", "for each", "task", "parallel", "write set", "required"))
    results["the side panel is read-only"] = await page.js("!document.querySelector('.fl-side input, .fl-side select, .fl-side textarea')")
    await page.js(f"{NODE('step:review')}.click()")
    await page.until("document.querySelector('.fl-side').innerText.includes('Step review')", "the review step")
    results["the loop of a step is said in words"] = "back to build, at most 3 rounds, then the owner" in await page.js("document.querySelector('.fl-side').innerText")
    await page.js(f"{NODE('gate:plan')}.click()")
    results["a mark says what it is"] = await page.js("document.querySelector('.fl-side').innerText.includes('waits until you approve')")
    results["there is one back edge, from review to build"] = await page.js("document.querySelectorAll('.fl-edge[data-kind=back]').length") == 1
    results["a node is a named button for a screen reader"] = await page.js(f"{NODE('step:build')}.getAttribute('role') === 'button' && {NODE('step:build')}.getAttribute('aria-label').startsWith('build (implementer), subagent implementer')")
    await page.js(f"{NODE('step:plan')}.focus()")
    await page.key(" ", "Space", 32, text=" ")
    await page.until("document.querySelector('.fl-side').innerText.includes('Step plan')", "the keyboard choice")
    results["the keyboard chooses a node"] = True
    await page.shot("workflow-dark")


async def tabs(env, results):
    page = env.page
    await flows(env)
    await page.js(f"{NODE('w:plan-implement-review')}.dispatchEvent(new MouseEvent('dblclick', {{ bubbles: true }}))")
    await page.until("location.pathname === '/flows/plan-implement-review' && !!document.querySelector('.react-flow__node[data-id=\"step:build\"]')", "the tab of a double click")
    results["a double click on the Map opens the workflow's tab"] = await page.js(TABS) == ["", "plan-implement-review"]
    await page.js("history.back()")
    await page.until("location.pathname === '/flows/.map' && !!document.querySelector('.react-flow__node[data-id=\"w:nightly\"]')", "Back to the Map")
    results["Back returns to the Map and the tab stays"] = await page.js(TABS) == ["", "plan-implement-review"]
    await page.settle(0.8)
    await page.js(f"{NODE('w:nightly')}.focus()")
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("location.pathname === '/flows/nightly'", "the tab of Enter")
    results["Enter on the Map opens the workflow's tab"] = await page.js(TABS) == ["", "plan-implement-review", "nightly"]
    await page.click(".fl-add")
    await page.until("!!document.querySelector('.fl-chooser [data-pick]')", "the chooser")
    picks = await page.js("[...document.querySelectorAll('.fl-chooser [data-pick]')].map((b) => b.dataset.pick)")
    results["the chooser lists the shipped workflows first, then the own ones"] = len(picks) == 9 and picks[-2:] == ["lost", "nightly"]
    await page.key("Escape", "Escape", 27)
    results["Escape closes the chooser"] = await page.js("!document.querySelector('.fl-chooser')")
    await page.click(".fl-add")
    await page.until("!!document.querySelector('.fl-chooser input')", "the chooser again")
    await page.send("Input.insertText", text="review-only")
    await page.until("document.querySelectorAll('.fl-chooser [data-pick]').length === 1", "the filter")
    await page.click(".fl-chooser [data-pick='review-only']")
    await page.until("location.pathname === '/flows/review-only'", "the picked tab")
    results["+ opens the chosen workflow as a tab"] = await page.js(TABS) == ["", "plan-implement-review", "nightly", "review-only"]
    await page.js("""(() => { const at = (n) => document.querySelector(`.fl-tabwrap[data-name="${n}"]`); const data = new DataTransfer();
      const fire = (el, type) => el.dispatchEvent(new DragEvent(type, { bubbles: true, cancelable: true, dataTransfer: data }));
      fire(at('review-only'), 'dragstart'); fire(at('plan-implement-review'), 'dragover'); fire(at('plan-implement-review'), 'drop'); fire(at('review-only'), 'dragend'); })()""")
    order = ["", "review-only", "plan-implement-review", "nightly"]
    await page.until(f"JSON.stringify({TABS}) === {json.dumps(json.dumps(order, separators=(',', ':')))}", "the new order")
    results["a tab is moved by dragging it"] = True
    await page.send("Page.reload")
    await page.until(f"!!document.querySelector('.flows .react-flow__node') && {TABS}.length === 4", "after the reload")
    results["a reload keeps the tabs, their order and the active one"] = await page.js(TABS) == order and await page.js(ACTIVE) == "review-only"
    await page.click(".sb-nav-item:nth-of-type(1)")
    await page.click_text_when(".sb-nav", "span", "Flows", "the menu entry")
    await page.until("location.pathname === '/flows/review-only'", "the tab left open")
    results["the menu comes back to the tab left open"] = await page.js(ACTIVE) == "review-only"
    await page.click(".fl-tabwrap[data-name='review-only'] .fl-tabx")
    await page.until("location.pathname === '/flows/.map'", "after the close")
    results["closing the active tab shows its left neighbour"] = await page.js(TABS) == ["", "plan-implement-review", "nightly"] and await page.js(ACTIVE) == ""
    await page.js(f"document.querySelector('{TAB('')}').focus()")
    await page.key("ArrowRight", "ArrowRight", 39)
    results["the arrow keys move between the tabs"] = await page.js(ACTIVE) == "plan-implement-review"


async def links(env, results):
    page = env.page
    await flows(env, path="flows/review-only")
    results["a link opens its tab"] = await page.js(ACTIVE) == "review-only" and await page.js(TABS) == ["", "review-only"]
    await page.click_text_when(".fl-side", "button", "Edit in Settings", "the link")
    await page.until("location.pathname === '/settings/workflows/review-only' && !!document.querySelector('[data-workflow]')", "the form")
    results["Edit in Settings opens that workflow"] = await page.js("document.querySelector('[data-workflow]').dataset.workflow") == "review-only"
    await page.click_text_when("[data-workflow]", "button", "Open in Flows", "the other link")
    await page.until("location.pathname === '/flows/review-only' && !!document.querySelector('.flows .react-flow__node')", "back in Flows")
    results["Settings -> Workflows opens a workflow in Flows"] = True


async def running_and_gone(env, results):
    page = env.page
    live = {"id": "run_1", "title": "t", "workflow": "review-only", "project": "/home/me/app", "state": "working", "reason": "", "done": 0, "total": 1, "needsOwner": False, "ticket": None, "createdAt": "2026-11-30T10:00:00Z", "updatedAt": "2026-11-30T10:00:00Z"}
    await flows(env, path="flows/review-only", runs=[live])
    await page.until("!!document.querySelector('.fl-tabs [data-tab=review-only] .fl-running')", "the running mark")
    results["a tab with a live run shows a running mark"] = "running" in await page.js(f"document.querySelector('{TAB('review-only')}').textContent")
    S["runs"] = [dict(live, state="done")]
    await page.js("window.__emit({ type: 'runUpdated', runId: 'run_1', project: '/home/me/app', state: 'done', done: 1, total: 1 })")
    await page.until("!document.querySelector('.fl-running')", "the mark gone")
    results["the mark goes when the run is over"] = True
    await flows(env, path="flows/nope")
    await page.until("location.pathname === '/flows/.map'", "the Map in place of a gone workflow")
    results["a workflow that is gone closes its tab with a note"] = "nope no longer exists" in await page.js("document.querySelector('.flows').innerText") and await page.js(TABS) == [""]
    await flows(env, path="flows/nightly")
    S["workflows"] = SHIPPED
    await page.send("Page.reload")
    await page.until("location.pathname === '/flows/.map' && !!document.querySelector('.react-flow__node')", "the deleted tab closed")
    results["a deleted workflow's kept tab closes itself"] = await page.js(TABS) == [""] and "nightly no longer exists" in await page.js("document.querySelector('.flows').innerText")


async def states(env, results):
    page = env.page
    await flows(env, workflows=SHIPPED, triggers=[])
    results["no own workflows: the Map says so"] = await page.js("document.querySelector('.flows').innerText.includes('You have no workflows of your own yet')") and await page.js("document.querySelectorAll('.react-flow__node').length") == 7
    await flows(env, triggers_fail=True)
    results["triggers that cannot be read leave the Map, and say why"] = await page.js("document.querySelector('.flows').innerText.includes('The triggers could not be read: the daemon is not reachable')")
    await flows(env, ready=".fl-state button", fail=True)
    results["the daemon unreachable: the reason, no canvas"] = await page.js("document.querySelector('.fl-state').innerText.includes('the daemon is not reachable') && !document.querySelector('.fl-canvas')")
    S["fail"] = False
    await page.click(".fl-state button")
    await page.until("!!document.querySelector('.flows .react-flow__node')", "Try again")
    results["Try again reads it"] = True
    await flows(env, path="flows/lost", ready=".fl-state")
    results["a definition that cannot be drawn says why"] = await page.js("document.querySelector('.fl-state').innerText.includes(\"Step 'review' sends changes back to 'gone'\") && !document.querySelector('.fl-canvas')")
    await flows(env, path="flows/typo", ready=".fl-state")
    results["a file the daemon does not use says the daemon's reason"] = await page.js("document.querySelector('.fl-state').innerText.includes(\"no profile 'ghost'\")")


async def light_and_narrow(env, results):
    page = env.page
    await flows(env, theme="light")
    results["light: a node takes the panel colour of the theme"] = await page.js("document.documentElement.dataset.theme === 'light' && getComputedStyle(document.querySelector('.fl-node .dg-shape')).fill === getComputedStyle(document.querySelector('.fl-canvas .react-flow')).backgroundColor")
    await page.shot("map-light")
    await env.size(700, 500)
    await flows(env, theme="light", path="flows/plan-implement-review")
    results["700x500: nothing makes the window scroll sideways and the canvas has a size"] = await page.js("document.documentElement.scrollWidth <= 700 && document.querySelector('.fl-canvas').clientHeight > 100 && document.querySelector('.fl-canvas').clientWidth > 300")
    await page.shot("workflow-700")


async def main():
    results = {}
    unit = subprocess.run(["node", os.path.join(ROOT, "scripts", "flows_unit.mjs")], capture_output=True, text=True, timeout=60)
    for line in unit.stdout.splitlines():
        if line.startswith(("PASS ", "FAIL ")):
            results[line[5:]] = line.startswith("PASS ")
    results["the unit checks ran"] = unit.returncode == 0 and len(results) > 30
    if unit.returncode:
        print(unit.stdout[-3000:], unit.stderr[-3000:])
    lib.ROUTES.append(route)
    async with Env("kagent-flows", tempfile.gettempdir() + "/kagent-flows-shots", settle=True) as env:
        if not lib.STUB["on"]:
            status, data, _ = lib.daemon("GET", "/api/workflows")
            results["the fixture is what the daemon answers for the shipped workflows"] = status == 200 and json.loads(data)["workflows"] == SHIPPED
        await menu_and_map(env, results)
        await read_only(env, results)
        await tabs(env, results)
        await links(env, results)
        await running_and_gone(env, results)
        await states(env, results)
        await light_and_narrow(env, results)
        # The browser logs the refusals the suite provokes (the unreachable daemon, the triggers that fail).
        errors = [e for e in env.page.errors if not ("status of 503" in e and "/api/workflows" in e) and not ("status of 500" in e and "/api/triggers" in e)]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
