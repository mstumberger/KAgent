"""The data and helpers the runs board suite and its modules share (moved from test-runs-web.py): the runs, workflows and the CFG the mock is
opened with, the builders of a task, worker, run, usage and attempt, and the helpers that open the board and send it an event."""
import asyncio, datetime, json

P1, P2 = "/home/me/code/kagent", "/home/me/code/web-ui"
T0 = "2026-11-28T09:00:00Z"
# A worker that started 12 minutes ago, so its "Running for" counts on the page's own clock.
AGO = (datetime.datetime.now(datetime.timezone.utc) - datetime.timedelta(minutes=12, seconds=9)).strftime("%Y-%m-%dT%H:%M:%SZ")
STEPS = [
    {"id": "plan", "role": "planner", "worker": {"kind": "subagent", "profile": "planner"}, "model": None, "gate": "owner"},
    {"id": "build", "role": "implementer", "worker": {"kind": "subagent", "profile": "implementer"}, "model": None, "gate": None},
    {"id": "review", "role": "reviewer", "worker": {"kind": "subagent", "profile": "reviewer"}, "model": "anthropic::claude-opus-4-6", "gate": None},
    {"id": "wrap", "role": "orchestrator", "worker": None, "model": None, "gate": None},
]
WORKFLOWS = [
    {"name": "plan-implement-review", "description": "A planner splits the job, an implementer does each task, a reviewer checks it.", "shipped": True, "steps": STEPS},
    {"name": "plan-only", "description": "A planner splits the job and the run ends at the approved plan.", "shipped": True, "steps": [STEPS[0], STEPS[3]]},
]


def task(id, title, state, **kw):
    t = {"id": id, "title": title, "description": f"do {id}", "doneWhen": [f"{id} works"], "dependsOn": [], "files": [], "ticket": None, "kaTicket": None, "state": state, "round": 0, "extraRounds": 0,
         "accepted": False, "error": "", "rounds": [], "workers": [], "progress": [], "changedFiles": [], "startedAt": None, "endedAt": None}
    t.update(kw)
    return t


def worker(role, session, round=1, ended=None):
    return {"role": role, "session": session, "round": round, "startedAt": T0, "endedAt": ended}


def run(id, title, state, project, tasks, **kw):
    r = {"id": id, "title": title, "workflow": "plan-implement-review", "project": project, "state": state, "reason": "", "ticket": None, "goal": f"{title}\nwith the details of {id}",
         "definition": {"name": "plan-implement-review", "description": "d", "steps": STEPS}, "originSession": None, "runSession": "rs" + id[-1], "planSummary": f"The plan of {id}.", "tasks": tasks,
         "questions": [], "messages": [], "plannerSession": None, "rejections": 0, "report": "", "createdAt": f"2026-11-28T0{id[-1]}:00:00Z", "updatedAt": f"2026-11-28T0{id[-1]}:30:00Z"}
    r.update(kw)
    return r


R1 = run("run_aaaa1", "Make the overlay keep focus", "working", P1, [
    task("T1", "Focus core", "done", kaTicket="KA-21", ticket="CYB-1", files=["src/focus.rs"], changedFiles=["src/focus.rs"], round=1,
         rounds=[{"round": 1, "report": "Changed focus.rs; cargo test passes.\nMore detail.", "verdict": "pass", "findings": []}], workers=[worker("implementer", "w1", 1, T0), worker("reviewer", "w2", 1, T0)]),
    task("T2", "Overlay click", "implementing", kaTicket="KA-22", dependsOn=["T1"], round=1, workers=[worker("implementer", "w3", 2 - 1, None) | {"startedAt": AGO}], files=["src/overlay.rs"],
         mayChange=["src/overlay.rs", "tests/**"], writeRefusals=[{"at": T0, "how": "tool", "tool": "write_file", "path": "README.md", "why": "README.md is outside this task's may_change"}],
         progress=[{"title": "read the overlay code", "status": "completed"}, {"title": "change the click handler", "status": "in_progress"}, {"title": "run the tests", "status": "pending"}]),
    task("T3", "Docs", "waiting", kaTicket="KA-23", dependsOn=["T2"]),
])
R2 = run("run_aaaa2", "Split the settings page", "awaiting_approval", P1, [task("T1", "Extract the form", "waiting"), task("T2", "Move the tabs", "waiting", dependsOn=["T1"]), task("T3", "Update the docs", "waiting")])
R3 = run("run_aaaa3", "Rename the sidebar entry", "done", P1, [task("T1", "Rename", "done", rounds=[{"round": 1, "report": "Renamed.", "verdict": "pass", "findings": []}], workers=[worker("implementer", "w9", 1, T0)])], report="Run run_aaaa3: 1 of 1 tasks done.")
R4 = run("run_aaaa4", "Port the old theme", "failed", P2, [task("T1", "Port", "failed", error="the worker fell over")], reason="1 task(s) failed, 0 blocked")
FINDINGS = [{"severity": "must", "file": "a.rs", "line": 3, "what": "the loop never ends", "why": "it hangs"}, {"severity": "should", "file": "b.rs", "line": 0, "what": "a nit", "why": ""}]
R5 = run("run_aaaa5", "Fix the loop", "working", P2, [task("T1", "The loop", "needs_owner", round=3, files=["src/focus.rs"], rounds=[{"round": i, "report": f"r{i}", "verdict": "changes", "findings": FINDINGS} for i in (1, 2, 3)])],
         questions=[{"id": "q_1", "task": "T1", "text": "Which license?", "options": ["MIT", "GPL"], "blocking": True, "state": "escalated", "askedAt": T0, "answer": None, "answeredBy": None}])
R6 = run("run_aaaa6", "Tidy the logs", "paused", P2, [task("T1", "Tidy", "implementing", round=1)], reason="the daemon restarted")
CHILD = lambda cid, title, status, **kw: {"id": cid, "title": title, "profile": "implementer", "status": status, **({"startedAt": T0} | kw)}
CHILDREN = {"rs1": [CHILD("w1", "Implement T1", "done", endedAt=T0), CHILD("w2", "Review T1", "done", endedAt=T0), CHILD("w3", "Implement T2", "running", startedAt=AGO)]}
DIFF = {"project": P1, "from": "HEAD", "files": ["src/focus.rs"], "diff": {"files": [{"path": "src/focus.rs", "oldPath": None, "status": "modified", "binary": False, "tooLarge": False, "added": 1, "removed": 1,
        "hunks": [{"oldStart": 1, "oldLines": 2, "newStart": 1, "newLines": 2, "header": "", "lines": [{"kind": "ctx", "old": 1, "new": 1, "text": "fn focus() {"}, {"kind": "del", "old": 2, "new": None, "text": "    old();"}, {"kind": "add", "old": None, "new": 2, "text": "    new_call();"}]}]}],
        "added": 1, "removed": 1, "truncated": False}}
DETAILS = {"w3": {"child": CHILD("w3", "Implement T2", "running", lastAction={"tool": "edit_file", "summary": "edit src/overlay.rs", "status": "running", "at": T0}, files=[{"path": "src/overlay.rs", "changed": True}]),
                  "job": "Implement T2: Overlay click", "todo": [], "transcript": [{"role": "assistant", "kind": "text", "text": "Reading the overlay."}]}}
CFG = dict(runs=[R1, R2, R3, R4, R5, R6], workflows=WORKFLOWS, run_children=CHILDREN, run_diffs={"run_aaaa1/T1": DIFF, "run_aaaa5/T1": DIFF}, details=DETAILS,
           sessions={"s1": {"title": "Chat", "updatedAt": "2026-11-28T09:00:00Z", "project": P1}, "w3": {"title": "Implement T2", "origin": "subagent", "parent": "rs1", "updatedAt": T0}},
           messages={"w3": [{"role": "user", "content": "Implement T2: the overlay click"}, {"role": "assistant", "content": "Reading the overlay."}]},
           projects=[{"path": P1, "name": "kagent", "agentsMd": True}, {"path": P2, "name": "web-ui", "agentsMd": False}], dirs={P1, P2})
HASH = "&view=runs"
TXT = lambda sel: f"document.querySelector({json.dumps(sel)}).textContent.trim()"
ALL = lambda sel, f="e => e.textContent.trim()": f"[...document.querySelectorAll({json.dumps(sel)})].map({f})"

async def emit(page, ev):
    await page.js(f"window.__emit({json.dumps(ev)})")
    await asyncio.sleep(0.15)


async def updated(page, run_id):
    await emit(page, {"type": "runUpdated", "runId": run_id, "project": P1, "state": "working", "done": 0, "total": 0})


async def opened(env, theme):
    await env.open(theme, hash=HASH, **CFG)
    await env.page.until("document.querySelectorAll('.rn-run').length === 6", "the six runs in the tree")

def totals(requests=None, i=None, o=None, cost=None, seconds=0, unreported=0, unpriced=0, refused=0):
    return {"requests": requests, "inputTokens": i, "outputTokens": o, "cost": cost, "seconds": seconds, "unreportedRequests": unreported, "unpricedRequests": unpriced, "refused": refused}


def attempt(n, outcome, reason="", auto=False, transient=False, usage=None):
    return {"n": n, "startedAt": T0, "endedAt": None if outcome is None else T0, "worker": "subagent:implementer", "model": None, "auto": auto, "outcome": outcome, "transient": transient, "reason": reason, "usage": usage or totals()}
