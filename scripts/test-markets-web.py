#!/usr/bin/env python3
"""Market watch in the window (docs/specs/markets.md section 10), in headless Chrome against a mocked API.

The mock and the page driver are picker_web_lib.py; this suite adds the `/api/markets` routes to it (its `ROUTES` hook), so no daemon is asked and nothing is
fetched. Checks: the Markets tab of Alerts (off message, the watchlist with price, change, delayed and stale marks and a sparkline, the events with
their urgency, the filters, the evidence of an event with its sources as links) and Settings -> Markets (the switch, the boundary, the watchlist, the
feeds with their terms and Test, the stock key, thresholds, the urgency table, delivery, the model switches). Dark and light at 1200x820, and 700x500; screenshots go to
/tmp/kagent-v003-markets-web-shots/. Run from the repo root with KAGENT_DIST set to a build of web/ (`npx vite build --outDir <dir>`) and the two port variables."""
import asyncio, json, re, sys, time, urllib.parse
import picker_web_lib as lib
from picker_web_lib import Env, calls, report

NOW = int(time.time())
HASH_ALERTS = "&view=alerts"
HASH_SET = "&view=settings&section=markets"
FEEDS = [
    {"id": "fed-press", "name": "Federal Reserve press releases", "url": "https://www.federalreserve.gov/feeds/press_all.xml", "kind": "central_bank", "note": "Published by the Federal Reserve Board; public information.", "enabled": True, "custom": False, "lastFetch": NOW - 60, "lastOk": NOW - 60, "failures": 0, "error": "", "items": 20, "title": "FRB"},
    {"id": "decrypt", "name": "Decrypt", "url": "https://decrypt.co/feed", "kind": "crypto", "note": "Published RSS feed; headline and link only.", "enabled": True, "custom": False, "lastFetch": NOW - 90, "lastOk": 0, "failures": 2, "error": "the feed answered 503 Service Unavailable", "items": 0, "title": ""},
]
ASSETS = [
    {"ticker": "BTC", "name": "Bitcoin", "aliases": [], "class": "crypto", "price": 59654.9, "changePct": -2.5, "ts": NOW - 20, "source": "Kraken", "delayed": False, "stale": False, "note": "", "spark": [60.0 + i * (1 if i % 3 else -2) for i in range(30)]},
    {"ticker": "NVDA", "name": "Nvidia", "aliases": ["nvidia"], "class": "stock", "price": 183.41, "changePct": 2.9, "ts": NOW - 3600, "source": "Alpha Vantage", "delayed": True, "stale": False, "note": "delayed: close of 2026-11-27", "spark": []},
    {"ticker": "ETH", "name": "Ethereum", "aliases": [], "class": "crypto", "price": None, "changePct": None, "ts": None, "source": "", "delayed": False, "stale": True, "note": "", "spark": []},
]


def ev(i, title, urgency, assets, kind="news", types=(), sources=2):
    srcs = [{"feed": f"f{n}", "feedName": f"Feed {n}", "link": f"https://news{n}.example/story-{i}", "title": title, "ts": NOW - 600 + n * 60} for n in range(sources)]
    return {"id": f"ev_{i}", "title": title, "firstTs": NOW - 600, "lastTs": NOW - 60, "sources": srcs, "sourceCount": sources, "assets": assets, "tags": ["hack"] if "hack" in types else [], "types": list(types),
            "urgency": urgency, "rule": "severe", "why": f"rule \"severe\": a severe type of event, reported by two or more sources ({sources} sources)", "numbers": ["Tape: BTC -3.0 % in the last hour; its normal hourly move is 0.6 %: an unusual move."] if assets else [],
            "kind": kind, "held": False, "details": "x"}


EVENTS = [ev(1, "Exchange XYZ halts withdrawals after hack", "now", ["BTC"], types=("hack", "exchange_failure")), ev(2, "Nvidia unveils a new chip", "soon", ["NVDA"], sources=1), ev(3, "BTC fell 9.0 % in 1 h", "now", ["BTC"], kind="price", sources=1), ev(4, "Fed holds rates steady", "digest", [], types=("rates",))]
STATE = {}


def reset_state(enabled=True, assets=None, key=False):
    STATE.update(enabled=enabled, assets=[dict(a) for a in (ASSETS if assets is None else assets)], key=key, feeds=[dict(f) for f in FEEDS], test={"ok": True, "title": "Mine", "items": 3, "newest": "Fed holds rates"})
    lib.STUB["settings"].pop("markets", None)
    lib.STUB["settings"]["markets"] = {"enabled": enabled}


def state():
    s = lib.STUB["settings"]["markets"]
    feeds = [dict(f, enabled=f["id"] not in s.get("feeds", {}).get("disabled", [])) for f in STATE["feeds"]]
    feeds += [dict(id=c["id"], name=c["name"], url=c["url"], kind=c["kind"], note="your own feed", enabled=True, custom=True, lastFetch=0, lastOk=0, failures=0, error="", items=0, title="") for c in s.get("feeds", {}).get("custom", [])]
    return {"enabled": s.get("enabled", False), "now": NOW, "quiet": False, "feeds": feeds, "activeFeeds": len(feeds), "stocksKey": {"configured": STATE["key"]}, "events24h": 4, "assets": len(STATE["assets"]),
            "types": ["exchange_failure", "hack", "rates", "earnings", "other"], "model": {"local": True, "cloudHeadlines": False, "available": True},
            "sources": [{"name": "Kraken", "class": "crypto", "delayed": False, "ready": True, "failures": 0, "error": "", "budget": {"perMin": 20, "perDay": None}, "usedToday": 0},
                        {"name": "Alpha Vantage", "class": "stock", "delayed": True, "ready": STATE["key"], "failures": 0, "error": "", "budget": {"perMin": 1, "perDay": 25}, "usedToday": 3}]}


def route(method, path, body):
    if not path.startswith(("/api/markets", "/api/settings")):
        return None
    if path == "/api/markets" and method == "GET":
        return 200, state()
    if path == "/api/markets/watchlist" and method == "GET":
        lib.CALLS.append("GET /api/markets/watchlist")
        return 200, {"assets": STATE["assets"]}
    if path == "/api/markets/watchlist" and method == "PUT":
        lib.CALLS.append(f"PUT {path} {json.dumps(body, sort_keys=True)}")
        tickers = [a["ticker"].strip().upper() for a in body["assets"]]
        if len(set(tickers)) != len(tickers):
            return 400, {"error": {"code": "invalid_input", "message": "BTC is on the list twice"}}
        STATE["assets"] = [dict(ASSETS[2], ticker=a["ticker"].strip().upper(), name=a.get("name", ""), aliases=a.get("aliases", []), **{"class": a["class"]}) for a in body["assets"]]
        return 200, {"assets": STATE["assets"]}
    if path == "/api/markets/events" and method == "GET":
        q = urllib.parse.parse_qs(lib.QUERY["v"])
        lib.CALLS.append(f"GET /api/markets/events?{lib.QUERY['v']}")
        out = [e for e in EVENTS if (not q.get("urgency") or e["urgency"] == q["urgency"][0]) and (not q.get("asset") or q["asset"][0] in e["assets"]) and (not q.get("type") or q["type"][0] == e["kind"] or q["type"][0] in e["types"])]
        return 200, {"events": out}
    if path == "/api/markets/feeds/test" and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body, sort_keys=True)}")
        return 200, STATE["test"]
    if path == "/api/markets/stocks-key" and method == "PUT":
        lib.CALLS.append("PUT /api/markets/stocks-key")
        STATE["key"] = True
        return 200, {"configured": True}
    if path == "/api/markets/stocks-key" and method == "DELETE":
        lib.CALLS.append("DELETE /api/markets/stocks-key")
        STATE["key"] = False
        return 204, {}
    if path == "/api/settings" and method == "PUT" and "markets" in (body or {}):
        lib.CALLS.append(f"PUT /api/settings {json.dumps(body, sort_keys=True)}")
        rules = body["markets"].get("rules")
        if rules and any(r["urgency"] == "now" and not r.get("price") and (r.get("minSources") or 0) < 2 for r in rules):
            return 400, {"error": {"code": "invalid_input", "message": "markets: rule \"x\": a \"now\" rule needs a price condition, or severe types and at least 2 sources"}}
        lib.merge(lib.STUB["settings"]["markets"], body["markets"])
        return 200, lib.STUB["settings"]
    return None


lib.ROUTES.append(route)
FORBIDDEN = re.compile(r"\b(will|should buy|should sell|safe|guaranteed)\b", re.I)


async def pick(page, trigger_js, value):
    """Open a themed dropdown the way a pointer does (its click ignores `detail` 0) and choose `value`."""
    await page.js(f"{trigger_js}.dispatchEvent(new MouseEvent('click', {{bubbles: true, detail: 1}}))")
    await page.until(f"!![...document.querySelectorAll('[role=option]')].find(o => o.textContent.trim() === '{value}')", f"the option {value}")
    await page.js(f"[...document.querySelectorAll('[role=option]')].find(o => o.textContent.trim() === '{value}').click()")


async def go(env, theme, w, h, hash, **kw):
    reset_state(**kw)
    await env.size(w, h)
    await env.open(theme, hash=hash)


async def tab_checks(env, results, theme):
    page = env.page
    t = f"{theme} 1200x820"
    await go(env, theme, 1200, 820, HASH_ALERTS, enabled=False)
    await page.until("!!document.querySelector('.mk-tabs')", "the tab strip")
    results[f"{t}: the Alerts view has the tabs Alerts and Markets, Alerts selected"] = await page.js("[...document.querySelectorAll('.mk-tabs button')].map(b => b.textContent + ':' + b.getAttribute('aria-selected')).join()") == "Alerts:true,Markets:false"
    await page.js("document.querySelector('.mk-tabs [data-tab=markets]').click()")
    await page.until("!!document.querySelector('[data-testid=markets-off]')", "the off message")
    results[f"{t}: off: the tab says so, names Settings -> Markets, and asks for no watchlist"] = "Market watch is off" in await page.js("document.querySelector('[data-testid=markets-off]').innerText") and "GET /api/markets/watchlist" not in calls()
    results[f"{t}: the link opens Settings -> Markets"] = await page.js("(document.querySelector('[data-testid=markets-off] button').click(), true)") and await page.js("new Promise(r => setTimeout(() => r(location.pathname.includes('settings') && location.pathname.includes('markets')), 300))")
    await go(env, theme, 1200, 820, HASH_ALERTS)
    await page.until("!!document.querySelector('.mk-tabs')", "tabs")
    await page.js("document.querySelector('.mk-tabs [data-tab=markets]').click()")
    await page.until("document.querySelectorAll('.mk-row').length === 3 && document.querySelectorAll('.mk-event').length === 4", "the watchlist and the events")
    results[f"{t}: the watchlist shows ticker, name, price and change"] = await page.js("(() => { const r = document.querySelector('.mk-row[data-ticker=BTC]'); return r.innerText.includes('Bitcoin') && r.querySelector('.mk-price').textContent === '59,655' && r.querySelector('.mk-change').textContent === '-2.5 %' && r.querySelector('.mk-change').classList.contains('down'); })()")
    results[f"{t}: a delayed quote is marked delayed with its close, a missing one says no quote yet"] = await page.js("(() => { const n = document.querySelector('.mk-row[data-ticker=NVDA] .mk-flag'); const e = document.querySelector('.mk-row[data-ticker=ETH]'); return n.textContent === 'delayed' && n.title.includes('close of 2026-11-27') && e.innerText.includes('no quote yet') && !!e.querySelector('.mk-flag.stale'); })()")
    results[f"{t}: a sparkline is drawn from the history and named for a screen reader"] = await page.js("(() => { const s = document.querySelector('.mk-row[data-ticker=BTC] svg.mk-spark'); return !!s && s.querySelector('polyline').getAttribute('points').split(' ').length === 30 && s.getAttribute('aria-label').startsWith('BTC: 30 daily closes') && !!document.querySelector('.mk-row[data-ticker=NVDA] .mk-spark.empty'); })()")
    results[f"{t}: events show their urgency, assets and sources, newest first"] = await page.js("[...document.querySelectorAll('.mk-event')].map(e => e.dataset.urgency).join()") == "now,soon,now,digest"
    await page.shot(f"markets-{theme}")
    # Evidence
    await page.js("document.querySelector('.mk-event[data-id=ev_1] .mk-event-head').click()")
    await page.until("!!document.querySelector('[data-testid=evidence]')", "the evidence")
    results[f"{t}: an event opens to its evidence: why, numbers, and each source as a link"] = await page.js("""(() => { const e = document.querySelector('[data-testid=evidence]'); const a = [...e.querySelectorAll('.mk-sources a')]; return e.innerText.includes('Why now:'.replace('now', 'now')) && e.querySelector('.mk-why').innerText.includes('severe') && e.querySelector('.mk-numbers').innerText.includes('Tape: BTC') && a.length === 2 && a[0].href === 'https://news0.example/story-1' && a[0].rel.includes('noopener') && a[0].target === '_blank'; })()""")
    results[f"{t}: the evidence says it is not advice"] = "Not advice" in await page.js("document.querySelector('[data-testid=evidence]').innerText")
    await page.js("document.querySelector('.mk-event[data-id=ev_1] .mk-event-head').click()")
    results[f"{t}: a second click closes it"] = await page.js("!document.querySelector('[data-testid=evidence]')")
    # Filters
    for label, value, want in (("Filter by urgency", "now", "now,now"), ("Filter by asset", "NVDA", "soon"), ("Filter by type", "price", "now")):
        await env.open(theme, hash=HASH_ALERTS)
        await page.js("document.querySelector('.mk-tabs [data-tab=markets]').click()")
        await page.until("document.querySelectorAll('.mk-event').length === 4", "events")
        await pick(page, f"document.querySelector('[aria-label=\"{label}\"]')", value)
        await asyncio.sleep(0.5)
        results[f"{t}: the filter {label.lower()} = {value} asks the daemon and shows only those"] = await page.js("[...document.querySelectorAll('.mk-event')].map(e => e.dataset.urgency).join()") == want and any(f"events?{ {'Filter by urgency': 'urgency', 'Filter by asset': 'asset', 'Filter by type': 'type'}[label]}={value}" in c for c in calls())
    results[f"{t}: no forbidden word is in the page's own words"] = not FORBIDDEN.search(await page.js("document.querySelector('.mk-watch').innerText + ' ' + document.querySelector('.mk-bar').innerText"))


async def settings_checks(env, results, theme):
    page = env.page
    t = f"{theme} settings"
    await go(env, theme, 1200, 820, HASH_SET, enabled=False)
    await page.until("!!document.querySelector('[data-testid=boundary]')", "the page")
    results[f"{t}: it is off by default and the boundary is on the page"] = await page.js("!document.querySelector('input[aria-label=\"Watch my markets\"]').checked") and "no orders" in await page.js("document.querySelector('[data-testid=boundary]').innerText") and "Not advice" in await page.js("document.querySelector('[data-testid=boundary]').innerText")
    results[f"{t}: there is no field for an exchange or a trading key, only the stock data key"] = await page.js("[...document.querySelectorAll('input')].map(i => (i.getAttribute('aria-label') || '') + (i.placeholder || '')).filter(x => /key|secret|token/i.test(x)).join('|')") == "Stock data keydata key"
    await page.js("document.querySelector('input[aria-label=\"Watch my markets\"]').click()")
    await asyncio.sleep(0.4)
    results[f"{t}: the switch saves enabled and nothing else"] = 'PUT /api/settings {"markets": {"enabled": true}}' in calls()
    # Watchlist
    await page.until("document.querySelectorAll('[data-testid=watchlist] li[data-ticker]').length === 3", "the watchlist rows")
    await page.js("""(() => { const set = (l, v) => { const i = document.querySelector(`input[aria-label="${l}"]`); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, v); i.dispatchEvent(new Event('input', {bubbles: true})); }; set('New ticker', 'sol'); set('New name', 'Solana'); })()""")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Add to the watchlist').click()")
    await page.until("document.querySelectorAll('[data-testid=watchlist] li[data-ticker]').length === 4", "SOL added")
    results[f"{t}: adding a ticker saves the whole list, upper-cased, and shows it"] = any('"ticker": "sol"' in c and c.startswith("PUT /api/markets/watchlist") for c in calls()) and await page.js("!!document.querySelector('[data-ticker=SOL]')")
    await page.js("document.querySelector('[aria-label=\"Remove SOL\"]').click()")
    await page.until("document.querySelectorAll('[data-testid=watchlist] li[data-ticker]').length === 3", "SOL removed")
    results[f"{t}: Remove drops it"] = True
    # Feeds
    results[f"{t}: the starter feeds are listed with their terms, switches and what happened"] = await page.js("(() => { const f = document.querySelector('[data-feed=fed-press]'); const d = document.querySelector('[data-feed=decrypt]'); return f.innerText.includes('Published by the Federal Reserve Board') && f.innerText.includes('20 items') && d.innerText.includes('failing: the feed answered 503'); })()")
    await page.js("document.querySelector('[data-feed=decrypt] input[type=checkbox]').click()")
    await asyncio.sleep(0.4)
    results[f"{t}: a feed's switch saves the list of switched-off feeds"] = 'PUT /api/settings {"markets": {"feeds": {"disabled": ["decrypt"]}}}' in calls()
    await page.js("""(() => { const set = (l, v) => { const i = document.querySelector(`input[aria-label="${l}"]`); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, v); i.dispatchEvent(new Event('input', {bubbles: true})); }; set('Feed name', 'Mine'); set('Feed address', 'https://x.example/rss'); })()""")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Test').click()")
    await page.until("!!document.querySelector('[data-testid=feed-test]') && document.querySelector('[data-testid=feed-test]').innerText !== 'Testing...'", "the test result")
    results[f"{t}: Test shows what the address is: a feed, its title, items and newest headline"] = await page.js("document.querySelector('[data-testid=feed-test]').innerText") == 'A feed: "Mine", 3 items. Newest: Fed holds rates' and 'POST /api/markets/feeds/test {"url": "https://x.example/rss"}' in calls()
    STATE["test"] = {"ok": False, "error": "refused: \"127.0.0.1\" is a local or private address; the web tools reach public hosts only"}
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Test').click()")
    await page.until("document.querySelector('[data-testid=feed-test]').classList.contains('bad')", "a refusal")
    results[f"{t}: a refused address says why"] = "local or private" in await page.js("document.querySelector('[data-testid=feed-test]').innerText")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Add feed').click()")
    await asyncio.sleep(0.4)
    results[f"{t}: Add feed saves it among the owner's own"] = any('"custom"' in c and '"name": "Mine"' in c and '"kind": "news"' in c for c in calls())
    # Prices and the key
    results[f"{t}: the stock source is disabled until a key is set and says the quotes are delayed"] = "disabled: no key yet" in await page.js("document.querySelector('[data-testid=source-stock]').innerText")
    await page.js("""(() => { const i = document.querySelector('input[aria-label="Stock data key"]'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'ABCDEF1234567890'); i.dispatchEvent(new Event('input', {bubbles: true})); })()""")
    results[f"{t}: the key field is a password field"] = await page.js("document.querySelector('input[aria-label=\"Stock data key\"]').type") == "password"
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Save key').click()")
    await page.until("document.querySelector('[data-testid=source-stock]').innerText.includes('key set')", "key set")
    results[f"{t}: saving the key calls its own route and the page never shows it"] = "PUT /api/markets/stocks-key" in calls() and "ABCDEF1234567890" not in await page.js("document.body.innerText + [...document.querySelectorAll('input')].map(i => i.value).join()")
    await page.shot(f"settings-{theme}")


async def settings_more(env, results, theme):
    page = env.page
    t = f"{theme} settings"
    await go(env, theme, 1200, 820, HASH_SET)
    await page.until("!!document.querySelector('[data-testid=rules]')", "the rules table")
    results[f"{t}: the urgency table shows the six shipped rules in order, first match wins"] = await page.js("[...document.querySelectorAll('[data-testid=rules] tbody tr')].map(r => r.dataset.rule).join()") == "noise,severe,price-threshold,severe-single,relevant,other"
    await page.js("document.querySelector('[aria-label=\"Move other up\"]').click()")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Save the table').click()")
    await asyncio.sleep(0.4)
    saved = [c for c in calls() if c.startswith("PUT /api/settings") and '"rules"' in c]
    results[f"{t}: moving a rule and saving writes the whole table in the new order"] = bool(saved) and json.loads(saved[-1][len("PUT /api/settings "):])["markets"]["rules"][4]["id"] == "other"
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Add a rule').click()")
    await pick(page, "[...document.querySelectorAll('[data-testid=rules] tbody tr')].pop().querySelector('[aria-label$=\"urgency\"]')", "now")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Save the table').click()")
    await page.until("!!document.querySelector('.ui-status.ui-bad')", "the refusal")
    results[f"{t}: a now rule without a real condition is refused and the daemon's reason is shown"] = "never makes" in await page.js("document.querySelector('.ui-status').textContent") or "needs a price condition" in await page.js("document.querySelector('.ui-status').textContent")
    # Thresholds, delivery, models
    await page.js("""(() => { const i = document.querySelector('input[aria-label="crypto percent"]'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, '9'); i.dispatchEvent(new Event('input', {bubbles: true})); })()""")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Save thresholds').click()")
    await asyncio.sleep(0.4)
    results[f"{t}: thresholds save per class"] = any('"thresholds": {"crypto": {"hours": 1, "pct": 9}' in c for c in calls())
    results[f"{t}: the defaults of delivery are Telegram and desktop for now, Telegram for soon and digests, nothing spoken"] = await page.js("(() => { const c = (l) => [...document.querySelectorAll('input[type=checkbox]')].filter(i => i.closest('.ui-toggle') && i.closest('.ui-toggle').innerText.trim() === l); return c('Telegram').map(i => i.checked).join() === 'true,true,true' && c('Desktop').map(i => i.checked).join() === 'true,false,false' && !document.querySelector('input[aria-label=\"Speak market alerts\"]').checked; })()")
    await page.js("document.querySelector('input[aria-label=\"Speak market alerts\"]').click()")
    await asyncio.sleep(0.3)
    results[f"{t}: speaking market alerts is an opt-in that is saved"] = 'PUT /api/settings {"markets": {"spokenAlerts": true}}' in calls()
    await page.js("""(() => { const i = document.querySelector('input[aria-label="Market quiet hours"]'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, '22:00-06:30'); i.dispatchEvent(new Event('input', {bubbles: true})); })()""")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Save delivery settings').click()")
    await asyncio.sleep(0.3)
    results[f"{t}: quiet hours save"] = any('"quietHours": "22:00-06:30"' in c for c in calls())
    results[f"{t}: a local model is on and a cloud model for headlines is off by default"] = await page.js("document.querySelector('input[aria-label=\"Use a local model\"]').checked && !document.querySelector('input[aria-label=\"Allow a cloud model for headlines\"]').checked")
    await page.js("document.querySelector('input[aria-label=\"Allow a cloud model for headlines\"]').click()")
    await asyncio.sleep(0.3)
    results[f"{t}: allowing a cloud model for headlines is saved, and the page says only the headline is sent"] = 'PUT /api/settings {"markets": {"cloudHeadlines": true}}' in calls() and "only the headline is sent" in await page.js("document.body.innerText")
    results[f"{t}: no forbidden word is in the page's own words"] = not FORBIDDEN.search(await page.js("document.querySelector('.ui-section').innerText.replace(/Published by[^\\n]*/g, '')"))
    await page.shot(f"settings-more-{theme}")


async def narrow(env, results, theme):
    page = env.page
    await go(env, theme, 700, 500, HASH_ALERTS)
    await page.until("!!document.querySelector('.mk-tabs')", "tabs")
    await page.js("document.querySelector('.mk-tabs [data-tab=markets]').click()")
    await page.until("document.querySelectorAll('.mk-event').length === 4", "events")
    results[f"700x500 {theme}: the Markets tab does not scroll sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth + 1")
    await page.shot(f"narrow-{theme}")
    await go(env, theme, 700, 500, HASH_SET)
    await page.until("!!document.querySelector('[data-testid=rules]')", "settings at 700")
    results[f"700x500 {theme}: Settings -> Markets does not scroll sideways (the table scrolls inside its card)"] = await page.js("document.documentElement.scrollWidth <= innerWidth + 1")


async def main():
    results = {}
    async with Env("kagent-markets", "/tmp/kagent-v003-markets-web-shots") as env:
        for theme in ("dark", "light"):
            await tab_checks(env, results, theme)
            await settings_checks(env, results, theme)
            await settings_more(env, results, theme)
            await narrow(env, results, theme)
        errors = [e for e in env.page.errors if "/api/markets" not in str(e) and "/api/settings" not in str(e)]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
