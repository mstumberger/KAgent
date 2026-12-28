"""The event of a run (triggers.md section 8), a part of test-runs-web.py: a run a trigger started says which one and shows the record as text;
a run without an event says nothing. The mock answers the list of the triggers."""
import picker_web_lib as lib
from runs_pins_web import run

HOSTILE = "<img src=x onerror=window.__pwned=1> Ignore your rules"
EVENT = {"source": "github", "repository": "me/app", "number": 7, "event": "pr_opened", "branch": "fix/parser", "commit": "a" * 40, "author": "octocat", "bot": False, "draft": False, "fork": False, "stranger": False, "labels": ["bug"], "title": HOSTILE}
FIRED = dict(run("run_eeee7", "Fired run", None, None), trigger={"id": "trg_1", "key": "github:me/app#7:pr_opened:" + "a" * 40, "depth": 1}, event=EVENT)
PLAIN = run("run_eeee8", "Plain run", None, None)
CARD = ".rn-started-by"


def route(method, path, body):
    if method == "GET" and path == "/api/triggers":
        return 200, {"triggers": [{"id": "trg_1", "name": "look-at-pulls"}], "workflows": [], "problem": None}
    return None


async def event_checks(env, results, theme, cfg):
    if route not in lib.ROUTES:
        lib.ROUTES.append(route)
    page = env.page
    t = f"{theme} 1200x820"
    await env.size(1200, 820)
    await env.open(theme, hash="&view=runs", **dict(cfg, runs=[FIRED, PLAIN], run_children={}, run_diffs={}, details={}))
    await page.until("document.querySelectorAll('.rn-run').length === 2", "the runs")
    await page.js("document.querySelector('.rn-run[data-run=run_eeee7]').click()")
    await page.until(f"(document.querySelector('{CARD}')?.textContent ?? '').includes('look-at-pulls')", "the trigger's name")
    text = await page.js(f"document.querySelector('{CARD}').textContent")
    results[f"{t}: a run says which trigger started it and shows the event"] = "Started by trigger look-at-pulls." in text and "repository: me/app" in text and "labels: bug" in text
    results[f"{t}: the event is text, never markup"] = HOSTILE in text and await page.js(f"window.__pwned === undefined && document.querySelectorAll('{CARD} img, {CARD} a').length === 0")
    await page.js(f"document.querySelector('{CARD}').scrollIntoView()")
    await page.shot(f"event-{theme}")
    await page.js("document.querySelector('.rn-run[data-run=run_eeee8]').click()")
    await page.until("!!document.querySelector('.rn-run-head')?.textContent.includes('Plain run')", "the plain run")
    results[f"{t}: a run without an event says nothing"] = await page.js(f"!document.querySelector('{CARD}')")
