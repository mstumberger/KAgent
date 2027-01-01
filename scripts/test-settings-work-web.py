#!/usr/bin/env python3
# gate-needs: python 3.12
"""The sub-pages of Time tracker and Markets (ui-settings.md sections 19 and 20) in headless Chrome against a mocked API (picker_web_lib.py).

Each card stands on its own page and on no other; one control per card saves the same body as when the cards shared one page; while the feature is off a
sub-page says so and links to the switch; the first run shows what is recorded before the switch; a card whose read fails says so with Try again.
Dark and light at 1200x820 and 360x640; screenshots go to /tmp/kagent-settings-work-shots/. Run from the repo root with KAGENT_DIST set to a build of
web/ and the two port variables."""
import asyncio, json, sys, tempfile
import picker_web_lib as lib
from picker_web_lib import Env, calls, report
import tracker_web_lib as trk

WATCHLIST = [{"ticker": "BTC", "name": "Bitcoin", "aliases": [], "class": "crypto"}]
FEED = {"id": "fed-press", "name": "Federal Reserve", "url": "https://x.example/fed", "kind": "central_bank", "note": "Published by the Board.", "enabled": True, "custom": False,
        "lastFetch": 0, "lastOk": 0, "failures": 0, "error": "", "items": 0, "title": ""}
SOURCES = [{"name": n, "class": c, "delayed": False, "ready": True, "failures": 0, "error": "", "budget": {"perMin": 1, "perDay": None}, "usedToday": 0} for n, c in (("Kraken", "crypto"), ("Alpha Vantage", "stock"))]


def markets(method, path, body):
    if path == "/api/markets" and method == "GET":
        return 200, {"enabled": True, "now": 0, "quiet": False, "feeds": [FEED], "activeFeeds": 1, "stocksKey": {"configured": False}, "events24h": 0, "assets": 1, "types": [], "model": {"local": True, "cloudHeadlines": False, "available": True}, "sources": SOURCES}
    if path == "/api/markets/watchlist":
        if method == "PUT":
            lib.CALLS.append(f"PUT {path} {json.dumps(body, sort_keys=True)}")
            return 200, {"assets": body["assets"]}
        return 200, {"assets": WATCHLIST}
    if path == "/api/markets/stocks-key" and method == "PUT":
        lib.CALLS.append(f"PUT {path}")
        return 200, {}
    return None

# The ids of the routes the mock answers with a failure.
BROKEN = set()


def broken(method, path, body):
    if method == "GET" and path in BROKEN:
        return 500, {"error": {"code": "internal", "message": "the read failed"}}
    for key in ("tickets", "markets"):
        if method == "PUT" and path == "/api/settings" and key in (body or {}):
            lib.CALLS.append(f"PUT /api/settings {json.dumps(body, sort_keys=True)}")
            lib.merge(lib.STUB["settings"].setdefault(key, {}), body[key])
            return 200, lib.STUB["settings"]
    return None


lib.ROUTES.extend([broken, markets, trk.route])

# page -> the titles of its cards, in order.
TRACKER = {
    "time-tracker": ["What is recorded, and where", "Time tracker", "Today", "Your data"],
    "tracker-hours": ["Work hours", "What counts as work"],
    "tracker-breaks": ["Current ticket", "Switching tickets", "Breaks"],
    "tracker-evidence": ["Evidence"],
    "tracker-jira": ["Jira", "Work log files", "Logging to Jira", "Mirror tickets to Jira"],
}
MARKETS = {
    "markets": ["Market watch", "Watchlist", "Holdings in one currency"],
    "market-feeds": ["News feeds", "Prices"],
    "market-alerts": ["Price thresholds", "How urgent is it?", "How you are told", "Reading headlines"],
}
PAGES = {**TRACKER, **MARKETS}
CARDS = "[...document.querySelectorAll('.settings-detail .ui-card h3')].map(h => h.textContent.trim())"
OFF = "document.querySelector('.settings-detail .ui-link-row')"


def q(sel):
    return f"document.querySelector({json.dumps(sel)})"


async def open_section(env, theme, section, w=1200, h=820, market=None, **tracker):
    trk.STATE["view"], trk.STATE["day"] = trk.view(**({} if tracker.get("enabled") else {"state": "off", "enabled": False})), trk.day()
    await env.size(w, h)
    lib.STUB["settings"].pop("tracker", None)
    lib.STUB["settings"].pop("tickets", None)
    lib.STUB["settings"]["tracker"] = tracker
    lib.STUB["settings"]["markets"] = dict(market or {})
    await env.open(theme, hash=f"&view=settings&section={section}")
    await env.page.until(f"document.querySelector('.settings')?.dataset.section === '{section}' && !!document.querySelector('.settings-detail .ui-card')", section)
    await asyncio.sleep(0.4)


async def press(page, expr, wait=0.4):
    await page.until(f"!!({expr}) && !({expr}).disabled", expr)
    await page.js(f"({expr}).click()")
    await asyncio.sleep(wait)


async def typed(page, sel, value):
    proto = "HTMLTextAreaElement" if sel.startswith("textarea") else "HTMLInputElement"
    await page.until(f"!!{q(sel)}", sel)
    await page.js(f"(i => {{ Object.getOwnPropertyDescriptor({proto}.prototype, 'value').set.call(i, {json.dumps(value)}); i.dispatchEvent(new Event('input', {{bubbles: true}})); }})({q(sel)})")
    await asyncio.sleep(0.2)


def saved(body):
    return f"PUT /api/settings {json.dumps(body, sort_keys=True)}" in [canonical(c) for c in calls()]


def canonical(call):
    head, _, rest = call.partition("PUT /api/settings ")
    return f"PUT /api/settings {json.dumps(json.loads(rest), sort_keys=True)}" if rest and not head else call


async def placed(env, results, theme):
    page = env.page
    for section, titles in PAGES.items():
        await open_section(env, theme, section, market={"enabled": True}, enabled=True)
        results[f"{theme}: {section} holds exactly its cards"] = await page.js(CARDS) == titles
        results[f"{theme}: {section} with its feature on has no off line"] = not await page.js(f"!!{OFF}")
        await page.shot(f"{section}-{theme}")
        await env.size(360, 640)
        await asyncio.sleep(0.3)
        results[f"{theme}: {section} at 360x640 does not scroll sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth + 1")
        await page.shot(f"{section}-narrow-{theme}")


async def off_state(env, results, theme):
    page = env.page
    for section in [s for s in TRACKER if s != "time-tracker"]:
        await open_section(env, theme, section, enabled=False)
        line = await page.js(f"{OFF}?.innerText.replace(/\\s+/g, ' ') ?? ''")
        results[f"{theme}: {section} off: one line says so, its cards stay"] = "The time tracker is off: nothing is recorded." in line and await page.js(CARDS) == TRACKER[section]
        if section == "tracker-evidence":
            await page.until("!!document.querySelector('[data-testid=evidence-git]')", "the sources")
            results[f"{theme}: {section} off: Collect today stays disabled"] = await page.js(f"{trk.button('Collect today')}.disabled")
            await page.shot(f"off-{theme}")
        await press(page, f"{OFF}.querySelector('a')")
        results[f"{theme}: {section} off: the link opens the page with the switch"] = await page.js("location.pathname") == "/settings/time-tracker" and await page.js(f"!!{q('input[aria-label=\"Record my time\"]')}")


async def first_run(env, results, theme):
    page = env.page
    await open_section(env, theme, "time-tracker", enabled=False)
    results[f"{theme}: first run: what is recorded stands before the switch, which is off"] = (await page.js(CARDS))[:2] == ["What is recorded, and where", "Time tracker"] and not await page.js(f"{q('input[aria-label=\"Record my time\"]')}.checked")
    await page.shot(f"first-run-{theme}")
    await press(page, q('input[aria-label="Record my time"]'))
    results[f"{theme}: first run: the switch saves enabled and nothing else"] = saved({"tracker": {"enabled": True}})


async def tracker_saves(env, results, theme):
    page = env.page
    t = f"{theme} saves"
    await open_section(env, theme, "time-tracker", enabled=True)
    await typed(page, "input[aria-label='Keep days']", "30")
    await press(page, trk.button("Save retention"))
    results[f"{t}: Your data saves keepDays"] = saved({"tracker": {"keepDays": 30}})
    await page.until("!!document.querySelector('.trk-head')", "today")
    await press(page, "document.querySelector('.trk-head')", 0.2)
    await press(page, q("[aria-label='Delete activity 2']"))
    results[f"{t}: Today deletes one activity"] = "DELETE /api/tracker/activities/2" in calls()

    await open_section(env, theme, "tracker-hours", enabled=True)
    await typed(page, "input[aria-label='Work ends']", "17:30")
    await press(page, trk.button("Save work hours"))
    results[f"{t}: Work hours saves days and times"] = saved({"tracker": {"workDays": [1, 2, 3, 4, 5], "workStart": "08:00", "workEnd": "17:30"}})
    await typed(page, "textarea[name=workFolders]", "~/work\n")
    await press(page, trk.button("Save work folders"))
    results[f"{t}: What counts as work saves the list"] = saved({"tracker": {"workFolders": ["~/work"]}})

    await open_section(env, theme, "tracker-breaks", enabled=True)
    await typed(page, "input[aria-label='Set the current ticket']", "KA-1")
    await press(page, trk.button("Set"))
    results[f"{t}: Current ticket puts the ticket"] = 'PUT /api/tracker/current {"ticket": "KA-1"}' in calls()
    await press(page, q('input[aria-label="Ask about switching"]'))
    results[f"{t}: Switching tickets saves ask"] = saved({"tracker": {"switch": {"ask": False}}})
    await press(page, q('input[aria-label="End of day reminder"]'))
    results[f"{t}: Breaks saves endOfDay"] = saved({"tracker": {"breaks": {"endOfDay": False}}})

    await open_section(env, theme, "tracker-evidence", enabled=True)
    await press(page, q('input[aria-label="Evidence: Git commits"]'))
    results[f"{t}: Evidence saves one source"] = saved({"tracker": {"evidence": {"git": True}}})

    await open_section(env, theme, "tracker-jira", enabled=True)
    await typed(page, "input[aria-label='Jira address']", "https://example.atlassian.net")
    await press(page, trk.button("Save Jira settings"))
    results[f"{t}: Jira saves its group"] = saved({"tracker": {"jira": {"backend": "auto", "kind": "cloud", "address": "https://example.atlassian.net", "email": "", "mcpServer": "", "allowLocal": False}}})
    await typed(page, "input[aria-label='Work log folder']", "~/worklog")
    await press(page, trk.button("Save folder"))
    results[f"{t}: Work log files saves the folder"] = saved({"tracker": {"worklog": {"folder": "~/worklog"}}})
    await press(page, q("[data-testid=logging-switch] input"))
    results[f"{t}: Logging to Jira saves the switch"] = saved({"tracker": {"jira": {"logging": True}}})
    await typed(page, "[data-testid=mirror-project]", "KA")
    await press(page, q("[data-testid=mirror-save]"))
    results[f"{t}: Mirror saves the project and the type"] = saved({"tickets": {"jiraMirror": {"project": "KA", "issueType": "Task"}}})


async def failures(env, results, theme):
    page = env.page
    for section, path, what in (("time-tracker", "/api/tracker/today", "Today"), ("tracker-jira", "/api/time/jira", "Jira"), ("tracker-evidence", "/api/time/evidence", "Evidence"),
                                ("markets", "/api/markets/watchlist", "Watchlist"), ("market-feeds", "/api/markets", "Market state")):
        BROKEN.add(path)
        await open_section(env, theme, section, enabled=True)
        await page.until(f"!!{trk.button('Try again')}", f"{what}: the failure")
        results[f"{theme}: {what}: a failed read says why, with Try again"] = "the read failed" in await page.js("document.querySelector('.settings-detail [role=alert]').innerText")
        BROKEN.discard(path)
        # Both cards of News and prices share the one read: one press reads for both.
        await press(page, trk.button("Try again"))
        results[f"{theme}: {what}: Try again reads it"] = not await page.js(f"!!{trk.button('Try again')}")


async def markets_checks(env, results, theme):
    page = env.page
    for section in ("market-feeds", "market-alerts"):
        await open_section(env, theme, section, market={"enabled": False})
        line = await page.js(f"{OFF}?.innerText.replace(/\\s+/g, ' ') ?? ''")
        results[f"{theme}: {section} off: one line says so, its cards stay"] = "Market watch is off: nothing is read or fetched." in line and await page.js(CARDS) == MARKETS[section]
        await page.shot(f"off-{section}-{theme}")
        await press(page, f"{OFF}.querySelector('a')")
        results[f"{theme}: {section} off: the link opens the page with the switch"] = await page.js("location.pathname") == "/settings/markets" and await page.js(f"!!{q('input[aria-label=\"Watch my markets\"]')}")

    t = f"{theme} saves"
    await open_section(env, theme, "markets")
    results[f"{theme}: markets off: the switch page has the boundary and no off line"] = not await page.js(f"!!{OFF}") and "no orders" in await page.js("document.querySelector('[data-testid=boundary]').innerText")
    await press(page, q('input[aria-label="Watch my markets"]'))
    results[f"{t}: Market watch saves enabled"] = saved({"markets": {"enabled": True}})
    await press(page, q("[aria-label='Remove BTC']"))
    results[f"{t}: Watchlist puts the whole list"] = 'PUT /api/markets/watchlist {"assets": []}' in calls()
    await press(page, q('input[aria-label="Show a total in one currency"]'))
    results[f"{t}: Holdings in one currency saves its switch"] = saved({"markets": {"fx": {"enabled": True}}})

    await open_section(env, theme, "market-feeds", market={"enabled": True})
    await press(page, q('input[aria-label="Read Federal Reserve"]'))
    results[f"{t}: News feeds saves the switched-off list"] = saved({"markets": {"feeds": {"disabled": ["fed-press"]}}})
    await typed(page, "input[aria-label='Stock data key']", "ABCDEF1234567890")
    await press(page, trk.button("Save key"))
    results[f"{t}: Prices puts the key to its own route"] = "PUT /api/markets/stocks-key" in calls()

    await open_section(env, theme, "market-alerts", market={"enabled": True})
    await typed(page, "input[aria-label='crypto percent']", "9")
    await press(page, trk.button("Save thresholds"))
    results[f"{t}: Price thresholds saves them"] = saved({"markets": {"thresholds": {"crypto": {"pct": 9, "hours": 1}, "stock": {"pct": 4, "hours": 24}}}})
    await press(page, q("[aria-label='Move other up']"))
    await press(page, trk.button("Save the table"))
    results[f"{t}: How urgent is it saves the whole table"] = any(c.startswith("PUT /api/settings") and '"rules"' in c for c in calls())
    await press(page, q('input[aria-label="Speak market alerts"]'))
    results[f"{t}: How you are told saves spokenAlerts"] = saved({"markets": {"spokenAlerts": True}})
    await press(page, q('input[aria-label="Allow a cloud model for headlines"]'))
    results[f"{t}: Reading headlines saves cloudHeadlines"] = saved({"markets": {"cloudHeadlines": True}})


async def main():
    results = {}
    async with Env("kagent-settings-work", tempfile.gettempdir() + "/kagent-settings-work-shots") as env:
        for theme in ("dark", "light"):
            await placed(env, results, theme)
            await off_state(env, results, theme)
            await first_run(env, results, theme)
            await tracker_saves(env, results, theme)
            await failures(env, results, theme)
            await markets_checks(env, results, theme)
        # The failures the checks ask for (500) are logged by the browser.
        errors = [e for e in env.page.errors if "/api/" not in str(e)]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
