"""What a run ran with and "Re-run with the same pins" (workflows.md section 28), a part of test-runs-web.py: the Pins card of the Overview tab (the short
hashes, the model of each worker, the profiles with the size of their prompts), the button and its reason when something pinned is gone, a run of before
the pins (a sentence and no button), the recorded prompts read on a click and shown as text, and a re-run that opens the new run. The mock answers the
two routes as the daemon does. Dark, light, 700 and 360 px."""
import asyncio, json

import picker_web_lib as lib
from picker_web_lib import calls

P1 = "/home/me/code/acme"
HOSTILE = "<img src=x onerror=window.__pwned=1>"
STEPS = [
    {"id": "build", "role": "implementer", "worker": {"kind": "subagent", "profile": "implementer"}, "model": "p::cheap", "gate": None},
    {"id": "review", "role": "reviewer", "worker": {"kind": "subagent", "profile": "reviewer"}, "model": None, "gate": None},
]
PINS = {"version": 1, "engine": "0.1.0", "definitionHash": "a" * 64, "definitionShort": "a" * 12, "checksHash": "b" * 64, "checksShort": "b" * 12, "checks": 2,
        "profiles": [{"kind": "subagent", "name": "implementer", "hash": "c" * 64, "short": "c" * 12, "model": "", "recorded": True, "withheld": None, "promptChars": 312},
                     {"kind": "subagent", "name": "secretive", "hash": "d" * 64, "short": "d" * 12, "model": "", "recorded": False, "withheld": "the prompt holds an API key: only its hash is recorded", "promptChars": None}],
        "models": [{"who": "implementer", "model": "p::cheap"}, {"who": "reviewer", "model": ""}], "rerunOf": None}
FULL = {"pins": {"profiles": [{"kind": "subagent", "name": "implementer", "subagent": {"prompt": f"You are the implementer. {HOSTILE}", "model": "", "description": "d"}, "withheld": None},
                              {"kind": "subagent", "name": "secretive", "subagent": None, "withheld": "the prompt holds an API key: only its hash is recorded"}]}, "definition": {}}


def run(id, title, pins, rerun):
    return {"id": id, "title": title, "workflow": "two", "project": P1, "state": "done", "reason": "", "ticket": None, "goal": title, "definition": {"name": "two", "description": "d", "steps": STEPS},
            "originSession": None, "runSession": "rs" + id[-1], "planSummary": "", "tasks": [], "questions": [], "messages": [], "plannerSession": None, "rejections": 0,
            "report": "", "createdAt": f"2026-12-04T0{id[-1]}:00:00Z", "updatedAt": f"2026-12-04T0{id[-1]}:30:00Z", "pins": pins, "rerun": rerun}


PINNED = run("run_pppp1", "Pinned run", PINS, {"ok": True, "pinned": True})
OLD = run("run_pppp2", "Old run", None, {"ok": False, "pinned": False, "why": "this run was made before runs recorded their pins: it has no pins to run again"})
GONE = run("run_pppp3", "Gone model", PINS, {"ok": False, "pinned": True, "why": "the model p::cheap (implementer) cannot be used now: the provider p was removed. Nothing is started with another model"})
TXT = lambda sel: f"document.querySelector({json.dumps(sel)}).textContent.trim()"


def install():
    if getattr(lib, "_pins_wrapped", False):
        return
    inner = lib.runs_route

    def wrapped(method, path, body):
        if method == "POST" and path == "/api/runs/run_pppp1/rerun":
            lib.CALLS.append(f"POST {path}")
            new = run("run_pppp9", "Pinned run", dict(PINS, rerunOf="run_pppp1"), {"ok": True, "pinned": True})
            new["state"] = "planning"
            lib.RUNS[new["id"]] = new
            return 201, new
        if method == "GET" and path == "/api/runs/run_pppp1/pins":
            lib.CALLS.append(f"GET {path}")
            return 200, FULL
        return inner(method, path, body)

    lib.runs_route = wrapped
    lib._pins_wrapped = True


async def pins_checks(env, results, theme, cfg):
    install()
    page = env.page
    t = f"{theme} 1200x820"
    await env.size(1200, 820)
    await env.open(theme, hash="&view=runs", **dict(cfg, runs=[PINNED, OLD, GONE], run_children={}, run_diffs={}, details={}))
    await page.until("document.querySelectorAll('.rn-run').length === 3", "the runs")
    await page.js("document.querySelector('.rn-run[data-run=run_pppp1]').click()")
    await page.until("!!document.querySelector('[data-testid=run-pins] table')", "the pins card")
    results[f"{t}: the card shows the short hashes of the workflow and the checks, the program and each worker's model"] = await page.js("""(() => { const c = document.querySelector('[data-testid=run-pins]'); return c.querySelector('[data-pin=definition]').textContent === 'a'.repeat(12) && c.querySelector('[data-pin=definition]').title === 'a'.repeat(64) && c.querySelector('[data-pin=checks]').textContent === 'b'.repeat(12) && c.innerText.includes('KAgent 0.1.0') && c.querySelector('[data-pin-model=implementer]').textContent === 'p::cheap' && c.querySelector('[data-pin-model=reviewer]').textContent.includes("conversation's model"); })()""")
    results[f"{t}: a profile shows its hash and the size of its prompt, and one that was not recorded says why"] = await page.js("""(() => { const c = document.querySelector('[data-testid=run-pins]'); return c.querySelector('[data-pin-profile=implementer]').textContent.includes('prompt of 312 characters') && c.querySelector('[data-pin-profile=secretive]').textContent.includes('not recorded: the prompt holds an API key'); })()""")
    results[f"{t}: the button is on and no prompt is in the page before the owner asks"] = await page.js("!document.querySelector('[data-testid=run-rerun]').disabled && !document.querySelector('[data-testid=run-pins-prompt]') && !document.querySelector('[data-testid=run-rerun-why]')")
    await page.shot(f"pins-{theme}")
    await page.js("document.querySelector('[data-testid=run-pins-open]').click()")
    await page.until("!!document.querySelector('[data-testid=run-pins-prompt]')", "the recorded prompt")
    results[f"{t}: Show the recorded prompts reads its own route and shows the text, never markup"] = "GET /api/runs/run_pppp1/pins" in calls() and await page.js("document.querySelector('[data-testid=run-pins-prompt]').textContent.includes('<img src=x') && window.__pwned === undefined && document.querySelectorAll('[data-testid=run-pins] img').length === 0")
    await page.js("document.querySelector('[data-testid=run-rerun]').click()")
    await page.until("(document.querySelector('.rn-run-head h2') || {textContent: ''}).textContent.includes('Pinned run') && !!document.querySelector('[data-testid=run-pins-of]')", "the new run")
    results[f"{t}: Re-run posts to the rerun route with no body of its own and opens the new run, which says it is a re-run"] = "POST /api/runs/run_pppp1/rerun" in calls() and "run_pppp1" in await page.js(TXT("[data-testid=run-pins-of]"))
    await page.js("document.querySelector('.rn-run[data-run=run_pppp2]').click()")
    await page.until("!!document.querySelector('[data-testid=run-pins-none]')", "the old run")
    results[f"{t}: a run of before the pins says so and has no button"] = "made before runs recorded" in await page.js(TXT("[data-testid=run-pins-none]")) and await page.js("!document.querySelector('[data-testid=run-rerun]')")
    await page.js("document.querySelector('.rn-run[data-run=run_pppp3]').click()")
    await page.until("!!document.querySelector('[data-testid=run-rerun-why]')", "the reason")
    results[f"{t}: when a pinned model is gone the button is off and the reason names it"] = await page.js("document.querySelector('[data-testid=run-rerun]').disabled") and "p::cheap (implementer) cannot be used now" in await page.js(TXT("[data-testid=run-rerun-why]"))
    before = len([c for c in calls() if c.endswith("/rerun")])
    await page.js("document.querySelector('[data-testid=run-rerun]').click()")
    await asyncio.sleep(0.2)
    results[f"{t}: a disabled button sends nothing"] = len([c for c in calls() if c.endswith("/rerun")]) == before
    for w, h in ((700, 500), (360, 600)):
        await env.size(w, h)
        await asyncio.sleep(0.2)
        await lib.in_themes(page, results, f"{t.replace('1200x820', f'{w}x{h}')}: the pins card does not scroll sideways", "document.documentElement.scrollWidth <= innerWidth + 1")
    await page.shot(f"pins-narrow-{theme}")
    await env.size(1200, 820)
