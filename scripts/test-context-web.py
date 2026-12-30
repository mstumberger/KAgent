#!/usr/bin/env python3
"""context.md section 3: the context ring of the composer and its card, in headless Chrome against a mocked API.

`GET /api/sessions/s1/context` and `POST /api/sessions/s1/compact` are this suite's routes; `contextUsage` events come through the
fake event socket. Checks: the ring's fill and level (under where compaction runs, from there, from 95 % of the window), the card's
rows (plan, session, tokens with the cache parts and reasoning), the bar's segments and the legend (percentages of the window, "<1 %",
the number format), the compaction line and the estimate line, an event that updates the open card, "Compact conversation" (its
POST and the read after it), Escape. Dark and light, 1200x820. On a large window the bar shows the share of what is used (under 15 %),
with the two-way switch under it. The detail (every part opens
into its items) is in context_web_lib.py, leaving things out in context_leave_web_lib.py. Screenshots go to /tmp/kagent-context-shots/. Run from the repo root
after a build of web/ (KAGENT_DIST=<dir> names a build elsewhere; KAGENT_TEST_STUB=1 answers the daemon routes with the stand-in)."""
import tempfile
import asyncio, json, sys
from picker_web_lib import ROUTES, Env, report
from picker_fixtures_web_lib import QUERY
from context_web_lib import DETAIL_STATE, detail_checks, detail_of, item as context_item
from context_leave_web_lib import leave_checks, route as leave_route

SHOTS = tempfile.gettempdir() + "/kagent-context-shots"
STATE = {"view": None, "compacts": 0, "reads": 0}


def part(pid, label, tokens):
    return {"id": pid, "label": label, "chars": tokens * 3, "tokens": tokens}


def view(used=82_500, window=200_000, compact_at=160_000, measured=True, parts=None, **kw):
    v = {"sessionId": "s1", "model": "deepseek::deepseek-flash", "window": window, "compactAt": compact_at, "used": used, "measured": measured,
         "parts": parts if parts is not None else [part("system", "System prompt", 25_600), part("tools", "Tools", 55_300), part("messages", "Messages", 1_600)],
         "tools": 17, "messages": 12, "last": {"input": used, "cached": used, "output": 1000, "reasoning": 581} if measured else None,
         "total": {"requests": 3, "input": 84_900, "cached": 84_900, "output": 1_000, "reasoning": 581, "costUsd": None}, "at": "2026-12-07T22:00:00Z"}
    v.update(kw)
    return v


def route(method, path, body):
    if path == "/api/sessions/s1/context" and method == "GET":
        if "detail=1" in QUERY["v"]:
            DETAIL_STATE["reads"] += 1
            return 200, dict(STATE["view"], **detail_of(DETAIL_STATE["kind"]))
        STATE["reads"] += 1
        return 200, STATE["view"]
    if path == "/api/sessions/s1/compact" and method == "POST":
        STATE["compacts"] += 1
        STATE["view"] = view(used=30_000, measured=False, parts=[part("summary", "Summary", 2_000), part("tools", "Tools", 28_000)])
        return 200, {"summary": "S", "keptMessages": 2}
    return None


ROUTES.append(route)
ROUTES.append(leave_route)

RING = "(() => { const b = document.querySelector('.cx-ring'); return b ? {level: b.dataset.level, fraction: Number(b.dataset.fraction), label: b.getAttribute('aria-label')} : null; })()"
CARD = """(() => { const c = document.querySelector('.cx-card'); if (!c) return null;
  const row = (r) => c.querySelector(`[data-row=${r}] .cx-val`)?.textContent.replace(/\\s+/g, ' ').trim();
  return {plan: row('plan'), session: row('session'), tokens: [...c.querySelectorAll('[data-row=tokens] .cx-val > span')].map(s => s.textContent.replace(/\\s+/g, ' ').trim()).join(' '), total: c.querySelector('[data-total]')?.textContent, window: c.querySelector('.cx-total .cx-dim')?.textContent,
    legend: [...c.querySelectorAll('.cx-legend li')].map(li => [li.dataset.part, li.querySelector('.cx-name').textContent, li.querySelector('.cx-pct').textContent, li.querySelector('.cx-num').textContent]),
    segments: [...c.querySelectorAll('.cx-seg')].map(s => [s.dataset.part, parseFloat(s.style.width).toFixed(1), getComputedStyle(s).backgroundColor]),
    compactAt: c.querySelector('[data-compact-at]')?.textContent || null, estimated: !!c.querySelector('[data-estimated]'),
    compact: c.querySelector('.cx-action')?.textContent, compactDisabled: !!c.querySelector('.cx-action')?.disabled}; })()"""


BAR = """(() => { const b = document.querySelector('.cx-card .cx-bar'); return {bar: b.getBoundingClientRect().width, height: b.getBoundingClientRect().height,
  px: [...b.children].map(s => s.getBoundingClientRect().width), switch: [...document.querySelectorAll('.cx-scale button')].map(x => [x.textContent, x.getAttribute('aria-pressed')])}; })()"""


async def emit(page, usage):
    await page.js("window.__emit(" + json.dumps({"type": "contextUsage", "sessionId": "s1", "usage": usage}) + ")")


def limit_view():
    """GET /api/usage with a limit on DeepSeek (usage.md section 3)."""
    lim = {"id": "requests", "name": "Requests per day", "used": 47, "total": 50, "unit": "requests", "resetsAt": None, "source": "provider", "level": "nearlyOut"}
    t = {"requests": 0, "inputTokens": 0, "outputTokens": 0}
    return {"providers": [{"id": "deepseek", "name": "DeepSeek", "local": False, "limits": [lim], "tightest": lim, "today": t, "month": t, "models": [], "knownLimits": [], "checkedAt": None}]}


async def checks(env, results, theme):
    page = env.page
    t = theme
    STATE.update(view=view(), compacts=0, reads=0)
    await env.open(theme, ready=".cx-ring", usage=limit_view())
    await page.until("!!document.querySelector('.cx-ring')", "the ring")
    await page.until(f"{RING}.fraction > 0", "the view was read")
    r = await page.js(RING)
    results[f"{t}: the ring is filled with used / window, below where compaction runs"] = r["level"] == "fine" and abs(r["fraction"] - 0.41) < 0.01 and r["label"] == "Context: 41 % of 200K"
    results[f"{t}: the view is read when the conversation opens"] = STATE["reads"] >= 1

    await page.click(".cx-ring")
    await page.until("!!document.querySelector('.cx-card .cx')", "the card")
    c = await page.js(CARD)
    await page.shot(f"{t}-card")
    results[f"{t}: plan row is the provider's tightest limit"] = c["plan"] == "Requests per day 47 / 50"
    results[f"{t}: session row counts requests when no cost was reported"] = c["session"] == "3 requests"
    results[f"{t}: tokens row with cached and reasoning"] = c["tokens"] == "↑ 84.9K (84.9K read from cache) ↓ 1.0K (581 reasoning)"
    results[f"{t}: total and window"] = (c["total"], c["window"]) == ("41 %", "200K")
    results[f"{t}: legend: labels, percentages of the window, <1 %"] = c["legend"] == [["system", "System prompt", "13 %", "25.6K"], ["tools", "Tools (17)", "28 %", "55.3K"], ["messages", "Messages", "<1 %", "1.6K"]]
    widths = {s[0]: float(s[1]) for s in c["segments"]}
    results[f"{t}: the bar has one segment per part, by share of the window"] = list(widths) == ["system", "tools", "messages"] and all(abs(widths[k] - w) < 0.06 for k, w in (("system", 12.8), ("tools", 27.65), ("messages", 0.8)))
    results[f"{t}: each part has its own colour"] = len({s[2] for s in c["segments"]}) == 3
    results[f"{t}: where it compacts, and no estimate line for a measured view"] = c["compactAt"] == "Compacts at 160K" and not c["estimated"]

    # A small context on a large window: a share of the window is a sliver of the bar, so it shows the share of what is used.
    seven = [part(i, i, n) for i, n in (("system", 2_400), ("tools", 4_800), ("summary", 200), ("messages", 800), ("toolIo", 500), ("reasoning", 200), ("notes", 100))]
    await emit(page, view(used=9_000, window=1_000_000, parts=seven))
    await page.until("document.querySelector('.cx-total .cx-dim')?.textContent === '1M'", "the large window")
    b = await page.js(BAR)
    results[f"{t}: under 15 % of the window the parts fill the 8 px bar"] = b["height"] == 8 and abs(sum(b["px"]) - b["bar"]) < 1 and min(b["px"]) >= 1
    results[f"{t}: under 15 % the switch stands on 'of what is used'"] = b["switch"] == [["of the window", "false"], ["of what is used", "true"]]
    await page.shot(f"{t}-large-window")
    await page.js("[...document.querySelectorAll('.cx-scale button')].find(x => x.textContent === 'of the window').click()")
    await page.until("document.querySelector('.cx-scale button').getAttribute('aria-pressed') === 'true'", "the share of the window")
    b = await page.js(BAR)
    results[f"{t}: 'of the window' draws each part's share of the window"] = abs(sum(b["px"]) / b["bar"] - 0.009) < 0.002
    c = await page.js(CARD)
    results[f"{t}: the legend's percentages stay of the window in both"] = [l[2] for l in c["legend"]] == ["<1 %"] * 7
    await emit(page, view(used=150_000, window=1_000_000, parts=[part("system", "System prompt", 150_000)]))
    await page.until("document.querySelector('[data-total]')?.textContent === '15 %'", "15 %")
    results[f"{t}: the owner's choice stays when the view changes"] = (await page.js(BAR))["switch"][0][1] == "true"
    await emit(page, view(used=3_000, window=0, compact_at=0, parts=[part("system", "System prompt", 3_000)]))
    await page.until("document.querySelector('.cx-total .cx-dim')?.textContent === 'window not known'", "an unknown window")
    results[f"{t}: no switch with an unknown window"] = (await page.js(BAR))["switch"] == []
    await page.click(".cx-ring")
    await page.key("Escape", "Escape", 27)
    await page.until("!document.querySelector('.cx-card')", "the card closed")
    STATE["view"] = view(used=150_000, window=1_000_000, parts=[part("system", "System prompt", 150_000)])
    await page.click(".cx-ring")
    await page.until("document.querySelector('.cx-total .cx-dim')?.textContent === '1M'", "the card at 15 %")
    results[f"{t}: from 15 % of the window the switch starts on 'of the window'"] = (await page.js(BAR))["switch"] == [["of the window", "true"], ["of what is used", "false"]]
    STATE["view"] = view()
    await emit(page, view())
    await page.until("document.querySelector('.cx-total .cx-dim')?.textContent === '200K'", "the first view again")

    # An event of the open conversation updates the ring and the open card (context.md section 2).
    await page.js("window.__emit(" + json.dumps({"type": "contextUsage", "sessionId": "s1", "usage": view(used=170_000)}) + ")")
    await page.until(f"{RING}.level === 'close'", "the ring after the event")
    c = await page.js(CARD)
    results[f"{t}: from where compaction runs the ring is amber"] = (await page.js(RING))["level"] == "close" and c["total"] == "85 %"
    await page.js("window.__emit(" + json.dumps({"type": "contextUsage", "sessionId": "s1", "usage": view(used=195_000)}) + ")")
    await page.until(f"{RING}.level === 'bad'", "the ring near the end of the window")
    results[f"{t}: from 95 % of the window it is red"] = True
    await page.js("window.__emit(" + json.dumps({"type": "contextUsage", "sessionId": "other", "usage": dict(view(used=1_000), sessionId="other")}) + ")")
    await asyncio.sleep(0.2)
    results[f"{t}: another conversation's event does not move this ring"] = (await page.js(RING))["level"] == "bad"
    await page.shot(f"{t}-card-near-full")

    # The number format (context.md section 3).
    fmt = view(used=2_335_516, window=4_000_000, compact_at=0, parts=[part("system", "System prompt", 999), part("tools", "Tools", 1_000), part("summary", "Summary", 99_950), part("toolIo", "Tool calls and results", 1_234_567), part("reasoning", "Reasoning", 1_000_000)])
    await page.js("window.__emit(" + json.dumps({"type": "contextUsage", "sessionId": "s1", "usage": fmt}) + ")")
    await page.until("document.querySelector('.cx-total .cx-dim')?.textContent === '4M'", "the formatted view")
    c = await page.js(CARD)
    results[f"{t}: numbers: 999, 1.0K, 100K, 1.2M, 1M, window 4M"] = [l[3] for l in c["legend"]] == ["999", "1.0K", "100K", "1.2M", "1M"]
    results[f"{t}: no compaction line when it never compacts"] = c["compactAt"] is None

    # Compact conversation: the POST, then the view is read again (an estimate now).
    STATE["view"] = view()
    reads = STATE["reads"]
    await page.js("[...document.querySelectorAll('.cx-action')].find(b => b.textContent === 'Compact conversation').click()")
    await page.until("!!document.querySelector('.cx-card [data-estimated]')", "the estimate after the compaction")
    c = await page.js(CARD)
    results[f"{t}: Compact conversation posts once and reads the view again"] = STATE["compacts"] == 1 and STATE["reads"] > reads
    results[f"{t}: after it: the summary part and the estimate line"] = c["legend"][0][0] == "summary" and c["estimated"]
    await page.shot(f"{t}-after-compact")

    # Escape closes the card.
    await page.key("Escape", "Escape", 27)
    await page.until("!document.querySelector('.cx-card')", "the card closed")
    results[f"{t}: Escape closes the card"] = True

    await detail_checks(env, results, theme, STATE, view, part, emit)
    await leave_checks(env, results, theme, STATE, view, part, emit)


async def main():
    results = {}
    async with Env("kagent-context", SHOTS) as env:
        await env.size(1200, 820)
        for theme in ("dark", "light"):
            await checks(env, results, theme)
        errors = list(env.page.errors)
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
