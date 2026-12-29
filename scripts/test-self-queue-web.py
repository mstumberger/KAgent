#!/usr/bin/env python3
"""The self queue's card on Settings -> Coding agents (factory.md section 10.10) in headless Chrome against the mock of picker_web_lib.py:
OFF by default with the sentence that it spends the owner's subscription while he is away; the switch, the day (the themed dropdown, no
native select), the hour and the caps saved as the protected section `selfQueue`; a bad hour or cap keeps Save off and says why; the next
run, the last result, the builds of the day and what holds the queue.

The mock stands in for the daemon (this suite adds `GET /api/self-queue` and a minimal `GET /api/coders` to its `ROUTES`).
Dark and light, 1200x820 and 360x740; screenshots go to the temporary folder. Run from the repo root with KAGENT_DIST set to a build of web/."""
import asyncio, json, os, sys, tempfile
import picker_web_lib as lib
from picker_web_lib import dd_set, dd_values, Env, report

HASH = "&view=settings&section=ticket-plans"
SHOTS = os.path.join(tempfile.gettempdir(), "kagent-v003-self-queue-shots")
STATE = {"puts": [], "view": {}}
CARD = "[...document.querySelectorAll('.ui-card')].find(s => s.querySelector('h3')?.textContent === 'Self queue')"
TOGGLE = f"({CARD}).querySelector('.ui-toggle input')"


def view(**over):
    v = {"enabled": False, "day": "saturday", "at": "08:00", "plansPerWeekend": 10, "buildsPerDay": 3, "nextRun": "2026-12-19T08:00:00+01:00",
         "lastWeekend": "2026-12-12", "lastResult": "reviewed 4 sessions (2 findings); planned 3 of 3 self tickets (1 security); nothing was built",
         "buildsToday": 1, "building": {"key": "KA-21", "run": "run_ab12cd34"}, "held": "Waits: Claude Code's usage limit was reached (resets at 5pm); it is kept for you until 17:00.", "running": False}
    v.update(over)
    return v


def route(method, path, body):
    if path == "/api/coders" and method == "GET":
        return 200, {"tools": [], "profiles": [], "invalid": [], "tables": {}, "skipSentence": "", "running": [], "defaultProfile": "claude-edit", "timeoutMin": 60}
    if path == "/api/self-queue" and method == "GET":
        return 200, STATE["view"]
    if path == "/api/settings" and method == "PUT" and "selfQueue" in (body or {}):
        STATE["puts"].append(body["selfQueue"])
        lib.merge(lib.STUB["settings"], body)
        STATE["view"].update(body["selfQueue"])
        return 200, lib.STUB["settings"]
    return None


lib.ROUTES.append(route)
SET = "(sel, v) => { const i = document.querySelector(sel); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, v); i.dispatchEvent(new Event('input', {bubbles: true})); }"


async def card(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h}"
    await env.size(w, h)
    lib.STUB["settings"].pop("selfQueue", None)
    STATE["puts"].clear()
    STATE["view"] = view()
    await env.open(theme, hash=HASH)
    await page.until(f"!!({CARD}) && !!document.querySelector('.sq-facts')", "the card and its state")
    text = await page.js(f"({CARD}).innerText")
    results[f"{t}: the card says first that it is off until he turns it on and spends his subscription while he is away"] = "Off until you turn it on: on the weekend it spends your Claude Code subscription while you are away" in text and "Nothing is built before you say so." in text
    results[f"{t}: the switch is off by default"] = await page.js(f"{TOGGLE}.checked === false")
    results[f"{t}: the day is the themed dropdown, no native select"] = await page.js(f"!({CARD}).querySelector('select') && !!({CARD}).querySelector('.dd-trigger[aria-label=\"Day of the self queue\"]')") and await dd_values(page, ".dd-trigger[aria-label='Day of the self queue']") == ["saturday", "sunday"]
    facts = await page.js("document.querySelector('.sq-facts').innerText")
    results[f"{t}: off: no next run; the last result, the builds of the day and what holds it are shown"] = "off" in facts and "planned 3 of 3 self tickets" in facts and "1 of 3" in facts and "KA-21 is being built" in facts and "kept for you until 17:00" in facts
    results[f"{t}: the card fits: no horizontal overflow"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"self-queue-off-{theme}-{w}")
    # On, Sunday, then the hour and the caps.
    await page.js(f"{TOGGLE}.click()")
    await page.until(f"{TOGGLE}.checked === true", "switched on")
    results[f"{t}: the switch saves selfQueue.enabled"] = {"enabled": True} in STATE["puts"]
    await dd_set(page, ".dd-trigger[aria-label='Day of the self queue']", "sunday")
    await page.until("document.querySelector(\".dd-trigger[aria-label='Day of the self queue'] .dd-value\").textContent === 'Sunday'", "Sunday")
    results[f"{t}: the day saves selfQueue.day"] = {"day": "sunday"} in STATE["puts"]
    save = f"[...({CARD}).querySelectorAll('button')].find(b => b.textContent === 'Save')"
    results[f"{t}: Save is off until something changes"] = await page.js(f"{save}.disabled")
    await page.js(f"({SET})('input[aria-label=\"Hour of the self queue\"]', '7:5')")
    results[f"{t}: a bad hour keeps Save off and says why"] = await page.js(f"{save}.disabled") and "HH:MM" in await page.js(f"({CARD}).querySelector('.ui-inline-bad').textContent")
    await page.js(f"({SET})('input[aria-label=\"Hour of the self queue\"]', '07:30')")
    await page.js(f"({SET})('input[aria-label=\"Self builds a day\"]', '11')")
    results[f"{t}: a cap out of range keeps Save off"] = await page.js(f"{save}.disabled")
    await page.js(f"({SET})('input[aria-label=\"Self builds a day\"]', '2')")
    await page.js(f"({SET})('input[aria-label=\"Plans per weekend\"]', '4')")
    await page.until(f"!{save}.disabled", "Save is on")
    await page.js(f"{save}.click()")
    await page.until(f"{save}.disabled", "saved")
    results[f"{t}: Save puts the hour and the caps in selfQueue"] = STATE["puts"][-1] == {"at": "07:30", "plansPerWeekend": 4, "buildsPerDay": 2}
    await page.until("document.querySelector('.sq-facts').innerText.includes('Next run')", "the state again")
    results[f"{t}: on: the next run is shown"] = "off" not in await page.js("document.querySelector('.sq-facts dd').textContent")
    results[f"{t}: no horizontal overflow after the changes"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"self-queue-on-{theme}-{w}")


async def main():
    results = {}
    async with Env("kagent-self-queue", SHOTS) as env:
        for theme in ("dark", "light"):
            for w, h in ((1200, 820), (360, 740)):
                await card(env, results, theme, w, h)
        errors = env.page.errors
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
