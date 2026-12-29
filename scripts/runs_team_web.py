"""The team of a run on the runs board (workflows.md section 26), a part of test-runs-web.py: at the plan gate the members with what each is
good for and the one that cannot run, the problems that hold the approval, the owner's assignee per task (Approve posts it); on a working
run the Who column (writer -> reviewer), the joined state, Reassign of a parked task (it posts the member), the tree's who chips, and the
Overview's joined branch with the owner's commands. Every name and reason is text. Dark, light, 1200 and 360 px."""
import asyncio, json, re

import picker_web_lib as lib
from picker_web_lib import calls, dd_open, dd_set

P1 = "/home/me/code/kagent"
HOSTILE = "<img src=x onerror=window.__pwned=1>"
STEPS = [
    {"id": "plan", "role": "planner", "worker": {"kind": "coder", "profile": "claude-plan"}, "model": None, "gate": "owner"},
    {"id": "build", "role": "implementer", "worker": None, "model": None, "gate": None},
    {"id": "review", "role": "reviewer", "worker": None, "model": None, "gate": None},
    {"id": "wrap", "role": "orchestrator", "worker": None, "model": None, "gate": None},
]
MEMBERS = [
    {"name": "claude", "worker": "coder:claude-edit", "model": None, "tool": "coder:claude", "goodFor": "design, security, migrations", "limit": 1, "ready": True, "why": ""},
    {"name": "codex", "worker": "coder:codex-edit", "model": None, "tool": "coder:codex", "goodFor": "mechanical edits and tests", "limit": 2, "ready": False, "why": f"Codex is not installed: install it {HOSTILE}"},
    {"name": "local", "worker": "subagent:implementer", "model": "ollama::qwen2.5-coder:7b", "tool": "model:ollama::qwen2.5-coder:7b", "goodFor": "boilerplate and docs", "limit": 1, "ready": True, "why": ""},
]
PROBLEM = "task T2 is assigned to codex, which cannot run (Codex is not installed): assign it to another member"
TIP, BASE = "c0ffee00" + "1" * 32, "ba5e0000" + "2" * 32


def task(id, title, state, who, **kw):
    t = {"id": id, "title": title, "description": "d", "doneWhen": ["x"], "dependsOn": [], "files": [], "ticket": None, "kaTicket": None, "state": state, "round": 1, "extraRounds": 0, "accepted": False,
         "error": "", "rounds": [], "workers": [], "progress": [], "changedFiles": [], "startedAt": None, "endedAt": None, "team": {"assignee": who, "by": "planner"}}
    t.update(kw)
    return t


def run(id, title, state, tasks, **kw):
    r = {"id": id, "title": title, "workflow": "team-ticket", "project": P1, "state": state, "reason": "", "ticket": None, "goal": title, "definition": {"name": "team-ticket", "description": "d", "steps": STEPS},
         "originSession": None, "runSession": "rs" + id[-1], "planSummary": "The plan.", "tasks": tasks, "questions": [], "messages": [], "plannerSession": None, "rejections": 0, "report": "",
         "createdAt": f"2026-12-15T0{id[-1]}:00:00Z", "updatedAt": f"2026-12-15T0{id[-1]}:30:00Z", "teamView": {"members": MEMBERS, "problems": []}}
    r.update(kw)
    return r


GATE = run("run_eeee1", "Team plan", "awaiting_approval", [task("T1", "The parser", "waiting", "claude"), task("T2", "Its tests", "waiting", "codex")], teamView={"members": MEMBERS, "problems": [PROBLEM]})
WORK = run("run_eeee2", "Team at work", "parked", [
    task("T1", "The parser", "parked", "claude", park={"reason": "usage limit reached: resets 3pm", "until": None, "since": "2026-12-15T10:00:00Z", "stage": "implementing", "auto": False}),
    task("T2", "Its tests", "done", "codex", team={"assignee": "codex", "by": "planner", "reviews": [{"round": 1, "member": "local"}], "join": {"how": "fast-forward", "commit": TIP, "taskTip": TIP, "at": "2026-12-15T10:20:00Z"}}),
    task("T3", "The docs", "joining", "local", team={"assignee": "local", "by": "owner", "reviews": [{"round": 1, "member": "claude"}]}),
], base={"branch": "main", "sha": BASE, "dirty": False}, joined={"branch": "kagent/run_eeee2/joined", "base": BASE, "tip": TIP, "tasks": [{"task": "T2", "n": 2, "how": "fast-forward", "commit": TIP, "at": "2026-12-15T10:20:00Z"}]})


def install():
    if getattr(lib, "_team_wrapped", False):
        return
    inner = lib.runs_route

    def wrapped(method, path, body):
        m = re.fullmatch(r"/api/runs/([^/]+)/tasks/([^/]+)/assign", path)
        if m and method == "POST":
            lib.CALLS.append(f"POST {path} {json.dumps(body)}")
            r = lib.RUNS[m.group(1)]
            t = next(x for x in r["tasks"] if x["id"] == m.group(2))
            frm = t["team"]["assignee"]
            t["team"] = dict(t["team"], assignee=body["member"], by="owner", reassigned=[{"from": frm, "to": body["member"], "at": "2026-12-15T11:00:00Z", "state": t["state"]}])
            t.update(state="implementing", park=None)
            return 200, r
        out = inner(method, path, body)
        if out and method == "POST" and path.endswith("/plan") and (body or {}).get("action") == "approve" and out[0] == 200:
            r = out[1]
            for e in body.get("tasks") or []:
                t = next(x for x in r["tasks"] if x["id"] == e["id"])
                if e.get("assignee"):
                    t["team"] = dict(t["team"], assignee=e["assignee"], by="owner")
            r["teamView"] = {"members": MEMBERS, "problems": []}
        return out

    lib.runs_route = wrapped
    lib._team_wrapped = True


async def open_list(page, row):
    """Open the themed dropdown in `row` the way a pointer does (its click ignores `detail` 0)."""
    await page.js(f"document.querySelector('{row} .dd-trigger').dispatchEvent(new MouseEvent('click', {{bubbles: true, detail: 1}}))")
    await page.until("document.querySelectorAll('[role=option]').length > 0", f"the list of {row}")


async def pick(page, row, label):
    await open_list(page, row)
    await page.js(f"[...document.querySelectorAll('[role=option]')].find(o => o.textContent.trim() === '{label}').click()")


async def team_checks(env, results, theme, cfg):
    install()
    page = env.page
    for w, h in ((1200, 820), (360, 740)):
        t = f"{theme} {w}px"
        await env.size(w, h)
        await env.open(theme, hash="&view=runs", **dict(cfg, runs=[GATE, WORK], run_children={}, run_diffs={}, details={}))
        await page.until("document.querySelectorAll('.rn-run').length === 2", "the runs")
        await page.js("document.querySelector('.rn-run[data-run=run_eeee1]').click()")
        await page.until("document.querySelectorAll('[data-assign-row]').length === 2", "the assignee rows of the gate")
        members = await page.js("[...document.querySelectorAll('[data-member]')].map(m => m.dataset.member + ':' + m.dataset.ready)")
        results[f"{t}: the gate lists the members and which can run"] = members == ["claude:yes", "codex:no", "local:yes"]
        why = await page.js("document.querySelector('[data-member-why=codex]').textContent")
        results[f"{t}: why a member cannot run is text, never markup"] = HOSTILE in why and await page.js("window.__pwned === undefined && !document.querySelector('.rn-team img')")
        results[f"{t}: the problem is said and Approve is held"] = await page.js("document.querySelector('.rn-problems').textContent.includes('assigned to codex, which cannot run')") and await page.js("[...document.querySelectorAll('.rn-approval .rn-actions button')].find(b => b.textContent === 'Approve plan').disabled")
        picks = await page.js("[...document.querySelectorAll('[data-assign-row] .dd-value')].map(s => s.textContent)")
        results[f"{t}: each task shows its member"] = picks == ["claude", "codex (cannot run)"]
        await lib.in_themes(page, results, f"{t}: the gate fits the width", "document.documentElement.scrollWidth <= innerWidth")
        await page.shot(f"team-gate-{w}-{theme}")
        if w == 1200:
            await pick(page, "[data-assign-row=T2]", "local")
            await page.until("![...document.querySelectorAll('.rn-approval .rn-actions button')].find(b => b.textContent === 'Approve plan').disabled", "Approve is free once the owner changed the member")
            await page.js("[...document.querySelectorAll('.rn-approval .rn-actions button')].find(b => b.textContent === 'Approve plan').click()")
            await asyncio.sleep(0.3)
            posted = [c for c in calls() if c.startswith("POST /api/runs/run_eeee1/plan") and "approve" in c]
            results[f"{t}: Approve posts the owner's member"] = len(posted) == 1 and json.loads(posted[0].split("plan ", 1)[1]) == {"action": "approve", "tasks": [{"id": "T1"}, {"id": "T2", "assignee": "local"}]}
        # The working run: who wrote and reviewed what, the joined state, Reassign of the parked task.
        await page.js("document.querySelector('.rn-run[data-run=run_eeee2]').click()")
        await page.until("(document.querySelector('.rn-run-head h2') || {textContent: ''}).textContent.includes('Team at work')", "the working run")
        chips = await page.js("[...document.querySelectorAll('.rn-task [data-who-chip]')].map(c => c.dataset.whoChip + ':' + c.textContent)")
        results[f"{t}: the tree says who wrote and who reviewed each task"] = chips == ["T1:claude", "T2:codex -> local", "T3:local -> claude"]
        results[f"{t}: the Overview shows the run's branch, its order and the owner's commands"] = await page.js("(() => { const j = document.querySelector('.rn-joined'); return !!j && j.textContent.includes('kagent/run_eeee2/joined') && j.querySelector('[data-joined-task=T2]') && j.textContent.includes('gh pr create --base main --head kagent/run_eeee2/joined') && j.textContent.includes('Not joined: T1'); })()")
        await lib.in_themes(page, results, f"{t}: the Overview fits the width", "document.documentElement.scrollWidth <= innerWidth")
        await page.shot(f"team-overview-{w}-{theme}")
        await page.js("[...document.querySelectorAll('[role=tab]')].find(b => b.textContent === 'Plan').click()")
        await page.until("!!document.querySelector('[data-who=T1]')", "the Who column")
        who = await page.js("[...document.querySelectorAll('[data-who]')].map(c => c.dataset.who + ':' + c.firstChild.textContent)")
        results[f"{t}: the Plan tab has a Who column"] = who == ["T1:claude", "T2:codex -> local", "T3:local -> claude"]
        results[f"{t}: a joined task says how it was joined"] = await page.js("document.querySelector('[data-joined=T2]').textContent") == "joined (fast-forward)"
        results[f"{t}: only the parked task can be reassigned"] = await page.js("!!document.querySelector('[data-who=T1] .rn-reassign') && !document.querySelector('[data-who=T2] .rn-reassign') && !document.querySelector('[data-who=T3] .rn-reassign')")
        await open_list(page, "[data-who=T1]")
        results[f"{t}: a member that cannot run is not offered"] = await page.js("[...document.querySelectorAll('[role=option]')].find(o => o.textContent.includes('codex')).getAttribute('aria-disabled') === 'true'")
        await page.js("document.querySelector('[data-who=T1] .dd-trigger').dispatchEvent(new KeyboardEvent('keydown', {key: 'Escape', bubbles: true}))")
        await lib.in_themes(page, results, f"{t}: the Plan tab fits the width", "document.documentElement.scrollWidth <= innerWidth")
        await page.shot(f"team-plan-{w}-{theme}")
        if w == 1200:
            await pick(page, "[data-who=T1]", "local")
            await page.js("[...document.querySelectorAll('[data-who=T1] button')].find(b => b.textContent === 'Reassign').click()")
            await asyncio.sleep(0.3)
            posted = [c for c in calls() if c.startswith("POST /api/runs/run_eeee2/tasks/T1/assign")]
            results[f"{t}: Reassign posts the member"] = len(posted) == 1 and json.loads(posted[0].split("assign ", 1)[1]) == {"member": "local"}
            await page.until("(document.querySelector('[data-who=T1]') || {textContent: ''}).textContent.includes('reassigned: claude -> local')", "the reassignment is shown")
            results[f"{t}: the reassigned task keeps its history on the page"] = True
