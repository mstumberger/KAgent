"""The budget of a definition on Settings -> Workflows (workflows.md section 17.2), a part of test-workflows-web.py: the detail's table (run, each task, the
stall limit, a step's own limit), a definition without a budget shows none, and the form keeps the budget when it saves (it is set in the file);
dark, light, 700 px."""
import asyncio, json
import picker_web_lib as lib

from picker_web_lib import calls

BUDGET = {"run": {"requests": 400, "tokens": 2000000, "minutes": 120}, "task": {"requests": 60, "minutes": 30}, "stall": {"minutes": 15, "repeats": 8}}


async def budget_checks(env, results, theme, S, fresh, put, click, pick, HASH):
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    fresh()
    d = S["defs"]["nightly-check"][0]
    d["budget"] = json.loads(json.dumps(BUDGET))
    d["steps"][1]["budget"] = {"requests": 20}
    await env.open(theme, hash=HASH)
    await page.until("document.querySelectorAll('.pv-nav-item').length >= 4", "the list")
    await pick(page, "nightly-check")
    await page.until("!!document.querySelector('table[aria-label=Budget]')", "the budget table")
    rows = await page.js("[...document.querySelectorAll('table[aria-label=Budget] tbody tr')].map(r => [...r.children].map(c => c.textContent.trim()).join('|'))")
    results[f"{t}: the detail lists the run's and the tasks' limits, the stall limit and a step's own"] = rows == [
        "Run|at most 400 requests, 2000000 tokens, 120 minutes", "Each task|at most 60 requests, 30 minutes", "Stall limit|15 minutes without progress, the same call 8 times in a row", "Step build|at most 20 requests"]
    results[f"{t}: it says where a limit is set and what happens at one"] = "Set in the file" in await page.js("document.querySelector('.wf-table-wrap .hint:last-child').textContent") and "waits for you" in await page.js("document.querySelector('table[aria-label=Budget]').parentElement.textContent")
    await page.shot(f"budget-detail-{theme}")
    await click(page, "Edit")
    await page.until("!!document.querySelector('form.wf-form')", "the form")
    await put(page, "input[aria-label=\"Description\"]", "My nightly dependency check, changed.") if await page.js("!!document.querySelector('input[aria-label=\"Description\"]')") else None
    await click(page, "Save")
    await page.until("!document.querySelector('form.wf-form')", "saved")
    sent = next((json.loads(c.split(" ", 2)[2]) for c in reversed(calls()) if c.startswith("PUT /api/workflows/nightly-check ")), {})
    results[f"{t}: saving the form keeps the budget and a step's limit as they were"] = sent.get("definition", {}).get("budget") == BUDGET and sent["definition"]["steps"][1].get("budget") == {"requests": 20}
    # A definition with no budget has no table.
    await pick(page, "implement-review")
    await asyncio.sleep(0.2)
    results[f"{t}: a definition without a budget shows no budget table"] = await page.js("!document.querySelector('table[aria-label=Budget]')")
    await env.size(700, 500)
    await page.js("window.dispatchEvent(new Event('resize'))")
    await asyncio.sleep(0.2)
    await pick(page, "nightly-check")
    await asyncio.sleep(0.2)
    await lib.in_themes(page, results, f"{t.replace('1200x820', '700x500')}: the budget table fits the narrow width", "document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"budget-narrow-{theme}")
