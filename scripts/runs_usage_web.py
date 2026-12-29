"""Usage and attempts of a run (workflows.md sections 14 and 15): numbers per task and run, "not reported", attempts, Retry (moved from test-runs-web.py)."""
import asyncio
import picker_web_lib as lib

from picker_web_lib import calls
from runs_web_lib import ALL, CFG, HASH, P1, T0, TXT, attempt, run, task, totals, worker

# ---- usage and attempts (workflows.md sections 14 and 15): numbers per task and run, "not reported", attempts, Retry
HOSTILE = "error sending request: connection refused <img src=x onerror=window.__pwned=1>"
R9 = run("run_cccc9", "Counted work", "failed", P1, [
    task("T1", "Counted", "done", round=1, rounds=[{"round": 1, "report": "ok", "verdict": "pass", "findings": []}], workers=[worker("implementer", "w10", 1, T0)], usage=totals(7, 2400, 310, 0.0525, 130, 0, 0),
         attempts=[attempt(1, "done", usage=totals(7, 2400, 310, 0.0525, 130))]),
    task("T2", "Silent", "failed", error="the new attempt failed the same way", usage=totals(None, None, None, None, 5),
         attempts=[attempt(1, "failed", "the provider could not be reached: " + HOSTILE, transient=True), attempt(2, "failed", "the provider could not be reached: connection refused", auto=True, transient=True)]),
    task("T3", "After the silent one", "blocked", dependsOn=["T2"], error="blocked: task T2 did not get done"),
], reason="1 task(s) failed, 1 blocked", usage=totals(9, 2500, 330, 0.0525, 140, 1, 1), plannerUsage=totals(2, 100, 20, None, 9, 0, 2))
CFG3 = dict(CFG, runs=[R9], run_children={}, run_diffs={}, details={})


async def usage_checks(env, results, theme):
    page = env.page
    t = f"{theme} 1200x820"
    await env.size(1200, 820)
    await env.open(theme, hash=HASH, **CFG3)
    await page.until("document.querySelectorAll('.rn-run').length === 1", "the run")
    await page.click_when(".rn-run[data-run=run_cccc9]", ".rn-run[data-run=run_cccc9]", drawn=False)
    await page.until("document.querySelectorAll('.rn-task').length === 3", "its tasks")
    head = await page.js(TXT(".rn-head-usage"))
    results[f"{t}: the run header says what the run used"] = head == "Used: 9 requests, 2500 in / 330 out tokens (1 requests without counts), cost $0.0525 (partial, as reported), 2m 20s"
    keys = await page.js(ALL(".rn-task", "t => t.dataset.task + ':' + [...t.querySelectorAll('[data-usage=task]')].map(k => k.textContent).join()"))
    results[f"{t}: the tree row of a task shows its requests, and nothing where they were not reported"] = keys == ["T1:7 req", "T2:", "T3:"]
    ov = await page.js(ALL(".rn-overview .rn-usage", "p => p.dataset.usage + '|' + p.textContent"))
    results[f"{t}: the Overview has the run total and the planner's share"] = ov == ["run|Run total: 9 requests, 2500 in / 330 out tokens (1 requests without counts), cost $0.0525 (partial, as reported), 2m 20s", "planner|of which the planner: 2 requests, 100 in / 20 out tokens, cost not reported, 9s"]
    await page.shot(f"usage-overview-{theme}")
    await page.js("[...document.querySelectorAll('[role=tab]')].find(b => b.textContent === 'Plan').click()")
    await page.until("!!document.querySelector('.rn-table')", "the plan table")
    used = await page.js(ALL(".rn-table tbody tr", "r => (r.querySelector('.rn-used') || {textContent: ''}).textContent"))
    results[f"{t}: each task shows its usage and 'not reported' is never a zero"] = used == ["7 requests, 2400 in / 310 out tokens, cost $0.0525 (as reported), 2m 10s", "requests not reported, tokens not reported, cost not reported, 5s", ""]
    results[f"{t}: the Plan tab has the run total too"] = (await page.js(TXT(".rn-plan > .rn-usage[data-usage=run]"))).startswith("Run total: 9 requests")
    det = await page.js("[...document.querySelectorAll('.rn-attempts')].map(d => d.dataset.task + ':' + d.open + ':' + d.querySelector('summary').textContent)")
    results[f"{t}: the attempts are collapsed and the summary says how the last one ended"] = det == ["T1:false:1 attempt, the last done", "T2:false:2 attempts, the last failed"]
    await page.click_when(".rn-attempts[data-task=T2] summary", ".rn-attempts[data-task=T2] summary")
    rows = await page.js(ALL(".rn-attempts[data-task=T2] li", "l => l.dataset.attempt + '|' + l.dataset.outcome + '|' + l.querySelector('div').textContent.slice(0, 60)"))
    results[f"{t}: opened, each attempt says who started it and how it ended"] = len(rows) == 2 and rows[0].startswith("1|failed|Attempt 1: failed (transient)") and rows[1].startswith("2|failed|Attempt 2 (started by itself after a transient failur")
    texts = await page.js("({img: document.querySelectorAll('.rn-attempts img').length, pwned: window.__pwned === undefined, shown: document.querySelector('.rn-attempts[data-task=T2] .rn-attempt-reason').textContent})")
    results[f"{t}: a reason from a tool is shown as text, never as markup"] = texts["img"] == 0 and texts["pwned"] and "<img src=x" in texts["shown"]
    await page.shot(f"usage-plan-{theme}")
    retry = await page.js("[...document.querySelectorAll('button')].filter(b => (b.getAttribute('aria-label') || '').startsWith('Retry')).map(b => b.getAttribute('aria-label'))")
    results[f"{t}: only the failed task has a Retry button"] = retry == ["Retry T2"]
    await page.click_when("button[aria-label=\"Retry T2\"]", "button[aria-label=\"Retry T2\"]")
    await page.until("!document.querySelector('button[aria-label=\"Retry T2\"]')", "the retry went through")
    states = await page.js(ALL(".rn-table tbody tr", "r => r.dataset.task + ':' + r.children[1].textContent.trim().split(' ')[0]"))
    results[f"{t}: Retry posts, the task works again and what waited for it is not blocked"] = "POST /api/runs/run_cccc9/tasks/T2/retry {}" in calls() and states[1].startswith("T2:implementing") and states[2] == "T3:waiting" and await page.js(TXT(".rn-state-badge")) == "working"
    again = await page.js("document.querySelector('.rn-attempts[data-task=T2] summary').textContent")
    results[f"{t}: the new attempt is in the list"] = again == "3 attempts, one running"
    unnamed = await page.js("[...document.querySelectorAll('.rn-plan button, .rn-attempts summary')].filter(b => !(b.textContent.trim() || b.getAttribute('aria-label'))).length")
    results[f"{t}: every control of the Plan tab has a name"] = unnamed == 0
    await env.size(700, 500)
    await page.js("window.dispatchEvent(new Event('resize'))")
    await asyncio.sleep(0.2)
    await lib.in_themes(page, results, f"{t.replace('1200x820', '700x500')}: the usage and the attempts fit the narrow width", "document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"usage-narrow-{theme}")
