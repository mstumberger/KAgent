"""The protected paths of a run (workflows.md section 31.5), a part of test-runs-web.py: the card with each pattern, who gave it and when, the
field that adds one while the run goes, a refusal in words, no control that removes one, and no field on a run that ended. The mock answers the
route as the daemon does. Dark and light at 1200x820, and 360 px."""
import asyncio, json

import picker_web_lib as lib
from picker_web_lib import calls
from runs_pins_web import TXT, run

AT = "2026-12-27T09:00:00Z"
HOSTILE = "<img src=x onerror=window.__pwned=1>"
LIVE = dict(run("run_pppp4", "Guarded run", None, None), state="working", protected=[{"pattern": "scripts/gate.sh", "by": "definition", "at": AT}, {"pattern": HOSTILE, "by": "definition", "at": AT}])
ENDED = dict(run("run_pppp5", "Ended run", None, None), protected=[{"pattern": "tests/**", "by": "owner", "at": AT}])
BARE = run("run_pppp6", "Bare run", None, None)
CARD = "[data-testid=run-protect]"


def install():
    if getattr(lib, "_protect_wrapped", False):
        return
    inner = lib.runs_route

    def wrapped(method, path, body):
        if method == "POST" and path == "/api/runs/run_pppp4/protect":
            lib.CALLS.append(f"POST {path} {json.dumps(body)}")
            if any(p.startswith("/") for p in body["patterns"]):
                return 400, {"error": {"code": "bad_request", "message": "protect[0]: '/etc' must be a path inside the project"}}
            r = lib.RUNS["run_pppp4"]
            r["protected"] = r["protected"] + [{"pattern": p, "by": "owner", "at": AT} for p in body["patterns"]]
            return 200, r
        return inner(method, path, body)

    lib.runs_route = wrapped
    lib._protect_wrapped = True


async def typed(page, text):
    await page.js("""((v) => { const i = document.querySelector('input[aria-label="Protect another path"]'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, v); i.dispatchEvent(new Event('input', {bubbles: true})); })(%s)""" % json.dumps(text))
    await page.until("!document.querySelector('[data-testid=run-protect] button[type=submit]').disabled", "Protect is on")
    await page.js("document.querySelector('[data-testid=run-protect] button[type=submit]').click()")


async def protect_checks(env, results, theme, cfg):
    install()
    page = env.page
    t = f"{theme} 1200x820"
    await env.size(1200, 820)
    await env.open(theme, hash="&view=runs", **dict(cfg, runs=[json.loads(json.dumps(LIVE)), ENDED, BARE], run_children={}, run_diffs={}, details={}))
    await page.until("document.querySelectorAll('.rn-run').length === 3", "the runs")
    await page.js("document.querySelector('.rn-run[data-run=run_pppp4]').click()")
    await page.until(f"!!document.querySelector('{CARD} li[data-protected]')", "the card")
    row = await page.js(TXT(f"{CARD} li[data-protected='scripts/gate.sh']"))
    results[f"{t}: Protected paths lists a pattern, that it is from the workflow, and when"] = row.startswith("scripts/gate.sh from the workflow, ") and len(row) > len("scripts/gate.sh from the workflow, ")
    results[f"{t}: a pattern is text, never markup"] = await page.js(f"window.__pwned === undefined && document.querySelectorAll('{CARD} img').length === 0")
    results[f"{t}: Protect is off while the field is empty"] = await page.js(f"document.querySelector('{CARD} button[type=submit]').disabled")
    await typed(page, " tests/** ")
    await page.until(f"!!document.querySelector('{CARD} li[data-protected=\"tests/**\"]')", "the added path")
    results[f"{t}: a path is added while the run goes, sent trimmed, shown as added by you, and the field is empty again"] = 'POST /api/runs/run_pppp4/protect {"patterns": ["tests/**"]}' in calls() and "added by you" in await page.js(TXT(f"{CARD} li[data-protected='tests/**']")) and await page.js("document.querySelector('input[aria-label=\"Protect another path\"]').value") == ""
    await page.shot(f"protect-{theme}")
    await typed(page, "/etc")
    await page.until("!!document.querySelector('.rn-error')", "the refusal")
    results[f"{t}: a refused path says why, keeps what was typed and adds nothing"] = "must be a path inside the project" in await page.js(TXT(".rn-error")) and await page.js("document.querySelector('input[aria-label=\"Protect another path\"]').value") == "/etc" and await page.js(f"document.querySelectorAll('{CARD} li[data-protected]').length") == 3
    results[f"{t}: no control removes a protection, and the card says so"] = await page.js(f"[...document.querySelectorAll('{CARD} button')].map(b => b.textContent)") == ["Protect"] and "They are never removed from a run." in await page.js(TXT(CARD))
    results[f"{t}: the card says what it does not protect"] = "protect files, not build folders" in await page.js(TXT(f"{CARD} details"))
    await env.size(360, 600)
    await asyncio.sleep(0.2)
    await lib.in_themes(page, results, f"{theme} 360x600: the card does not scroll sideways", "document.documentElement.scrollWidth <= innerWidth + 1")
    await env.size(1200, 820)
    await page.js("document.querySelector('.rn-run[data-run=run_pppp5]').click()")
    await page.until(f"!!document.querySelector('{CARD} li[data-protected=\"tests/**\"]') && document.querySelectorAll('{CARD} li[data-protected]').length === 1", "the ended run")
    results[f"{t}: a run that ended shows its protections and has no field"] = await page.js(f"!document.querySelector('{CARD} form')")
    await page.js("document.querySelector('.rn-run[data-run=run_pppp6]').click()")
    await page.until("!!document.querySelector('.rn-run-head')?.textContent.includes('Bare run')", "the bare run")
    results[f"{t}: a run that ended without protections has no card"] = await page.js(f"!document.querySelector('{CARD}')")
