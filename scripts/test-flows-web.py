#!/usr/bin/env python3
"""The Flows section (flow-canvas.md): the menu entry, the Map, the tabs, the canvas of a workflow and its side panel, the links to
and from Settings -> Workflows, what can be moved, wired and saved, the graph flows (a tab, its palette and forms, check, save, run), and
the empty and error states, in headless Chrome against the
mocked API. The pure functions (scripts/flows_unit.mjs, run with node) are counted with them.

The mock and the page driver are picker_web_lib.py; this suite answers the workflows, the triggers and the runs itself (its `ROUTES`
hook). The shipped definitions are scripts/fixtures/flows-shipped-workflows.json; the suite first checks that the test daemon answers
exactly them, and that its node kinds are scripts/fixtures/flows-node-kinds.json. Screenshots go to /tmp/kagent-flows-shots/. Run from the repo root with KAGENT_DIST set to a build of web/. Nothing
real is touched."""
import asyncio, json, os, re, subprocess, sys, tempfile, time
import picker_web_lib as lib
from picker_web_lib import Env, report

ROOT = os.getcwd()
SHIPPED = json.load(open(f"{ROOT}/scripts/fixtures/flows-shipped-workflows.json"))
KINDS = json.load(open(f"{ROOT}/scripts/fixtures/flows-node-kinds.json"))
TOOLS = [{"name": "read_file", "description": "Read a file. <b>not markup</b>", "schema": {"type": "object", "required": ["path"], "properties": {"path": {"type": "string", "description": "The file."}}}}]
IMPLEMENTER = {"kind": "subagent", "profile": "implementer"}
FLOW = {"name": "fix", "description": "Fix and check.", "budget": {"run": {"requests": 400}},
        "nodes": [{"id": "start", "kind": "start"}, {"id": "build", "kind": "worker", "worker": IMPLEMENTER, "prompt": "Fix {{input.goal}}"},
                  {"id": "tests", "kind": "check", "argv": ["./test.sh"], "timeout": 900}, {"id": "done", "kind": "end", "result": "ok"}],
        "edges": [{"from": "start", "to": "build"}, {"from": "build", "to": "tests"}, {"from": "tests", "to": "done"}, {"from": "tests", "to": "build", "on": "failed", "max_rounds": 3}]}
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
    S.update(workflows=SHIPPED + [MINE, BROKEN], invalid=[{"file": "typo.yaml", "reason": "steps[0].worker.profile: no profile 'ghost'"}], triggers=TRIGGERS, runs=[], fail=False, triggers_fail=False,
             layouts={}, calls=[], refuse="", layout_fail=False, permission="ask", slow_triggers=0, flows={}, flow_invalid=[], flows_fail=False,
             flow_problem="", flow_refuse="", run_refuse="")
    S.update(kw)


def find(name):
    return next((w for w in S["workflows"] if w["name"] == name), None)


def missing():
    return 404, {"error": {"code": "not_found", "message": "no such workflow"}}


def layouts(method, key, body):
    if method == "PUT":
        S["calls"].append(("PUT", f"layout:{key}", body))
        S["layouts"][key] = body["nodes"]
    elif S["layout_fail"]:
        return 500, {"error": {"code": "internal", "message": "the disk is gone"}}
    return 200, {"version": 1, "nodes": S["layouts"].get(key, {})}


def definitions(method, path, body):
    """The layout, workflow and schedule routes of the daemon (api.md section 13), over S."""
    if path == "/api/flows/map/layout":
        return layouts(method, "", body)
    m = re.fullmatch(r"/api/workflows(?:/([^/]+))?(?:/(layout|duplicate|schedule))?", path)
    if not m:
        return None
    name, part = m.groups()
    if part == "layout":
        return layouts(method, name, body)
    if method != "GET":
        S["calls"].append((method, path, body))
    if part == "duplicate":
        copy = dict(find(name), name=f"{name}-copy", shipped=False, schedule=None)
        S["workflows"] = S["workflows"] + [copy]
        S["layouts"][copy["name"]] = dict(S["layouts"].get(name, {}))
        return 201, {"name": copy["name"]}
    if part == "schedule":
        on = None if method == "DELETE" else dict(SCHEDULE, id=f"task_wf_{name}", scheduleText=body["schedule"], goal=body["goal"], project=body["project"], enabled=body.get("enabled", True))
        S["workflows"] = [dict(w, schedule=on) if w["name"] == name else w for w in S["workflows"]]
        return (204, {}) if method == "DELETE" else (200, {"schedule": on})
    if name is None:
        if method != "POST":
            return None
        made = dict(body["definition"], shipped=False, checks=[], budget={}, schedule=None)
        S["workflows"] = S["workflows"] + [made]
        return 201, {"name": made["name"]}
    w = find(name)
    if w is None:
        return missing()
    if method == "GET":
        return 200, {"name": name, "shipped": w["shipped"], "definition": {k: w[k] for k in ("name", "description", "steps")}, "yaml": "", "schedule": w["schedule"]}
    if method == "PUT":
        if S["refuse"]:
            return 400, {"error": {"code": "invalid_input", "message": S["refuse"]}}
        S["workflows"] = [dict(w, **body["definition"]) if x["name"] == name else x for x in S["workflows"]]
        return 200, {"name": name}
    return None


def triggers(method, path, body):
    """The trigger routes (api.md section 35), over S."""
    if path == "/api/triggers" and method == "GET":
        down = {"error": {"code": "unavailable", "message": "the daemon is not reachable"}}
        hashes = [{"name": w["name"], "hash": f"hash-{w['name']}"} for w in S["workflows"]]
        return (500, down) if S["triggers_fail"] else (200, {"triggers": S["triggers"], "workflows": hashes, "permissionMode": S["permission"], "problem": None})
    if path.endswith("/decisions"):
        return 200, {"decisions": []}
    S["calls"].append((method, path, body))
    if path == "/api/triggers" and method == "POST":
        made = dict(trigger(f"trg_new{len(S['calls'])}", body["workflow"], body["source"]), **body, enabled=False)
        S["triggers"] = S["triggers"] + [made]
        return 201, made
    tid = path.rsplit("/", 1)[1]
    if method == "DELETE":
        S["triggers"] = [t for t in S["triggers"] if t["id"] != tid]
        return 204, {}
    S["triggers"] = [dict(t, **body) if t["id"] == tid else t for t in S["triggers"]]
    return 200, next(t for t in S["triggers"] if t["id"] == tid)


def flows_route(method, path, body):
    """The graph flow routes (flows.md sections 2.9 and 3.9), over S."""
    said = lambda code, message: (code, {"error": {"code": "invalid_input", "message": message}})
    if path == "/api/projects":
        return 200, {"projects": [{"path": "/home/me/app", "name": "app"}]}
    if path == "/api/skills" and method == "GET":
        return 200, {"skills": [{"name": "notes", "enabled": True, "shadowed": False}]}
    if path == "/api/flows" and method == "GET":
        rows = [{"name": n, "description": d["description"], "nodes": len(d["nodes"]), "edges": len(d["edges"]), "budget": d.get("budget", {})} for n, d in S["flows"].items()]
        return said(500, "the folder is gone") if S["flows_fail"] else (200, {"flows": rows, "invalid": S["flow_invalid"]})
    if path == "/api/flows/node-kinds":
        return 200, {"kinds": KINDS, "tools": TOOLS, "limits": {"nodes": 40, "maxRounds": 10}}
    if path == "/api/flows" and method == "POST":
        S["calls"].append((method, path, body))
        S["flows"] = dict(S["flows"], **{body["definition"]["name"]: body["definition"]})
        return 201, {"name": body["definition"]["name"]}
    m = re.fullmatch(r"/api/flows/([^/]+)(?:/(layout|check|run))?", path)
    if not m or path == "/api/flows/map/layout":
        return None
    name, part = m.groups()
    if part == "layout":
        return layouts(method, name, body)
    if method != "GET":
        S["calls"].append((method, path, body))
    if part == "check":
        return 200, {"ok": False, "problem": S["flow_problem"]} if S["flow_problem"] else {"ok": True}
    if part == "run":
        return said(400, S["run_refuse"]) if S["run_refuse"] else (201, {"id": "run_flow"})
    if name not in S["flows"]:
        return missing()
    if method == "PUT":
        if S["flow_refuse"]:
            return said(400, S["flow_refuse"])
        S["flows"] = dict(S["flows"], **{name: body["definition"]})
    return 200, {"name": name, "definition": S["flows"][name], "yaml": ""}


def route(method, path, body):
    down = {"error": {"code": "unavailable", "message": "the daemon is not reachable"}}
    if path == "/api/workflows" and method == "GET":
        return (503, down) if S["fail"] else (200, {"workflows": S["workflows"], "invalid": S["invalid"], "workers": {"subagent": ["planner", "implementer", "reviewer"], "coder": []}})
    if path == "/api/triggers" or path.startswith("/api/triggers/"):
        time.sleep(S["slow_triggers"] if path == "/api/triggers" else 0)
        return triggers(method, path, body)
    if path == "/api/runs" and method == "GET":
        return 200, {"runs": S["runs"]}
    return flows_route(method, path, body) or definitions(method, path, body)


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


# Every box of the canvas lies inside it, clear of the edges.
INSIDE = """(() => { const c = document.querySelector('.fl-flow').getBoundingClientRect(); const all = [...document.querySelectorAll('.fl-flow .react-flow__node')];
  return all.length > 0 && all.every((n) => { const r = n.getBoundingClientRect(); return r.left >= c.left + 8 && r.right <= c.right - 8 && r.top >= c.top + 8 && r.bottom <= c.bottom - 8; }); })()"""
VIEW = "document.querySelector('.react-flow__viewport').style.transform"


async def first_view(env, results):
    page = env.page
    await env.size(1024, 768)
    await flows(env, workflows=SHIPPED, triggers=[])
    results["1024x768: the first view of the Map holds every box"] = await page.js(INSIDE)
    await flows(env, slow_triggers=1.5)
    results["triggers that answer late: their boxes are in the first view too"] = await page.js(INSIDE) and await page.js(NODES) == MAP_NODES
    was = await page.js(VIEW)
    await page.click(".fl-palette [data-add='new:schedule']")
    await page.until(f"!!{NODE('new:schedule')}", "the new box")
    await page.settle(0.6)
    results["a change of the graph leaves the view alone"] = await page.js(VIEW) == was
    await env.size(760, 700)
    await page.settle(0.6)
    results["a change of the canvas's size leaves the view alone"] = await page.js(VIEW) == was
    await page.click("[data-tool=tidy]")
    await page.settle(0.8)
    results["Tidy fits the view again"] = await page.js(VIEW) != was and await page.js(INSIDE)
    await env.size(1280, 800)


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


async def shipped(env, results):
    page = env.page
    await flows(env, path="flows/plan-implement-review")
    results["a shipped workflow: nothing is wired, added or deleted"] = await page.js("!document.querySelector('.react-flow__handle.connectionindicator, .react-flow__handle.connectable, .fl-palette, [data-tool=wire], [data-tool=delete], [data-tool=save]')")
    node = NODE("step:build")
    at = f"{node}.style.transform"
    before = await page.js(at)
    x, y = await point(page, node)
    view = "document.querySelector('.react-flow__viewport').style.transform"
    await drag(page, x, y, 120, 60)
    moved = await page.js(at)
    await page.until("!document.querySelector('[data-tool=undo]').disabled", "a step to undo")
    await page.settle(0.6)
    kept = S["layouts"].get("plan-implement-review", {})
    results["a shipped box is dragged and its place is saved"] = moved != before and list(kept) == ["step:build"]
    await page.click("[data-tool=undo]")
    results["Undo puts it back, and saves that"] = await page.js(at) == before and S["layouts"]["plan-implement-review"] == {}
    await page.click("[data-tool=redo]")
    results["Redo moves it again"] = await page.js(at) == moved
    await page.js("window.__before = 1")
    await page.send("Page.reload")
    await page.until(f"!window.__before && !!{node}", "after the reload")
    await page.settle(1.0)
    results["a reload keeps the place"] = await page.js(at) == moved
    await page.click("[data-tool=tidy]")
    await page.settle(0.6)
    results["Tidy puts every box where the layout does, and writes the places"] = await page.js(at) == before and len(S["layouts"]["plan-implement-review"]) == 7
    await page.js(f"{node}.focus()")
    await page.key(" ", "Space", 32, text=" ")
    await page.key("ArrowRight", "ArrowRight", 39)
    await page.settle(0.6)
    results["the arrow keys move a selected box"] = await page.js(at) != before
    await page.key("z", "KeyZ", 90, 2)
    await page.settle(0.4)
    results["Ctrl+Z undoes it"] = await page.js(at) == before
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
    results["Delete removes nothing of a shipped workflow"] = await page.js(NODES) == sorted(["start", "step:plan", "gate:plan", "step:build", "step:review", "step:wrap", "end"])
    side = await page.js("document.querySelector('.fl-side').innerText")
    results["the side panel shows the step's fields"] = all(t in side for t in ("Step build", "subagent implementer", "for each", "task", "parallel", "write set", "required"))
    results["the side panel is read-only"] = await page.js("!document.querySelector('.fl-side input, .fl-side select, .fl-side textarea')")
    await page.js(f"{NODE('step:review')}.click()")
    await page.until("document.querySelector('.fl-side').innerText.includes('Step review')", "the review step")
    results["the loop of a step is said in words"] = "back to build, at most 3 rounds, then the owner" in await page.js("document.querySelector('.fl-side').innerText")
    await page.js(f"{NODE('gate:plan')}.click()")
    await page.until("document.querySelector('.fl-side').innerText.includes('waits until you approve')", "the gate's line")
    results["a mark says what it is"] = True
    results["there is one back edge, from review to build"] = await page.js("document.querySelectorAll('.fl-edge[data-kind=back]').length") == 1
    results["a node is a named button for a screen reader"] = await page.js(f"{NODE('step:build')}.getAttribute('role') === 'button' && {NODE('step:build')}.getAttribute('aria-label').startsWith('build (implementer), subagent implementer')")
    await page.js(f"{NODE('step:plan')}.focus()")
    await page.key(" ", "Space", 32, text=" ")
    await page.until("document.querySelector('.fl-side').innerText.includes('Step plan')", "the keyboard choice")
    results["the keyboard chooses a node"] = True
    await page.shot("workflow-dark")


    await page.click_text_when(".fl-side", "button", "Duplicate", "the copy")
    await page.until("location.pathname === '/flows/plan-implement-review-copy' && !!document.querySelector('.fl-palette')", "the own copy")
    results["Duplicate makes an own copy and opens it as a tab"] = await page.js(ACTIVE) == "plan-implement-review-copy"
    await flows(env, path="flows/review-only", layout_fail=True)
    results["places that cannot be read: nothing is moved, and why"] = await page.js("document.querySelector('.fl-work').dataset.mode === 'view' && !document.querySelector('.react-flow__node.draggable') && document.querySelector('.flows').innerText.includes('the disk is gone')")


OWN = dict(next(w for w in SHIPPED if w["name"] == "plan-implement-review"), name="mine", shipped=False, description="Mine.")
EDGE = lambda kind: f"document.querySelector('.fl-edge[data-kind={kind}] .react-flow__edge-path')"


async def press(page, x, y):
    for kind, buttons in (("mouseMoved", 0), ("mousePressed", 1), ("mouseReleased", 0)):
        await page.send("Input.dispatchMouseEvent", type=kind, x=x, y=y, button="left", buttons=buttons, clickCount=1)
    await page.settle(0.4)


async def on_edge(page, path):
    """A point in the middle of a wire, on the screen."""
    return await page.js(f"(() => {{ const p = {path}; const m = p.getScreenCTM(); const q = p.getPointAtLength(p.getTotalLength() * 0.3).matrixTransform(m); return [q.x, q.y]; }})()")


BACKS = "document.querySelectorAll('.fl-edge[data-kind=back]').length"
DIRTY = "!!document.querySelector('.fl-tabs [data-tab=mine] .fl-dirty')"


def saved():
    return [c for c in S["calls"] if c[0] == "PUT" and c[1] == "/api/workflows/mine"]


async def own(env, results):
    page = env.page
    await env.size(1500, 950)
    await flows(env, path="flows/mine", workflows=SHIPPED + [OWN])
    await page.until("!!document.querySelector('.fl-palette')", "the palette")
    await page.settle(1.0)
    results["an own workflow offers only the do steps it has not"] = await page.js("[...document.querySelectorAll('.fl-palette [data-add]')].map((b) => b.dataset.add)") == ["do:push", "do:pull_request"]
    await press(page, *await on_edge(page, EDGE("back")))
    await page.until("!!document.querySelector('.fl-side input[aria-label=\"Review rounds\"]')", "the rounds of the back wire")
    results["the back wire is selected and its rounds are edited"] = True
    await page.js("""(() => { const i = document.querySelector('input[aria-label="Review rounds"]'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, '5'); i.dispatchEvent(new Event('input', { bubbles: true })); })()""")
    await page.until(f"{EDGE('back')}.closest('.fl-edge').textContent.includes('at most 5') || document.querySelector('.fl-side input').value === '5'", "5 rounds")
    results["a change makes the tab unsaved, and nothing is sent"] = await page.js(DIRTY) and not saved()
    await press(page, *await on_edge(page, EDGE("back")))
    await page.key("Delete", "Delete", 46)
    await page.until(f"{BACKS} === 0", "the back wire gone")
    results["Delete removes the back wire"] = True
    await page.key("z", "KeyZ", 90, 2)
    await page.until(f"{BACKS} === 1", "undo")
    await page.key("Z", "KeyZ", 90, 10)
    await page.until(f"{BACKS} === 0", "redo")
    results["Ctrl+Z and Ctrl+Shift+Z undo and redo it"] = True
    await page.js(f"{NODE('step:review')}.focus()")
    await page.key(" ", "Space", 32, text=" ")
    await page.key("w", "KeyW", 87, text="w")
    await page.until("!!document.querySelector('.fl-wirepick [data-target]')", "the list of targets")
    await page.click(".fl-wirepick [data-target='step:plan']")
    results["a refused wire says why"] = await page.js("document.querySelector('.fl-note').textContent.startsWith('This wire is fixed') && !document.querySelector('.fl-wirepick')") and await page.js(BACKS) == 0
    await page.js(f"{NODE('step:review')}.click()")
    await page.click("[data-tool=wire]")
    await page.until("!!document.querySelector('.fl-wirepick [data-target]')", "the list again")
    await page.click(".fl-wirepick [data-target='step:build']")
    await page.until(f"{BACKS} === 1", "the keyboard wire")
    results["a wire is drawn from the keyboard list"] = True
    await press(page, *await on_edge(page, EDGE("back")))
    await page.click("[data-tool=delete]")
    await page.until(f"{BACKS} === 0", "the button deletes")
    await drag_wire(page, "step:review", "step:build")
    await page.until(f"{BACKS} === 1", "the dragged wire")
    results["a wire is drawn by dragging from an end to an end"] = True
    await drag_wire(page, "step:plan", "step:review")
    results["a dragged wire that is refused says why"] = await page.js("document.querySelector('.fl-note').textContent.startsWith('This wire is fixed')") and await page.js(BACKS) == 1
    await page.js(f"{NODE('step:build')}.click()")
    await page.until("!!document.querySelector('.fl-side .wf-step[data-step=build]')", "the step card")
    results["a selected step opens the step card of Settings"] = True
    await page.js(f"{NODE('step:build')}.focus()")
    await page.key("Delete", "Delete", 46)
    await page.until(f"!{NODE('step:build')} && !!document.querySelector('.fl-palette [data-add=\"role:implementer\"]')", "the step removed")
    results["a deleted step is offered again, and its back wire is gone"] = await page.js(BACKS) == 0
    await page.click(".fl-palette [data-add='role:implementer']")
    await page.until(f"!!{NODE('step:implementer')}", "the step added")
    order = await page.js("[...document.querySelectorAll('.react-flow__node')].sort((a, b) => a.getBoundingClientRect().y - b.getBoundingClientRect().y).map((n) => n.dataset.id)")
    results["an added step takes its place in the order"] = order.index("gate:plan") < order.index("step:implementer") < order.index("step:review")
    S["refuse"] = "steps[2].on_changes: a reviewer after an implementer says where findings go back to"
    await page.click("[data-tool=save]")
    await page.until("!!document.querySelector('.react-flow__node.fl-bad')", "the refusal on the node")
    results["a refused Save shows the daemon's sentence on the node it names"] = await page.js(f"{NODE('step:review')}.classList.contains('fl-bad') && {NODE('step:review')}.textContent.includes('says where findings go back to')") and await page.js(DIRTY)
    S["refuse"] = ""
    await drag_wire(page, "step:review", "step:implementer")
    await page.until(f"{BACKS} === 1", "the new back wire")
    await page.click("[data-tool=save]")
    await page.until(f"!{DIRTY}", "saved")
    sent = saved()[-1][2]["definition"]
    results["Save sends the drawn definition"] = [x["id"] for x in sent["steps"]] == ["plan", "implementer", "review", "wrap"] and sent["steps"][2]["on_changes"] == {"back_to": "implementer", "max_rounds": 3, "then": "owner"}
    await page.js(f"{NODE('step:wrap')}.click()")
    await page.js(f"{NODE('step:wrap')}.focus()")
    await page.key("Delete", "Delete", 46)
    await page.until(DIRTY, "unsaved again")
    await page.click(".fl-tabwrap[data-name='mine'] .fl-tabx")
    await page.until("!!document.querySelector('.ui-confirm')", "the question")
    results["closing a tab with unsaved changes asks"] = await page.js(TABS) == ["", "mine"]
    await page.click_text_when(".ui-confirm", "button", "Cancel", "keep it")
    await page.click(".sb-nav-item:nth-of-type(1)")
    await page.click_text_when(".sb-nav", "span", "Flows", "back again")
    await page.until(f"!!{NODE('step:implementer')}", "the draft")
    results["leaving the view keeps the draft"] = await page.js(DIRTY) and await page.js(f"!{NODE('step:wrap')}")
    await page.click("[data-tool=discard]")
    await page.until(f"!!{NODE('step:wrap')} && !{DIRTY}", "the saved one")
    results["Discard returns to the saved definition"] = True
    await page.click(".fl-add")
    await page.click_text_when(".fl-chooser", "button", "New workflow", "the name")
    await page.until("!!document.querySelector('.fl-chooser input[placeholder=my-workflow]')", "the name field")
    await page.send("Input.insertText", text="fresh")
    await page.click(".fl-chooser button[type=submit]")
    await page.until(f"location.pathname === '/flows/fresh' && !!{NODE('step:wrap')}", "the new workflow")
    made = next(c for c in S["calls"] if c[0] == "POST" and c[1] == "/api/workflows")[2]["definition"]
    results["+ New workflow creates the smallest definition and opens it"] = made == {"name": "fresh", "description": "A new workflow.", "steps": [{"id": "wrap", "role": "orchestrator", "do": "summary"}]}
    await page.shot("edit-dark")
    await env.size(1280, 800)


async def drag_wire(page, source, target):
    a = await point(page, f"{NODE(source)}.querySelector('.react-flow__handle-bottom')")
    b = await point(page, f"{NODE(target)}.querySelector('.react-flow__handle-top')")
    await drag(page, a[0], a[1], b[0] - a[0], b[1] - a[1])


def sent(method, path):
    return [c for c in S["calls"] if c[0] == method and (c[1] == path or (path.endswith("/") and c[1].startswith(path)))]


async def fill(page, label, value):
    await page.js(f"""(() => {{ const i = document.querySelector('.fl-mappanel [aria-label="{label}"]'); const proto = i instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
      Object.getOwnPropertyDescriptor(proto, 'value').set.call(i, {json.dumps(value)}); i.dispatchEvent(new Event('input', {{ bubbles: true }})); }})()""")


async def key_wire(page, source, target):
    await page.js(f"{NODE(source)}.click()")
    await page.js(f"{NODE(source)}.focus()")
    await page.until(f"!document.querySelector('[data-tool=wire]').disabled", "a box to wire from")
    await page.key("w", "KeyW", 87, text="w")
    await page.until("!!document.querySelector('.fl-wirepick [data-target]')", "the list of targets")
    await page.click(f".fl-wirepick [data-target='{target}']")
    await page.settle(0.6)


WIRE = lambda a, b: f"document.querySelector('.react-flow__edge[aria-label^=\"{a} to {b}\"]')"
NOTE = "document.querySelector('.fl-note').textContent"


async def pick_wire(page, a, b):
    await page.js(f"{WIRE(a, b)}.focus()")
    await page.key(" ", "Space", 32, text=" ")
    await page.settle(0.4)


async def confirm(page):
    await page.click_text_when(".ui-confirm", "button", "Delete", "the confirm")
    await page.settle(0.6)


async def map_edit(env, results):
    page = env.page
    await env.size(1500, 950)
    await flows(env)
    results["the Map offers a schedule and a GitHub pull request"] = await page.js("[...document.querySelectorAll('.fl-palette [data-add]')].map((b) => b.dataset.add)") == ["new:schedule", "new:github"]
    node = NODE("w:plan-only")
    before = await page.js(f"{node}.style.transform")
    x, y = await point(page, node)
    await drag(page, x, y, 60, 50)
    await page.settle(0.6)
    moved = await page.js(f"{node}.style.transform")
    results["a box of the Map is moved and its place is saved"] = moved != before and list(S["layouts"].get("", {})) == ["w:plan-only"]
    await page.js("window.__before = 1")
    await page.send("Page.reload")
    await page.until(f"!window.__before && !!{node}", "after the reload")
    await page.settle(1.0)
    results["a reload keeps the place on the Map"] = await page.js(f"{node}.style.transform") == moved
    await key_wire(page, "w:review-only", "w:plan-implement-review")
    results["a wire that closes a loop is refused, and why"] = "loop" in await page.js(NOTE) and "review-only -> plan-implement-review -> review-only" in await page.js(NOTE) and await page.js("!document.querySelector('.fl-mappanel')")
    await key_wire(page, "w:plan-only", "w:review-only")
    await page.until("!!document.querySelector('.fl-mappanel .wf-trigger-form')", "the form of the wire")
    results["a wire between workflows asks for the condition before anything is made"] = not sent("POST", "/api/triggers")
    await fill(page, "Trigger goal", "Look again.")
    await fill(page, "Trigger project folder", "/home/me/app")
    await page.click_text_when(".fl-mappanel", "button", "Make trigger", "the save")
    await page.until(f"!!{WIRE('w:plan-only', 'w:review-only')}", "the new wire")
    made = sent("POST", "/api/triggers")
    results["a wire makes exactly one run trigger"] = len(made) == 1 and made[0][2]["source"] == {"type": "run", "workflows": ["plan-only"], "outcomes": ["done"], "project": None} and made[0][2]["workflow"] == "review-only" and made[0][2]["definitionHash"] == "hash-review-only"
    results["it is said that a new trigger is off"] = "It is off" in await page.js(NOTE)
    await page.click("[data-tool=close-panel]")
    await page.click("[data-tool=undo]")
    await page.until(f"!{WIRE('w:plan-only', 'w:review-only')}", "undone")
    results["Undo of a wire deletes that trigger"] = len(sent("DELETE", "/api/triggers/")) == 1 and len(S["triggers"]) == 2
    await page.click("[data-tool=redo]")
    await page.until(f"!!{WIRE('w:plan-only', 'w:review-only')}", "redone")
    results["Redo makes it again"] = len(sent("POST", "/api/triggers")) == 2
    await pick_wire(page, "w:plan-only", "w:review-only")
    await page.until("!!document.querySelector('.fl-mappanel .wf-trigger-form')", "its form")
    new = next(t for t in S["triggers"] if t["source"].get("workflows") == ["plan-only"])
    await page.click("[data-tool=delete]")
    await page.until("!!document.querySelector('.ui-confirm')", "the question")
    results["deleting a wire asks first"] = len(sent("DELETE", "/api/triggers/")) == 1
    await confirm(page)
    await page.until(f"!{WIRE('w:plan-only', 'w:review-only')}", "the wire gone")
    results["deleting the wire deletes that trigger and no other"] = sent("DELETE", "/api/triggers/")[-1][1] == f"/api/triggers/{new['id']}" and sorted(t["id"] for t in S["triggers"]) == ["trg_pr", "trg_run"]
    await page.click("[data-tool=undo]")
    await page.until(f"!!{WIRE('w:plan-only', 'w:review-only')}", "made again")
    again = sent("POST", "/api/triggers")[-1][2]
    results["Undo of a deletion makes it again with the hash of then"] = again["definitionHash"] == "hash-review-only" and again["goal"] == "Look again."
    await page.click(".fl-palette [data-add='new:schedule']")
    await page.until(f"!!{NODE('new:schedule')}", "the new box")
    await key_wire(page, "new:schedule", "w:nightly")
    results["a workflow with a schedule takes no second one"] = "has a schedule already" in await page.js(NOTE)
    await key_wire(page, "new:schedule", "w:review-only")
    await page.until("!!document.querySelector('.fl-mappanel .wf-schedule')", "the schedule card")
    await fill(page, "Schedule", "weekdays 08:30")
    await fill(page, "Goal", "Check.")
    await fill(page, "Project folder", "/home/me/app")
    await page.click_text_when(".fl-mappanel", "button", "Make schedule", "the save")
    await page.until(f"!!{NODE('sch:review-only')} && !{NODE('new:schedule')}", "the schedule box")
    results["a wire from a new Schedule box sets the schedule of that workflow"] = [c[2]["schedule"] for c in sent("PUT", "/api/workflows/review-only/schedule")] == ["weekdays 08:30"]
    await page.click("[data-tool=close-panel]")
    await page.click("[data-tool=undo]")
    await page.until(f"!{NODE('sch:review-only')}", "the schedule gone")
    results["Undo of a new schedule removes it"] = len(sent("DELETE", "/api/workflows/review-only/schedule")) == 1
    x, y = await page.js("(() => { const r = document.querySelector('.fl-flow').getBoundingClientRect(); return [r.x + 80, r.y + 60]; })()")
    await page.js(f"""(() => {{ const data = new DataTransfer(); data.setData('application/x-kagent-palette', 'new:github'); const el = document.querySelector('.fl-canvas');
      for (const type of ['dragover', 'drop']) el.dispatchEvent(new DragEvent(type, {{ bubbles: true, cancelable: true, dataTransfer: data, clientX: {x}, clientY: {y} }})); }})()""")
    await page.until(f"!!{NODE('new:github')}", "the dropped box")
    at = await point(page, NODE("new:github"))
    results["a box dragged from the list lands where it is dropped"] = abs(at[0] - x) < 150 and abs(at[1] - y) < 90
    await key_wire(page, "new:github", "w:plan-only")
    await page.until("!!document.querySelector('.fl-mappanel .wf-trigger-form')", "the GitHub form")
    results["a wire from a new GitHub box opens the trigger form for a pull request"] = await page.js("!!document.querySelector('.fl-mappanel [aria-label=Repositories]')")
    await page.click("[data-tool=close-panel]")
    await page.js(f"{NODE('w:lost')}.click()")
    await page.js(f"{NODE('w:lost')}.focus()")
    await page.key("Delete", "Delete", 46)
    results["a workflow is not deleted on the Map"] = "deleted in Settings" in await page.js(NOTE) and await page.js("!document.querySelector('.ui-confirm')")
    await page.shot("map-edit")
    await env.size(1280, 800)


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
    await page.js("window.__before = 1")
    await page.send("Page.reload")
    await page.until(f"!window.__before && !!document.querySelector('.flows .react-flow__node') && {TABS}.length === 4", "after the reload")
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


NODE_TEXT = lambda i: f"{NODE(i)}.textContent"
FLOW_EDGES = "[...document.querySelectorAll('.fl-edge')].map((e) => e.textContent).sort()"
FIELD = lambda label: f".fl-side [aria-label=\"{label}\"]"
FLOW_DIRTY = "!!document.querySelector('.fl-tabs [data-tab=fix] .fl-dirty')"
PORT = lambda node, on: f"{NODE(node)}.querySelector('.react-flow__handle-bottom[data-handleid=\"{on}\"]')"
PUTS = lambda: [c for c in S["calls"] if c[0] == "PUT" and c[1] == "/api/flows/fix"]


async def setv(page, sel, value):
    await page.js(f"""(() => {{ const i = document.querySelector({json.dumps(sel)}); const proto = i instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
      i.focus(); Object.getOwnPropertyDescriptor(proto, 'value').set.call(i, {json.dumps(value)}); i.dispatchEvent(new Event('input', {{ bubbles: true }})); }})()""")
    await page.settle(0.3)


async def choose(page, label, text):
    """Pick `text` in a themed select of the side panel, with the mouse."""
    await press(page, *await point(page, f"document.querySelector({json.dumps(FIELD(label))})"))
    option = f"[...document.querySelectorAll('[role=option]')].find((o) => o.textContent.startsWith({json.dumps(text)}))"
    await page.until(f"!!{option}", f"the option {text}")
    await page.js(f"{option}.scrollIntoView({{ block: 'nearest' }})")
    await press(page, *await point(page, option))


async def select_node(page, node):
    await page.js(f"{NODE(node)}.click()")
    await page.until(f"!!document.querySelector('.fl-form[data-node=\"{node}\"]')", f"the form of {node}")


async def flow_drawn(env, results):
    page = env.page
    await env.size(1500, 950)
    await flows(env, flows={"fix": FLOW})
    await page.click(".fl-add")
    await page.until("!!document.querySelector('.fl-chooser [data-pick=fix]')", "the flow in the chooser")
    results["the chooser lists a flow and marks it"] = "Flow" in await page.js("document.querySelector('.fl-chooser [data-pick=fix] .fl-pick-kind').textContent")
    await page.click(".fl-chooser [data-pick=fix]")
    await page.until(f"location.pathname === '/flows/fix' && !!{NODE('build')}", "the flow's tab")
    await page.settle(1.0)
    results["a flow has a tab that says it is one, at /flows/<name>"] = await page.js(f"document.querySelector('{TAB('fix')} .fl-tag').textContent") == "flow"
    results["a box for each node, with its kind in words"] = await page.js(NODES) == ["build", "done", "start", "tests"] and "Worker · implementer" in await page.js(NODE_TEXT("build")) and "Check" in await page.js(NODE_TEXT("tests"))
    labels = await page.js("[...document.querySelectorAll('.flows .react-flow__edge')].map((e) => e.getAttribute('aria-label')).sort()")
    results["edges say their outcome, a back edge its rounds"] = labels == ["build to tests: ok", "start to build: ok", "tests to build: failed, at most 3 rounds", "tests to done: ok"] and await page.js(BACKS) == 1 and await page.js("document.querySelectorAll('.fl-edge .dg-edge-label').length") == 4
    results["the ends of a box are named by outcome"] = await page.js(f"[...{NODE('tests')}.querySelectorAll('.fl-port')].map((p) => p.textContent)") == ["ok", "failed"]
    results["the palette is the kinds the daemon lists"] = await page.js("[...document.querySelectorAll('.fl-palette [data-add]')].map((b) => b.dataset.add)") == [k["kind"] for k in KINDS]
    results["a second start cannot be added"] = await page.js("document.querySelector('.fl-palette [data-add=start]').disabled")
    await page.shot("flow-dark")


async def flow_edit(env, results):
    page = env.page
    await env.size(1500, 950)
    await flows(env, path="flows/fix", flows={"fix": FLOW})
    await page.click(".fl-palette [data-add=notify]")
    await page.until(f"!!{NODE('notify')}", "the new node")
    results["a node of a kind is added from the palette, unsaved"] = await page.js(FLOW_DIRTY) and not PUTS()
    await select_node(page, "notify")
    results["its form has the fields of its kind, with their rules"] = await page.js("[...document.querySelectorAll('.fl-form [data-field]')].map((d) => d.dataset.field)") == ["id", "text"] and "Required, 1 to 500" in await page.js("document.querySelector('.fl-form [data-field=text]').textContent")
    results["a required field that is empty says so"] = await page.js("document.querySelector('[data-problem=text]')?.textContent") == "Required."
    await setv(page, FIELD("text"), "It is <b>done</b>")
    results["the typed text is kept and shown as text"] = await page.js(f"document.querySelector('{FIELD('text')}').value") == "It is <b>done</b>" and await page.js("!document.querySelector('[data-problem=text]') && !document.querySelector('.flows b')")
    # wire from an outcome end by dragging, then on to the end from the keyboard
    a = await point(page, PORT("build", "failed"))
    b = await point(page, f"{NODE('notify')}.querySelector('.react-flow__handle-top')")
    await drag(page, a[0], a[1], b[0] - a[0], b[1] - a[1])
    await page.until("!!document.querySelector('.react-flow__edge[aria-label^=\"build to notify: failed\"]')", "the dragged wire")
    results["a wire is drawn from an outcome to a node"] = True
    await key_wire(page, "notify", "done")
    results["a box with one outcome is wired from the keyboard to a target"] = await page.js("!!document.querySelector('.react-flow__edge[aria-label^=\"notify to done\"]')")
    # keyboard only: add from the palette, choose the outcome, then the target
    await page.js("document.querySelector('.fl-palette [data-add=decision]').focus()")
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until(f"!!{NODE('decision')}", "added by keyboard")
    await page.settle(0.5)
    await page.js(f"{NODE('decision')}.focus()")
    await page.key(" ", "Space", 32, text=" ")
    await page.until("!document.querySelector('[data-tool=wire]').disabled", "selected")
    await page.key("w", "KeyW", 87, text="w")
    await page.until("!!document.querySelector('.fl-wirepick [data-target=yes]')", "the outcomes")
    results["the keyboard asks for the outcome first"] = await page.js("[...document.querySelectorAll('.fl-wirepick [data-target]')].map((b) => b.dataset.target)") == ["yes", "no"]
    await page.key("ArrowDown", "ArrowDown", 40)
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("!!document.querySelector('.fl-wirepick [data-target=done]')", "the targets")
    await page.js("document.querySelector('.fl-wirepick [data-target=done]').focus()")
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("!!document.querySelector('.react-flow__edge[aria-label^=\"decision to done: no\"]')", "the keyboard wire")
    results["a node is added and wired with the keyboard only"] = True
    await select_node(page, "decision")
    await choose(page, "op", "gt")
    await setv(page, FIELD("field"), "nodes.tests.fields.exit_code")
    await choose(page, "value type", "number")
    await setv(page, FIELD("value"), "4")
    await select_node(page, "build")
    await choose(page, "worker", "subagent reviewer")
    results["a worker is picked from the profiles"] = await page.js(f"document.querySelector('{FIELD('worker')}').value") == "subagent:reviewer"
    await page.js(f"{NODE('decision')}.focus()")
    await page.key(" ", "Space", 32, text=" ")
    # a finding of the daemon stands on its node
    S["flow_problem"] = "node `notify`: `text` is 1 to 500 characters"
    await page.click("[data-tool=check]")
    await page.until("!!document.querySelector('.react-flow__node.fl-bad')", "the finding on the node")
    results["a finding is shown on its node and listed"] = await page.js(f"{NODE('notify')}.classList.contains('fl-bad') && {NODE_TEXT('notify')}.includes('Finding: ')") and await page.js("document.querySelector('.fl-findings li').dataset.finding") == "notify"
    await select_node(page, "notify")
    results["and in the node's form"] = await page.js("document.querySelector('[data-node-finding]')?.textContent.startsWith('node `notify`')")
    await page.click("[data-tool=save]")
    await page.settle(0.6)
    results["with a finding nothing is written"] = not PUTS() and await page.js(FLOW_DIRTY)
    S["flow_problem"] = ""
    S["flow_refuse"] = "node `notify`: the daemon says no"
    await page.click("[data-tool=save]")
    await page.until("document.querySelector('.fl-findings')?.textContent.includes('the daemon says no')", "the refusal")
    results["a refused save keeps the draft and shows the daemon's sentence"] = await page.js(FLOW_DIRTY) and await page.js(f"!!{NODE('notify')} && !!{NODE('decision')}")
    S["flow_refuse"] = ""
    await page.click("[data-tool=save]")
    await page.until(f"!{FLOW_DIRTY}", "saved")
    want = dict(FLOW, nodes=[FLOW["nodes"][0], dict(FLOW["nodes"][1], worker={"kind": "subagent", "profile": "reviewer"}), *FLOW["nodes"][2:],
                             {"id": "notify", "kind": "notify", "text": "It is <b>done</b>"}, {"id": "decision", "kind": "decision", "field": "nodes.tests.fields.exit_code", "op": "gt", "value": 4}],
                edges=[*FLOW["edges"], {"from": "build", "to": "notify", "on": "failed"}, {"from": "notify", "to": "done"}, {"from": "decision", "to": "done", "on": "no"}])
    sent_definition = PUTS()[-1][2]
    results["a good save sends exactly the definition"] = sent_definition == {"definition": want}
    if sent_definition != {"definition": want}:
        print("SENT", json.dumps(sent_definition))
    checks = [c[1] for c in S["calls"] if c[0] in ("PUT", "POST") and c[1].startswith("/api/flows/fix") and not c[1].endswith("/layout")]
    results["a save checks first"] = checks[-2:] == ["/api/flows/fix/check", "/api/flows/fix"]
    # delete, and the JSON of a tool
    await page.click(".fl-palette [data-add=tool]")
    await page.until(f"!!{NODE('tool')}", "a tool node")
    await select_node(page, "tool")
    await choose(page, "tool", "read_file")
    results["a tool comes with its parameters, as text"] = "path" in await page.js("document.querySelector('.fl-params').textContent") and await page.js("document.querySelector('.fl-params').textContent.includes('Missing: path.') && !document.querySelector('.fl-params b')")
    await setv(page, FIELD("args"), "{\"path\": ")
    results["arguments that are no JSON object keep Save off"] = await page.js("document.querySelector('[data-tool=save]').disabled")
    await setv(page, FIELD("args"), "{\"path\": \"/tmp/a\"}")
    results["a JSON object is taken"] = await page.js("!document.querySelector('[data-tool=save]').disabled && !document.querySelector('.fl-params .ui-inline-bad')")
    await page.js(f"{NODE('tool')}.focus()")
    await page.key("Delete", "Delete", 46)
    await page.until(f"!{NODE('tool')}", "deleted")
    await page.key("z", "KeyZ", 90, 2)
    await page.until(f"!!{NODE('tool')}", "undo")
    results["a node is deleted and brought back"] = True
    await page.click("[data-tool=discard]")
    await page.until(f"!{NODE('tool')} && !{FLOW_DIRTY}", "the saved one")
    await page.shot("flow-edit-dark")


async def flow_run(env, results):
    page = env.page
    await flows(env, path="flows/fix", flows={"fix": FLOW}, run_refuse="node `w`: neither the flow nor the workflow `plan-only` has a run budget (budget.run), and a run that a flow starts needs one")
    await page.click("[data-tool=run]")
    await page.until("!!document.querySelector('.fl-run textarea')", "the run form")
    await page.until("document.querySelector('.fl-run [aria-label=Project]').value === '/home/me/app'", "the project")
    await setv(page, ".fl-run textarea", "fix the bug")
    await page.click(".fl-run button[type=submit]")
    await page.until("!!document.querySelector('[data-error=run]')", "the refusal")
    results["a run the daemon refuses shows its sentence"] = "has a run budget" in await page.js("document.querySelector('[data-error=run]').textContent")
    S["run_refuse"] = ""
    await page.click(".fl-run button[type=submit]")
    await page.until("!!document.querySelector('[data-open-run=run_flow]')", "the link")
    results["Run sends the goal and the project"] = S["calls"][-1] == ("POST", "/api/flows/fix/run", {"project": "/home/me/app", "goal": "fix the bug"})
    await select_node(page, "build")
    await setv(page, FIELD("prompt"), "another")
    results["an unsaved flow is not run"] = await page.js("document.querySelector('[data-tool=run]').disabled")
    await page.click("[data-tool=discard]")
    await page.click("[data-open-run=run_flow]")
    await page.until("location.pathname === '/runs/run_flow'", "the run")
    results["the answer links to the run"] = True


async def flow_new_and_states(env, results):
    page = env.page
    await flows(env)
    await page.click(".fl-add")
    await page.click_text_when(".fl-chooser", "button", "New flow", "the name")
    await page.until("!!document.querySelector('.fl-chooser input[placeholder=my-flow]')", "the name field")
    await page.send("Input.insertText", text="Bad Name")
    await page.click(".fl-chooser button[type=submit]")
    results["a new flow's name follows the rule"] = await page.js("!!document.querySelector('.fl-chooser [data-error=new]')")
    await setv(page, ".fl-chooser input[placeholder=my-flow]", "fresh")
    await page.click(".fl-chooser button[type=submit]")
    await page.until(f"location.pathname === '/flows/fresh' && !!{NODE('end')}", "the new flow")
    made = next(c for c in S["calls"] if c[0] == "POST" and c[1] == "/api/flows")[2]["definition"]
    results["New flow creates a start and an end"] = made == {"name": "fresh", "description": "A new flow.", "nodes": [{"id": "start", "kind": "start"}, {"id": "end", "kind": "end", "result": "ok"}], "edges": [{"from": "start", "to": "end"}]}
    await flows(env, path="flows/odd", ready=".fl-state", flow_invalid=[{"file": "odd.yaml", "reason": "a flow has exactly one start node, not 2"}])
    results["a flow file the daemon does not use says the reason"] = await page.js("document.querySelector('.fl-state').innerText.includes('exactly one start node, not 2')")
    await flows(env, flows_fail=True)
    results["flows that cannot be read say why and leave the rest"] = await page.js("document.querySelector('.flows').innerText.includes('The flows could not be read: the folder is gone')")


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
            status, data, _ = lib.daemon("GET", "/api/flows/node-kinds")
            results["the fixture is what the daemon answers for the node kinds"] = status == 200 and json.loads(data)["kinds"] == KINDS
        await menu_and_map(env, results)
        await first_view(env, results)
        await shipped(env, results)
        await own(env, results)
        await map_edit(env, results)
        await tabs(env, results)
        await links(env, results)
        await running_and_gone(env, results)
        await states(env, results)
        await flow_drawn(env, results)
        await flow_edit(env, results)
        await flow_run(env, results)
        await flow_new_and_states(env, results)
        await light_and_narrow(env, results)
        # The browser logs the refusals the suite provokes (the unreachable daemon, the triggers that fail).
        errors = [e for e in env.page.errors if not ("status of 503" in e and "/api/workflows" in e) and not ("status of 500" in e and ("/api/triggers" in e or "/review-only/layout" in e))
                  and not ("status of 400" in e and (e.endswith("/api/workflows/mine") or e.endswith("/api/flows/fix") or e.endswith("/api/flows/fix/run")))
                  and not ("status of 500" in e and e.endswith("/api/flows"))
                  and not ("status of 404" in e and e.endswith("/api/runs/run_flow"))]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
