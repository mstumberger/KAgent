#!/usr/bin/env python3
"""The Backtest page (workflows.md section 32): "Add to a set" on a run that ended, the sets with their revisions, the start form (never the
planner, a budget is needed, the disk line, the worktree tick), the facts side by side ("not reported" for what was not reported, "n of m pairs",
"too few to compare"), Continue, Stop, the check commands, "Include backtests" on the scorecard and the free-space setting. The mock is a
stand-in for the daemon's routes. Dark and light at 1200x820, 700x500 narrow.

Run from the repo root with KAGENT_DIST set to a build of web/ (`npx vite build --outDir <dir>`); screenshots go to /tmp/kagent-backtest-shots/."""
import tempfile
import asyncio, json, sys
import picker_web_lib as lib
from picker_web_lib import Env, calls, report

P1 = "/home/me/code/kagent"
T0 = "2026-12-01T09:00:00Z"
HOSTILE = "<img src=x onerror=window.__pwned=1>"
STEPS = [
    {"id": "build", "role": "implementer", "worker": {"kind": "subagent", "profile": "implementer"}, "model": None, "gate": None},
    {"id": "review", "role": "reviewer", "worker": {"kind": "subagent", "profile": "reviewer"}, "model": None, "gate": None},
]
WORKFLOWS = [{"name": "implement-review", "description": "One implementer, one reviewer.", "shipped": True, "steps": STEPS}]


def run(id, title, state="done"):
    return {"id": id, "title": title, "workflow": "implement-review", "project": P1, "state": state, "reason": "", "ticket": None, "goal": title,
            "definition": {"name": "implement-review", "description": "d", "steps": STEPS}, "originSession": None, "runSession": "rs" + id[-1], "planSummary": "", "tasks": [], "questions": [], "messages": [],
            "plannerSession": None, "rejections": 0, "report": "", "createdAt": T0, "updatedAt": T0}


RUNS = [run("run_one1", "Add the health route"), run("run_two2", "Rename " + HOSTILE), run("run_rep3", "Replay of health")]
NUMBERS = lambda **kw: {**{k: None for k in ("outcome", "rounds", "firstPass", "checksFailed", "attempts", "requests", "tokens", "seconds")}, **kw}
FACTS = {"lines": [{"source": "run_one1", "replay": "run_rep3", "task": "T1", "role": "implementer",
                    "before": NUMBERS(outcome="done", rounds=2, firstPass=0, checksFailed=1, attempts=2, requests=14, tokens=9000, seconds=120),
                    "after": NUMBERS(outcome="done", rounds=1, firstPass=1, attempts=1, seconds=60)}],
         "totals": [{"role": "implementer", "metric": "rounds", "before": 2, "after": 1, "pairs": 1, "missing": 1, "tooFew": True},
                    {"role": "implementer", "metric": "requests", "before": None, "after": None, "pairs": 0, "missing": 2, "tooFew": True}]}
STATE = {}


def reset_state():
    STATE.update(sets={"health": [{"name": "health", "revision": 1, "createdAt": T0, "note": "", "runs": [{"run": r, "workflow": "implement-review", "base": "c" * 40, "definitionHash": "d", "goalHash": "g"} for r in ("run_one1", "run_two2")]}]},
                 backtests={}, scorecard=[])


def backtest(state="waiting_disk", **kw):
    b = {"id": "bt_00000001", "set": "health", "revision": 1, "variant": {"models": {"implementer": "acme::alpha"}, "profiles": {}}, "budget": {"requests": 40}, "removeWorktrees": True, "state": state,
         "items": [{"source": "run_one1", "replay": None, "state": "queued", "why": "", "kept": []}, {"source": "run_two2", "replay": None, "state": "queued", "why": "", "kept": []}],
         "disk": {"freeGb": 42, "needGb": 60}, "pendingChecks": [], "reason": "", "createdAt": T0, "updatedAt": T0}
    b.update(kw)
    return b


def detail(b):
    return {"backtest": b, "facts": FACTS, "titles": {r["id"]: r["title"] for r in RUNS}, "minSamples": 5}


def route(method, path, body):
    err = lambda s, c, m: (s, {"error": {"code": c, "message": m}})
    sets, backtests = STATE["sets"], STATE["backtests"]
    if path == "/api/workflows" and method == "GET":
        return 200, {"workflows": WORKFLOWS, "invalid": [], "workers": {"subagent": ["implementer", "reviewer", "general"], "coder": [{"name": "claude-edit", "mode": "edit"}]}}
    if path == "/api/scorecard" and method == "GET":
        lib.CALLS.append(f"GET /api/scorecard?{lib.QUERY['v']}")
        return 200, {"minSamples": 5, "rows": 0, "since": None, "dropped": 0, "groups": [], "workflows": []}
    if path.startswith("/api/evalsets") or path.startswith("/api/backtests"):
        if method == "POST":
            lib.CALLS.append(f"POST {path} {json.dumps(body)}")
        if method == "DELETE" and path.startswith("/api/evalsets/"):
            lib.CALLS.append(f"DELETE {path}")
            if any(b["state"] not in ("done", "stopped") for b in backtests.values()):
                return err(409, "conflict", "a backtest of the set health is open")
            del sets[path.split("/")[3]]
            for b in backtests.values():
                b["setDeleted"] = True
            return 200, {"ok": True}
        parts = path.split("/")[2:]
        if parts == ["evalsets"] and method == "GET":
            return 200, {"sets": [{"name": n, "revision": r[-1]["revision"], "runs": len(r[-1]["runs"]), "note": "", "createdAt": T0} for n, r in sets.items()]}
        if parts == ["evalsets"]:
            if body["add"] == ["run_two2"]:
                return err(409, "conflict", "run_two2 cannot join: it has no recorded plan")
            sets[body["name"]] = [{"name": body["name"], "revision": 1, "createdAt": T0, "note": "", "runs": [{"run": r, "workflow": "implement-review", "base": "a" * 40} for r in body["add"]]}]
            return 201, sets[body["name"]][0]
        if parts[0] == "evalsets" and len(parts) == 2:
            return 200, {"name": parts[1], "revisions": sets[parts[1]], "checkoutBytes": 3 * 1048576, "freeGb": 141, "minFreeGb": 60}
        if parts[0] == "evalsets" and parts[2] == "revisions":
            last = sets[parts[1]][-1]
            runs = [r for r in last["runs"] if r["run"] not in body.get("remove", [])] + [{"run": r, "workflow": "implement-review", "base": "a" * 40} for r in body.get("add", [])]
            sets[parts[1]].append(dict(last, revision=last["revision"] + 1, runs=runs))
            return 201, sets[parts[1]][-1]
        if parts == ["backtests"] and method == "GET":
            return 200, {"backtests": list(backtests.values())}
        if parts == ["backtests"]:
            backtests["bt_00000001"] = backtest()
            return 201, detail(backtests["bt_00000001"])
        b = backtests.get(parts[1])
        if not b:
            return err(404, "not_found", f"no backtest '{parts[1]}'")
        what = "/".join(parts[2:])
        if what == "continue":
            b.update(state="awaiting_checks", disk=None, pendingChecks=[{"name": "unit", "argv": ["cargo", "test"], "cwd": None, "timeout": 600, "env": [], "required": True, "hash": "h" * 64, "files": []}])
        elif what == "checks/approve":
            b.update(state="running", pendingChecks=[])
            b["items"][0].update(state="done", replay="run_rep3")
            b["items"][1].update(state="unavailable", why="the recorded base commit is not in the repository any more", kept=["T1: it has changes that are not committed"])
        elif what == "stop":
            b.update(state="stopped")
        return 200, detail(b)
    return None


lib.ROUTES.insert(0, route)
FILL = """(sel, v) => { const e = document.querySelector(sel); const set = Object.getOwnPropertyDescriptor(e.constructor.prototype, 'value').set; set.call(e, v); e.dispatchEvent(new Event('input', {bubbles: true})); }"""
BUTTON = lambda scope, text: f"[...document.querySelectorAll({json.dumps(scope + ' button')})].find(b => b.textContent === {json.dumps(text)})"


def cfg():
    return dict(runs=RUNS, workflows=WORKFLOWS, run_children={}, run_diffs={}, details={}, projects=[{"path": P1, "name": "kagent", "agentsMd": True}], dirs={P1})


async def page_checks(env, results, theme):
    page, t = env.page, f"{theme} 1200x820"
    await env.size(1200, 820)
    reset_state()
    await env.open(theme, hash="&view=runs", **cfg())
    await page.until("document.querySelectorAll('.rn-run').length === 3", "the runs")
    # Add to a set, on the page of a run that ended.
    await page.js("[...document.querySelectorAll('.rn-run')].find(r => r.textContent.includes('Rename')).click()")
    await page.until("!!document.querySelector('[data-add-to-set]')", "Add to a set")
    await page.js(f"({FILL})('input[aria-label=\"Name of the new set\"]', 'other')")
    await page.js(f"{BUTTON('[data-add-to-set]', 'Add to a set')}.click()")
    await page.until("!!document.querySelector('[data-add-to-set] [role=alert]')", "the refusal")
    results[f"{t}: a run that cannot join says why"] = "no recorded plan" in await page.js("document.querySelector('[data-add-to-set] [role=alert]').textContent")
    await page.js("[...document.querySelectorAll('.rn-head button')].find(b => b.textContent === 'Backtest').click()")
    await page.until("!!document.querySelector('[data-set=health]')", "the sets")
    await page.js("document.querySelector('[data-set=health]').click()")
    await page.until("!!document.querySelector('form[aria-label=\"Start a backtest\"]')", "the start form")
    text = await page.js("document.querySelector('.bt-page').innerText")
    results[f"{t}: the disk line says the size of a checkout, that builds come on top and the floor"] = all(x in text for x in ["about 3.0 MB", "build output comes on top", "141 GB are free", "60 GB"])
    results[f"{t}: a title with markup is text"] = await page.js("window.__pwned === undefined && document.querySelectorAll('.bt-page img').length === 0") and "<img src=x" in text
    results[f"{t}: there is no choice for the planner"] = await page.js("document.querySelectorAll('[aria-label*=planner]').length === 0")
    start = BUTTON("form[aria-label=\"Start a backtest\"]", "Start backtest")
    results[f"{t}: the worktrees are removed by default"] = await page.js("document.querySelector('form[aria-label=\"Start a backtest\"] input[type=checkbox]').checked")
    await page.js(f"({FILL})('input[aria-label=\"Model of the implementer\"]', 'acme::alpha')")
    results[f"{t}: without a budget Start is off"] = await page.js(f"{start}.disabled")
    await page.js(f"({FILL})('input[aria-label=\"requests for each replay\"]', '40')")
    await page.shot(f"backtest-form-{theme}")
    await page.js(f"{start}.click()")
    await page.until("!!document.querySelector('[data-backtest]')", "the backtest")
    posted = next((json.loads(c.split(" ", 2)[2]) for c in calls() if c.startswith("POST /api/backtests ")), {})
    results[f"{t}: Start posts the set, the variant, the budget and the tick"] = posted == {"set": "health", "variant": {"models": {"implementer": "acme::alpha"}, "profiles": {}}, "budget": {"requests": 40}, "removeWorktrees": True}
    view = await page.js("document.querySelector('[data-backtest]').innerText")
    results[f"{t}: under the floor it says what it read, what it needs and offers Continue"] = "60 GB" in view and "42 GB" in view and await page.js(f"!!{BUTTON('[data-backtest]', 'Continue')}")
    cells = await page.js("Object.fromEntries([...document.querySelectorAll('[data-side=replay] td[data-metric]')].map(c => [c.dataset.metric, c.textContent]))")
    results[f"{t}: what was not reported says so, never 0"] = cells["requests"] == "not reported" and cells["tokens"] == "not reported" and cells["checksFailed"] == "not reported" and cells["rounds"] == "1" and cells["seconds"] == "1.0"
    totals = await page.js("Object.fromEntries([...document.querySelectorAll('[data-total]')].map(r => [r.dataset.total, [...r.querySelectorAll('td')].map(c => c.textContent)]))")
    results[f"{t}: the totals say how many pairs they are of and that they are too few"] = totals["implementer/rounds"] == ["2", "1", "1 of 2 pairs, too few to compare"] and totals["implementer/requests"][:2] == ["not reported", "not reported"]
    lower = (await page.js("document.querySelector('.bt-page table').closest('.cmp').innerText")).lower()
    results[f"{t}: no winner, score, rank or price"] = not any(w in lower for w in ("winner", "rank", "better", "worse", "$"))
    await page.js(f"{BUTTON('[data-backtest]', 'Continue')}.click()")
    await page.until("!!document.querySelector('[data-backtest] .rn-checks-card')", "the check commands")
    results[f"{t}: the check commands are shown verbatim"] = "cargo test" in await page.js("document.querySelector('[data-backtest] .rn-check-argv').textContent")
    await page.js(f"{BUTTON('[data-backtest]', 'Approve and start')}.click()")
    await page.until("!!document.querySelector('[data-item=run_two2][data-state=unavailable]')", "the items")
    results[f"{t}: Approve posts exactly the hashes"] = f'POST /api/backtests/bt_00000001/checks/approve {{"hashes": ["{"h" * 64}"]}}' in calls()
    items = await page.js("document.querySelector('.bt-items[aria-label=Replays]').innerText")
    results[f"{t}: a replay that cannot be made says why and a kept worktree is listed"] = "not in the repository" in items and "A worktree was kept" in items and "Open the replay" in items
    await page.shot(f"backtest-view-{theme}")
    await page.js(f"{BUTTON('[data-backtest]', 'Stop backtest')}.click()")
    await page.until("document.querySelector('[data-backtest] .rn-state-badge').textContent === 'stopped'", "stopped")
    results[f"{t}: Stop posts once"] = calls().count("POST /api/backtests/bt_00000001/stop {}") == 1
    await page.js("document.querySelector('button[aria-label^=\"Remove Add the health\"]').click()")
    await page.until("document.querySelectorAll('[data-set-run]').length === 1", "a new revision")
    results[f"{t}: removing a run makes a new revision and the old one stays"] = 'POST /api/evalsets/health/revisions {"remove": ["run_one1"]}' in calls() and "Revision 1" in await page.js("document.querySelector('.bt-revisions').textContent")
    # Delete the set: asked first; Cancel does nothing; then it is gone and the finished backtest says so.
    delete = BUTTON(".bt-page", "Delete set")
    await page.js(f"{delete}.click()")
    await page.until("!!document.querySelector('.ui-confirm-backdrop')", "the question")
    await page.shot(f"backtest-delete-{theme}")
    await page.js(f"{BUTTON('.ui-confirm-backdrop', 'Cancel')}.click()")
    await asyncio.sleep(0.2)
    results[f"{t}: deleting a set asks first and Cancel sends nothing"] = not any(c.startswith("DELETE ") for c in calls()) and await page.js("!document.querySelector('.ui-confirm-backdrop')")
    await page.js(f"{delete}.click()")
    await page.until("!!document.querySelector('.ui-confirm-backdrop')", "the question")
    await page.js(f"{BUTTON('.ui-confirm-backdrop', 'Delete')}.click()")
    await page.until("!document.querySelector('[data-set=health]')", "the set is gone")
    results[f"{t}: Delete removes the set once"] = calls().count("DELETE /api/evalsets/health") == 1
    await page.js("document.querySelector('[data-bt=bt_00000001]').click()")
    await page.until("!!document.querySelector('[data-set-deleted]')", "what the backtest says")
    results[f"{t}: a backtest of a deleted set says so and keeps its facts"] = await page.js("!!document.querySelector('[data-backtest] table')")
    await env.size(700, 500)
    await page.js("window.dispatchEvent(new Event('resize'))")
    await asyncio.sleep(0.3)
    results[f"{theme} 700x500: the tables scroll inside themselves and the page does not"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"backtest-narrow-{theme}")


async def settings_checks(env, results, theme):
    page, t = env.page, f"{theme} 1200x820"
    await env.size(1200, 820)
    reset_state()
    lib.daemon("PUT", "/api/settings", {"workflows": {"backtest": {"minFreeGb": 60}}})
    await env.open(theme, hash="&view=settings&section=workflow-scorecard")
    await page.until("!!document.querySelector('#backtest input') && !!document.querySelector('[aria-label=\"Include backtests\"]')", "the cards")
    results[f"{t}: the floor is 60 GB until changed"] = await page.js("document.querySelector('#backtest input').value") == "60"
    results[f"{t}: the scorecard leaves backtests out until ticked"] = await page.js("!document.querySelector('[aria-label=\"Include backtests\"]').checked") and not any("backtests=1" in c for c in calls())
    await page.js("document.querySelector('[aria-label=\"Include backtests\"]').click()")
    await asyncio.sleep(0.4)
    results[f"{t}: Include backtests asks the daemon for them"] = any("backtests=1" in c for c in calls())
    save = BUTTON("#backtest", "Save")
    await page.js(f"({FILL})('#backtest input', '5')")
    await asyncio.sleep(0.2)
    results[f"{t}: a floor out of range says why and Save is off"] = await page.js(f"{save}.disabled") and "between 10 and 500" in await page.js("document.querySelector('#backtest').textContent")
    await page.js(f"({FILL})('#backtest input', '80')")
    await page.until(f"!{save}.disabled", "Save")
    await page.js(f"{save}.click()")
    await asyncio.sleep(0.5)
    status, raw, _ = lib.daemon("GET", "/api/state")
    saved = ((json.loads(raw).get("settings") or {}).get("workflows") or {}).get("backtest") if status == 200 else None
    results[f"{t}: the daemon keeps the new floor"] = saved == {"minFreeGb": 80}
    await page.shot(f"backtest-settings-{theme}")


async def main():
    results = {}
    async with Env("kagent-backtest", tempfile.gettempdir() + "/kagent-backtest-shots") as env:
        for theme in ("dark", "light"):
            await page_checks(env, results, theme)
            await settings_checks(env, results, theme)
        errors = [e for e in env.page.errors if not ("status of 409" in e and "/api/evalsets" in e)]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
