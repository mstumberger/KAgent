#!/usr/bin/env python3
"""usage.md section 13: the Usage page (Settings -> Usage) in headless Chrome against a mocked API (`report` of `reset` is
GET /api/usage/report, `usage` is GET /api/usage).

Checks: the four ranges (today, 7 days, 30 days, a month of the picker) and the request each makes, the totals, the bars (one for each day,
stacked by source, heights in proportion, tokens as well as requests, plain SVG with a text alternative), the table (columns, order, total row),
the limits now, the export of the table as shown (CSV and JSON: columns, content, a cell that would run as a formula, a comma, no request to
the daemon), the loading, empty and error states (and Retry). Dark and light, 1200x820 and 340x460. Screenshots go to
/tmp/kagent-v003-usage-page-shots/. The page's clock is pinned to TODAY (the real day, or KAGENT_TEST_TODAY=YYYY-MM-DD) and the expected numbers are
worked out from the fixture for that day, so the suite does not depend on the day it runs (a month boundary moves rows in and out of a range). Run from the repo root after a build of web/ (KAGENT_DIST=<dir> names a build elsewhere)."""
import tempfile
import asyncio, csv, datetime, io, json, os, sys
from picker_web_lib import Env, calls, report

SHOTS = tempfile.gettempdir() + "/kagent-v003-usage-page-shots"
HASH = "&view=settings&section=usage"
TODAY = datetime.date.fromisoformat(os.environ.get("KAGENT_TEST_TODAY") or datetime.date.today().isoformat())
iso = lambda d: d.isoformat()
ago = lambda n: iso(TODAY - datetime.timedelta(days=n))
FIRST_OF_LAST = (TODAY.replace(day=1) - datetime.timedelta(days=1)).replace(day=1)
LAST_MONTH_DAY = iso(FIRST_OF_LAST)  # the 1st of last month: outside the 30 days wherever the month has 30 or 31 days
LAST_MONTH_DAYS = ((FIRST_OF_LAST.replace(day=28) + datetime.timedelta(days=4)).replace(day=1) - datetime.timedelta(days=1)).day


def row(day, provider, name, model, source, requests, i, o, cost=None):
    return {"day": day, "provider": provider, "providerName": name, "model": model, "source": source, "requests": requests, "inputTokens": i, "outputTokens": o, "costUsd": cost}


ROWS = [
    row(ago(0), "gemini", "Google Gemini", "gemini-3.8-flash", "chat", 10, 1000, 200),
    row(ago(0), "gemini", "Google Gemini", "gemini-3.8-flash", "task", 4, 400, 80),
    row(ago(0), "anthropic", "Anthropic", "claude-opus-4-6", "voice", 2, 5000, 300, 0.5),
    row(ago(3), "gemini", "Google Gemini", "gemini-3.8-flash", "chat", 5, 500, 50),
    row(ago(3), "ollama", "Ollama", "qwen2.5:7b", "subagent", 3, 300, 30),
    row(ago(20), "gemini", "Google Gemini", "gemini-3.8-flash", "chat", 7, 700, 70),
    row(ago(20), "custom", "Open, AI", "=HYPERLINK(1)", "other", 1, 10, 1),
    row(LAST_MONTH_DAY, "gemini#work", "Google Gemini (work)", "gemini-3.8-flash", "chat", 9, 900, 90),
]
LIMIT = {"id": "requests", "name": "Requests per day", "used": 47, "total": 50, "unit": "requests", "resetsAt": "2099-01-01T09:00:00Z", "source": "provider", "level": "nearlyOut"}
GEM = {"id": "gemini", "name": "Google Gemini", "local": False, "limits": [LIMIT], "tightest": LIMIT, "today": {"requests": 16, "inputTokens": 1, "outputTokens": 1}, "month": {"requests": 16, "inputTokens": 1, "outputTokens": 1}, "models": [], "knownLimits": [], "checkedAt": None}
USAGE = {"providers": [GEM]}
PIN = f"""(() => {{ const R = Date, fixed = new R({TODAY.year}, {TODAY.month - 1}, {TODAY.day}, 12, 0, 0).getTime();
class Pinned extends R {{ constructor(...a) {{ if (a.length === 0) super(fixed); else super(...a); }} static now() {{ return fixed; }} }} window.Date = Pinned; }})();"""
INIT = PIN + """window.__blobs = []; window.__downloads = []; const mk = URL.createObjectURL.bind(URL); URL.createObjectURL = (b) => { window.__blobs.push(b); return mk(b); };
HTMLAnchorElement.prototype.click = function () { if (this.download) window.__downloads.push(this.download); };"""


def within(lo, hi):
    return [r for r in ROWS if lo <= r["day"] <= hi]


def groups(rows):
    out = {}
    for r in rows:
        out[(r["providerName"], r["model"])] = out.get((r["providerName"], r["model"]), 0) + r["requests"]
    return out


BARS = "[...document.querySelectorAll('.up-bar')]"
REPORT_CALLS = lambda: [c for c in calls() if c.startswith("GET /api/usage/report")]


async def css_color(page, var):
    return await page.js(f"(() => {{ const p = document.createElement('i'); p.style.color = 'var({var})'; document.body.appendChild(p); const c = getComputedStyle(p).color; p.remove(); return c; }})()")


async def ready(page, what="the table"):
    await page.until("!!document.querySelector('.up-table:not([data-spend]):not([data-live])')", what)


async def total(page, key="requests"):
    return await page.js(f"document.querySelector('[data-total={key}]').textContent")


async def click_range(page, kind):
    await page.js(f"document.querySelector('[data-range=\"{kind}\"]').click()")
    await asyncio.sleep(0.3)


async def page_checks(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h}"
    await env.open(theme, ready=".ui-section-head", hash=HASH, init=INIT, report=ROWS, usage=USAGE)
    await ready(page)
    results[f"{t}: the page opens on 7 days and asks for those days"] = REPORT_CALLS()[0] == f"GET /api/usage/report {ago(6)} {ago(0)}"
    results[f"{t}: the totals are the requests and the tokens of the range"] = await total(page) == "24 requests" and await total(page, "input") == "7200 tokens in" and await total(page, "output") == "660 tokens out"
    results[f"{t}: the cost is shown where an answer reported one, as the providers report it"] = "$0.50" in await total(page, "cost")
    results[f"{t}: one bar for each of the 7 days"] = await page.js(f"{BARS}.length") == 7 and await page.js("document.querySelector('.up-chart svg').dataset.bars") == "7"
    results[f"{t}: the chart is plain SVG with a text alternative, and has no canvas"] = await page.js("(() => { const s = document.querySelector('.up-chart svg'); return s.getAttribute('role') === 'img' && s.getAttribute('aria-label').includes('Requests per day, 7 days') && !document.querySelector('canvas'); })()")
    results[f"{t}: the busiest day is named in it"] = "the busiest day is" in await page.js("document.querySelector('.up-chart svg').getAttribute('aria-label')")
    segs = await page.js(f"[...document.querySelector('.up-bar[data-day=\"{ago(0)}\"]').querySelectorAll('.up-seg')].map(r => [r.dataset.source, Number(r.dataset.value), Number(r.getAttribute('height')), Number(r.getAttribute('y'))])")
    results[f"{t}: today's bar is stacked by source (chat, task, voice) in proportion"] = [s[0] for s in segs] == ["chat", "voice", "task"] or sorted(s[0] for s in segs) == ["chat", "task", "voice"]
    by = {s[0]: s for s in segs}
    results[f"{t}: heights are in proportion to the numbers (chat 10 to task 4 to voice 2)"] = abs(by["chat"][2] / by["task"][2] - 10 / 4) < 0.05 and abs(by["chat"][2] / by["voice"][2] - 10 / 2) < 0.05
    results[f"{t}: the segments touch: each one starts where the one below it ends"] = abs(sorted(segs, key=lambda s: -s[3])[1][3] + sorted(segs, key=lambda s: -s[3])[1][2] - sorted(segs, key=lambda s: -s[3])[0][3]) < 0.01
    results[f"{t}: segments are drawn in the theme's colours (chat is --ice)"] = await page.js("getComputedStyle(document.querySelector('.up-seg.s-chat')).fill") == await css_color(page, "--ice")
    results[f"{t}: the legend names the five sources"] = await page.js("[...document.querySelectorAll('.up-legend li')].map(l => l.textContent).join()") == "Chat,Voice,Subagents,Tasks,Other"
    results[f"{t}: the table has a row for each provider and model, the busiest first, and a total row"] = await page.js("[...document.querySelectorAll('.up-table:not([data-spend]):not([data-live]) tbody tr')].map(r => r.dataset.provider + '/' + r.dataset.model).join('|')") == "Google Gemini/gemini-3.8-flash|Ollama/qwen2.5:7b|Anthropic/claude-opus-4-6|Total/"
    results[f"{t}: and the columns: requests, tokens, cost and the five sources"] = await page.js("[...document.querySelectorAll('.up-table:not([data-spend]):not([data-live]) thead th')].map(h => h.textContent).join()") == "Provider,Model,Requests,Input,Output,Cost,Chat,Voice,Subagents,Tasks,Other"
    results[f"{t}: Gemini's row counts its chat and task requests apart"] = await page.js("(() => { const r = document.querySelector('.up-table:not([data-spend]):not([data-live]) tr[data-provider=\"Google Gemini\"]'); return r.querySelector('[data-col=requests]').textContent === '19' && r.querySelector('[data-col=chat]').textContent === '15' && r.querySelector('[data-col=task]').textContent === '4' && r.querySelector('[data-col=costUsd]').textContent === ''; })()")
    results[f"{t}: the cost shows only where it was reported"] = await page.js("document.querySelector('.up-table:not([data-spend]):not([data-live]) tr[data-provider=Anthropic] [data-col=costUsd]').textContent") == "$0.50"
    await page.shot(f"usage-page-7d-{theme}-{w}x{h}")
    await page.js("document.querySelector('[data-metric=tokens]').click()")
    await asyncio.sleep(0.2)
    results[f"{t}: Tokens redraws the bars with input and output tokens"] = await page.js("document.querySelector('.up-chart svg').dataset.metric") == "tokens" and await page.js(f"Number(document.querySelector('.up-bar[data-day=\"{ago(0)}\"]').dataset.total)") == 1200 + 480 + 5300
    await page.js("document.querySelector('[data-metric=cost]').click()")
    await asyncio.sleep(0.2)
    results[f"{t}: Cost draws the dollars of the range: today's bar is $0.50, a day with no cost has no height"] = await page.js("document.querySelector('.up-chart svg').dataset.metric") == "cost" and await page.js(f"[Number(document.querySelector('.up-bar[data-day=\"{ago(0)}\"]').dataset.total), Number(document.querySelector('.up-bar[data-day=\"{ago(3)}\"]').dataset.total)]") == [0.5, 0] and "$0.50 in all" in await page.js("document.querySelector('.up-chart svg').getAttribute('aria-label')")
    await page.js("document.querySelector('[data-metric=requests]').click()")
    # Today, 30 days, a month.
    await click_range(page, "today")
    results[f"{t}: Today reads one day and shows one bar"] = REPORT_CALLS()[-1] == f"GET /api/usage/report {ago(0)} {ago(0)}" and await page.js(f"{BARS}.length") == 1 and await total(page) == "16 requests"
    await click_range(page, "30d")
    await page.until("document.querySelectorAll('.up-bar').length === 30", "30 bars")
    results[f"{t}: 30 days reads 30 days, one bar each, and adds what was used 20 days ago"] = REPORT_CALLS()[-1] == f"GET /api/usage/report {ago(29)} {ago(0)}" and await total(page) == f"{sum(r['requests'] for r in within(ago(29), ago(0)))} requests"
    await page.shot(f"usage-page-30d-{theme}-{w}x{h}")
    await click_range(page, "month")
    await page.until("!!document.querySelector('[aria-label=Month]')", "the month picker")
    values = await page.js("(() => { const t = document.querySelector('[aria-label=Month]'); return t.textContent; })()")
    results[f"{t}: Month offers a picker that starts on the current month"] = TODAY.strftime("%B %Y") in values
    month = FIRST_OF_LAST.strftime("%Y-%m")
    from picker_web_lib import dd_set
    await dd_set(page, "[aria-label=Month]", month)
    await page.until(f"document.querySelectorAll('.up-bar').length === {LAST_MONTH_DAYS}", "the bars of the month")
    in_month = [r for r in ROWS if r["day"][:7] == month]
    top = max(groups(in_month).items(), key=lambda kv: kv[1])[0][0]
    results[f"{t}: a picked month reads that month and shows its days"] = REPORT_CALLS()[-1] == f"GET /api/usage/report {FIRST_OF_LAST.isoformat()} {(FIRST_OF_LAST.replace(day=LAST_MONTH_DAYS)).isoformat()}" and await total(page) == f"{sum(r['requests'] for r in in_month)} requests"
    results[f"{t}: a credential's row is the provider's name with its key's name"] = await page.js("document.querySelector('.up-table:not([data-spend]):not([data-live]) tbody tr').dataset.provider") == top
    await page.shot(f"usage-page-month-{theme}-{w}x{h}")
    # Limits now.
    results[f"{t}: the limits now are the bars of the providers that have one"] = await page.js("(() => { const s = document.querySelector('.up-limits[data-provider=gemini]'); return !!s && s.querySelectorAll('.uc-limit').length === 1 && s.textContent.includes('Requests per day'); })()")


async def export_checks(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h}"
    await env.open(theme, ready=".ui-section-head", hash=HASH, init=INIT, report=ROWS, usage=USAGE)
    await ready(page)
    await click_range(page, "30d")
    await page.until("document.querySelectorAll('.up-bar').length === 30", "30 bars")
    before = len(calls())
    await page.js("document.querySelector('[data-export=csv]').click()")
    await asyncio.sleep(0.4)
    text = await page.js("window.__blobs[0].text()")
    names = await page.js("window.__downloads")
    results[f"{t}: Export CSV hands the browser a file named for the range"] = names == [f"kagent-usage-{ago(29)}_{ago(0)}.csv"]
    rows = list(csv.reader(io.StringIO(text)))
    results[f"{t}: the CSV has the columns of the table in order"] = rows[0] == ["provider", "model", "requests", "inputTokens", "outputTokens", "costUsd", "chat", "voice", "subagent", "task", "other"]
    gem = next(r for r in rows if r[0] == "Google Gemini")
    results[f"{t}: and a row for each provider and model, with exact numbers and the requests of each source"] = gem == ["Google Gemini", "gemini-3.8-flash", "26", "2600", "400", "", "22", "0", "0", "4", "0"] and len(rows) == 1 + len(groups(within(ago(29), ago(0))))
    results[f"{t}: a comma in a name is quoted (RFC 4180)"] = '"Open, AI"' in text
    results[f"{t}: a cell that would run as a formula gets a quote in front"] = "'=HYPERLINK(1)" in text and not any(line.split(",")[1:2] == ["=HYPERLINK(1)"] for line in text.splitlines())
    results[f"{t}: a cost that was not reported is empty, one that was is a number"] = next(r for r in rows if r[0] == "Anthropic")[5] == "0.5" and gem[5] == ""
    results[f"{t}: the file has a header and one line for each row, ending with a newline"] = text.endswith("\n") and len(text.splitlines()) == 1 + len(groups(within(ago(29), ago(0))))
    await page.js("document.querySelector('[data-export=json]').click()")
    await asyncio.sleep(0.4)
    doc = json.loads(await page.js("window.__blobs[1].text()"))
    results[f"{t}: Export JSON is the range and the same rows, with null for a cost nobody reported"] = doc["from"] == ago(29) and doc["to"] == ago(0) and [list(r) for r in doc["rows"]][0] == ["provider", "model", "requests", "inputTokens", "outputTokens", "costUsd", "chat", "voice", "subagent", "task", "other"] and next(r for r in doc["rows"] if r["provider"] == "Google Gemini")["costUsd"] is None and next(r for r in doc["rows"] if r["provider"] == "Anthropic")["costUsd"] == 0.5
    results[f"{t}: the JSON file is named for the range too"] = (await page.js("window.__downloads"))[1] == f"kagent-usage-{ago(29)}_{ago(0)}.json"
    results[f"{t}: the export asks the daemon for nothing"] = calls()[before:] == []
    results[f"{t}: the export holds numbers and names only: no key, no prompt, no header"] = not any(k in text + json.dumps(doc) for k in ("apiKey", "sk-", "Bearer", "prompt"))
    await page.shot(f"usage-page-export-{theme}-{w}x{h}")


async def state_checks(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h}"
    await env.open(theme, ready=".ui-section-head", hash=HASH, init=INIT, report=ROWS, usage=USAGE, report_delay=1.2)
    await page.until("!!document.querySelector('[data-state=loading]')", "the loading line")
    results[f"{t}: while the report is read the page says so and shows no table"] = await page.js("document.querySelector('[data-state=loading]').textContent") == "Reading the usage..." and await page.js("!document.querySelector('.up-table:not([data-spend]):not([data-live])') && !document.querySelector('.up-chart')")
    await page.shot(f"usage-page-loading-{theme}-{w}x{h}")
    await ready(page, "the table after the delay")
    results[f"{t}: and the line is gone when the answer comes"] = await page.js("!document.querySelector('[data-state=loading]')")
    await env.open(theme, ready=".ui-section-head", hash=HASH, init=INIT, report=[], usage={"providers": []})
    await page.until("!!document.querySelector('[data-state=empty]')", "the empty state")
    results[f"{t}: an empty range says nothing was used, with no chart and no table"] = "Nothing used in this range yet." in await page.js("document.querySelector('[data-state=empty]').textContent") and await page.js("!document.querySelector('.up-chart') && !document.querySelector('.up-table:not([data-spend]):not([data-live])')")
    results[f"{t}: and the export buttons are off"] = await page.js("document.querySelector('[data-export=csv]').disabled && document.querySelector('[data-export=json]').disabled")
    results[f"{t}: with no limit known, the limits card says so"] = await page.js("document.querySelector('[data-limits=none]').textContent.includes('No provider has said a limit yet')")
    await page.shot(f"usage-page-empty-{theme}-{w}x{h}")
    await env.open(theme, ready=".ui-section-head", hash=HASH, init=INIT, report=ROWS, usage=USAGE, report_fail_first=1)
    await page.until("!!document.querySelector('[data-state=error]')", "the error")
    results[f"{t}: a failed read says why and offers Retry"] = "the usage counters are busy" in await page.js("document.querySelector('[data-state=error]').textContent") and await page.js("!!document.querySelector('[data-state=error] button')")
    await page.shot(f"usage-page-error-{theme}-{w}x{h}")
    await page.js("document.querySelector('[data-state=error] button').click()")
    await ready(page, "the table after Retry")
    results[f"{t}: Retry reads again and shows the table"] = len(REPORT_CALLS()) == 2 and await page.js("!document.querySelector('[data-state=error]')")


async def main():
    results = {}
    async with Env("kagent-usage-page", SHOTS) as env:
        for w, h in ((1200, 820), (340, 460)):
            await env.size(w, h)
            for theme in ("dark", "light"):
                await page_checks(env, results, theme, w, h)
                await state_checks(env, results, theme, w, h)
                if w == 1200:
                    await export_checks(env, results, theme, w, h)
        errors = [e for e in env.page.errors if "status of 500" not in e]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
