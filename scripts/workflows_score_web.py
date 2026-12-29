"""The scorecard on Settings -> Workflows (workflows.md section 18), a part of test-workflows-web.py: a table per role with the sample size in every
row, a row under the floor greyed and marked "too few to compare", the filters (workflow, window, split by class) posted to the daemon, an empty state,
Reset behind a confirm, names shown as text, and the hard worker of a definition in the detail and the form. Dark, light, 700 px. The mock answers
`/api/scorecard` from a fixed list of groups and applies the filters it is given the way the daemon does."""
import asyncio, json
from workflows_checks_web import goto
from urllib.parse import parse_qs, urlparse

import picker_web_lib as lib
from picker_web_lib import calls, dd_set

HOSTILE = "<img src=x onerror=window.__pwned=1>"


def group(role, worker, model, tasks, cls=None, **kw):
    g = {"role": role, "worker": worker, "model": model, "class": cls, "tasks": tasks, "tooFew": tasks < 5, "done": tasks, "accepted": 0, "failed": 0, "dropped": 0, "stopped": 0, "firstPass": 0, "rounds": tasks,
         "changesReceived": 0, "passesGiven": 0, "checksRun": 0, "checksFailed": 0, "attempts": tasks, "retries": 0, "autoRetries": 0, "continuedOtherModel": 0, "limitParks": 0, "budgetParks": 0, "stalls": 0,
         "requests": None, "requestsRows": 0, "inputTokens": None, "outputTokens": None, "tokensRows": 0, "seconds": 60 * tasks, "planned": 0, "plannedDone": 0}
    g.update(kw)
    return g


GROUPS = [
    group("planner", "subagent:planner", "p::big", 6, rounds=8, changesReceived=2, planned=20, plannedDone=17, requests=12, requestsRows=6, inputTokens=6000, outputTokens=600, tokensRows=6),
    group("implementer", "subagent:implementer", "p::cheap", 12, rounds=29, firstPass=7, changesReceived=14, checksRun=24, checksFailed=3, retries=2, autoRetries=1, limitParks=1, budgetParks=2, stalls=1, failed=1,
          requests=240, requestsRows=10, inputTokens=100000, outputTokens=20000, tokensRows=10, done=11),
    group("implementer", f"coder:{HOSTILE}", "", 2, cls="hard", firstPass=1),
    group("reviewer", "subagent:reviewer", "", 12, rounds=29, passesGiven=12, changesReceived=14, requests=29, requestsRows=12),
]
S = {"rows": 29, "groups": [], "calls": 0}


def reset_state():
    S.update(rows=29, groups=json.loads(json.dumps(GROUPS)))


def route(method, path, body):
    u = urlparse(lib.PATHQ["v"] if lib.PATHQ.get("v", "").startswith(path) else path)
    if u.path == "/api/scorecard" and method == "GET":
        q = {k: v[0] for k, v in parse_qs(u.query).items()}
        lib.CALLS.append(f"GET /api/scorecard?{u.query}")
        groups = S["groups"]
        if q.get("workflow") == "other":
            groups = [g for g in groups if g["role"] == "reviewer"][:0]
        if q.get("byClass") != "1":
            groups = [dict(g, **{"class": None}) for g in groups]
        else:
            groups = [dict(g, **{"class": g["class"] or "routine"}) for g in groups if g["role"] != "planner"]
        return 200, {"minSamples": 5, "rows": S["rows"], "since": 1764000000, "dropped": 0, "groups": groups, "workflows": ["nightly-check", "other", "plan-implement-review"]}
    if u.path == "/api/scorecard/reset" and method == "POST":
        lib.CALLS.append(f"POST /api/scorecard/reset {json.dumps(body)}")
        if not (body or {}).get("confirm"):
            return 400, {"error": {"code": "invalid_input", "message": "confirm: true is needed"}}
        S.update(rows=0, groups=[])
        return 200, {"ok": True, "removed": 29}
    return None


async def score_checks(env, results, theme, WS, fresh, put, click, pick, HASH):
    if route not in lib.ROUTES:
        lib.ROUTES.insert(0, route)
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    fresh()
    reset_state()
    d = WS["defs"]["nightly-check"][0]
    d["steps"][1]["hard"] = {"worker": {"kind": "subagent", "profile": "general"}, "model": "p::strong"}
    await env.open(theme, hash=HASH)
    await page.until("!!document.querySelector('[data-scorecard]') && document.querySelectorAll('[data-score-row]').length === 4", "the scorecard rows")
    heads = await page.js("[...document.querySelectorAll('[data-scorecard] table')].map(t => t.getAttribute('aria-label'))")
    results[f"{t}: the scorecard has a table per role"] = heads == ["Planners", "Implementers", "Reviewers"]
    sizes = await page.js("[...document.querySelectorAll('[data-score-row]')].map(r => r.dataset.role + ':' + r.querySelector('[data-score-n]').textContent + ':' + !!r.querySelector('[data-score-few]'))")
    results[f"{t}: every row says how many tasks it counts, and only the small one says too few to compare"] = sizes == ["planner:6 plans:false", "implementer:12 tasks:false", "implementer:2 tasks:true", "reviewer:12 tasks:false"]
    imp = await page.js("document.querySelector('[data-score-row][data-worker=\"subagent:implementer\"]').textContent")
    results[f"{t}: the numbers are counts with their rows, never a score"] = all(x in imp for x in ["7 of 12 passed at round 1", "2.4 per task rounds", "3 of 24 required checks failed", "2 retries (1 by itself)", "parks 1 limit, 2 budget, 1 stalled", "24 per task, over 10 of 12 reported"])
    results[f"{t}: a row that did not report requests says so, not zero"] = "not reported" in await page.js("document.querySelector('[data-score-row][data-too-few=true]').textContent")
    await lib.in_themes(page, results, f"{t}: a small row is greyed", "getComputedStyle(document.querySelector('[data-score-row][data-too-few=true] td:nth-child(2)')).opacity === '0.55'")
    results[f"{t}: a worker name with markup is text"] = await page.js("window.__pwned === undefined && document.querySelectorAll('[data-scorecard] img').length === 0")
    hint = await page.js(TXT_HINT)
    results[f"{t}: it says it counts and does not rank, and has no price"] = all(x in hint for x in ["counts, not verdicts", "too few to compare", "No prices"])
    await page.shot(f"score-{theme}")
    await page.js("document.querySelector('input[aria-label=\"Split by class\"]').click()")
    await page.until("document.querySelectorAll('[data-score-class]').length > 0", "split by class")
    results[f"{t}: Split by class asks the daemon for it and shows the class of each row"] = any("byClass=1" in c for c in calls()) and await page.js("document.querySelectorAll('[data-score-row][data-class=hard]').length") == 1
    await page.js("document.querySelector('input[aria-label=\"Split by class\"]').click()")
    await dd_set(page, '[aria-label="Scorecard window"]', '30')
    await asyncio.sleep(0.4)
    results[f"{t}: the window filter is sent"] = any("days=30" in c for c in calls())
    await dd_set(page, '[aria-label="Scorecard workflow"]', 'other')
    await page.until("!!document.querySelector('[data-score-empty]')", "the empty state")
    results[f"{t}: a filter with nothing in it says so"] = "Nothing counted yet for this filter" in await page.js("document.querySelector('[data-score-empty]').textContent") and any("workflow=other" in c for c in calls())
    await page.shot(f"score-empty-{theme}")
    await dd_set(page, '[aria-label="Scorecard workflow"]', '')
    await page.until("document.querySelectorAll('[data-score-row]').length === 4", "rows again")
    # Reset: a confirm first, nothing posted until it is accepted.
    n = len([c for c in calls() if c.startswith("POST /api/scorecard/reset")])
    await page.js("[...document.querySelectorAll('[data-scorecard] button')].find(b => b.textContent === 'Reset the scorecard').click()")
    await asyncio.sleep(0.2)
    results[f"{t}: Reset asks first and posts nothing yet"] = len([c for c in calls() if c.startswith("POST /api/scorecard/reset")]) == n and "29 rows" in await page.js("document.body.textContent")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Cancel') && [...document.querySelectorAll('button')].find(b => b.textContent === 'Cancel').click()")
    await asyncio.sleep(0.2)
    await page.js("[...document.querySelectorAll('[data-scorecard] button')].find(b => b.textContent === 'Reset the scorecard').click()")
    await asyncio.sleep(0.2)
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Reset').click()")
    await page.until("!!document.querySelector('[data-score-empty]')", "empty after reset")
    results[f"{t}: Reset posts the owner's confirm and the card is empty"] = 'POST /api/scorecard/reset {"confirm": true}' in calls()
    # The hard worker of a definition: in the detail and kept by the form.
    await goto(page, "workflows", "document.querySelectorAll('.pv-nav-item').length >= 4")
    await pick(page, "nightly-check")
    notes = await page.js("[...document.querySelectorAll('table[aria-label=Steps] tbody tr')].map(r => r.lastElementChild.textContent)")
    results[f"{t}: the detail says which worker gets the hard tasks"] = any("hard tasks go to general, p::strong" in n for n in notes)
    await click(page, "Edit")
    await page.until("!!document.querySelector('select[aria-label=\"Step 2 worker for hard tasks\"], [aria-label=\"Step 2 worker for hard tasks\"]')", "the hard worker field")
    await click(page, "Save")
    await page.until("!document.querySelector('form.wf-form')", "saved")
    sent = next((json.loads(c.split(" ", 2)[2]) for c in reversed(calls()) if c.startswith("PUT /api/workflows/nightly-check ")), {})
    results[f"{t}: saving the form keeps the hard worker"] = sent.get("definition", {}).get("steps", [{}, {}])[1].get("hard") == {"worker": {"kind": "subagent", "profile": "general"}, "model": "p::strong"}
    await env.size(700, 500)
    await page.js("window.dispatchEvent(new Event('resize'))")
    await asyncio.sleep(0.2)
    await lib.in_themes(page, results, f"{t.replace('1200x820', '700x500')}: the scorecard fits the narrow width", "document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"score-narrow-{theme}")


TXT_HINT = "document.querySelector('[data-scorecard] .ui-card-head .hint').textContent"
