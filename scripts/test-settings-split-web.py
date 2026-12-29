#!/usr/bin/env python3
"""The sub-pages of General, Desktop, Voice, Telegram and Calendar (ui-settings.md section 3) in headless Chrome against the mocked API of
picker_web_lib.py: every new page holds its cards, the first page of its parent no longer has them, and one control of each moved card saves the
same request as before; and the Voice view scrolls only its transcript. Screenshots go to /tmp/kagent-settings-split-shots/ (removed at the end of a clean run). Run from the repo root with
KAGENT_DIST set to a build of web/; KAGENT_SPLIT_PARTS=voice,telegram runs some parts only, KAGENT_SPLIT_SHOTS=1 keeps screenshots of every page."""
import asyncio, json, os, shutil, sys, tempfile
import picker_web_lib as lib
from picker_web_lib import Env, calls, dd_set, report

SHOTS = tempfile.gettempdir() + "/kagent-settings-split-shots"
CARDS = "JSON.stringify([...document.querySelectorAll('.settings-detail .ui-card-head h3')].map(h => h.textContent))"
CARD = lambda title: f"[...document.querySelectorAll('.settings-detail .ui-card')].find(c => c.querySelector('h3')?.textContent === {json.dumps(title)})"
SET_VALUE = """((sel, value) => { const i = document.querySelector(sel); const proto = i.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  Object.getOwnPropertyDescriptor(proto, 'value').set.call(i, value); i.dispatchEvent(new Event('input', {bubbles: true})); })"""

HOST = {"setting": "browser", "installed": True, "using": "browser", "fellBack": False, "notKnown": "Not known yet.", "build": "cargo build"}


BOT = {"enabled": True, "configured": True, "status": "polling", "botUsername": "kagent_bot", "paired": True, "chatId": 42, "owner": {"firstName": "Me", "userId": 42},
       "pairedAt": "2026-11-28T09:00:00+01:00", "strangers": {"count": 0, "lastAttempt": None}, "lastError": None, "pendingCode": None, "pairingLockedUntil": None}
CALENDAR = {"state": "connected", "account": "me@example.com", "hasClientSecret": True, "hasMapsKey": True, "error": None, "lastReport": None,
            "calendars": [{"id": "me@example.com", "name": "Personal", "color": "#88aaff", "writable": True, "on": True}, {"id": "work", "name": "Work", "color": "#ffaa88", "writable": True, "on": False}]}


def routes(method, path, body):
    if path == "/api/telegram" and method == "GET":
        return 200, BOT
    if path == "/api/telegram" and method == "PUT":
        lib.CALLS.append(f"PUT /api/telegram {json.dumps(body)}")
        return 200, BOT
    if path == "/api/calendar" and method == "GET":
        return 200, CALENDAR
    # The mock records only some settings saves by itself (screen watch among them): record the others here.
    if path == "/api/settings" and method == "PUT" and "screenWatch" not in (body or {}):
        lib.CALLS.append(f"PUT /api/settings {json.dumps(body)}")
    if path == "/api/ui/window-host" and method == "GET":
        return 200, HOST
    return None


lib.ROUTES.append(routes)


async def show(env, theme, section, w=1200, h=820):
    await env.size(w, h)
    await env.open(theme, ready=".settings-detail .ui-section-scroll", hash=f"&view=settings&section={section}")
    await env.page.until(f"document.querySelector('.settings')?.dataset.section === '{section}'", f"section {section}")
    await asyncio.sleep(0.3)


async def cards(env, results, theme, section, titles, t):
    """The page holds exactly these cards, in this order."""
    await show(env, theme, section)
    got = json.loads(await env.page.js(CARDS))
    if got != titles:
        print("  ", section, got)
    results[f"{t}: the page {section} holds the cards {', '.join(titles)}"] = got == titles


async def sent(results, name, want):
    for _ in range(50):
        if want in calls():
            break
        await asyncio.sleep(0.1)
    ok = want in calls()
    if not ok:
        print("  ", name, calls()[-4:])
    results[name] = ok


async def number_saves(env, results, card, label, value, name, want):
    await env.page.js(f"{SET_VALUE}('input[aria-label=\"{label}\"]', '{value}')")
    await asyncio.sleep(0.2)
    lib.CALLS.clear()
    await env.page.js(f"[...{CARD(card)}.querySelectorAll('button')].find(b => b.textContent.trim() === 'Save').click()")
    await sent(results, name, want)


async def general(env, results, theme):
    page, t = env.page, theme
    await cards(env, results, theme, "general", ["Persona", "Startup", "Window at start"], t)
    await cards(env, results, theme, "root", ["Root helper", "Root"], t)
    lib.CALLS.clear()
    await dd_set(page, 'button[aria-label="Privilege method"]', "pkexec")
    await sent(results, f"{t}: Root access: the privilege method saves privilege", 'PUT /api/settings {"privilege": "pkexec"}')


async def desktop(env, results, theme):
    page, t = env.page, theme
    await cards(env, results, theme, "desktop", ["Editor", "Project folders"], t)
    results[f"{t}: Desktop and apps links to Projects"] = await page.js(f"{CARD('Project folders')}.querySelector('.ui-link-row a').getAttribute('href') === '/settings/projects'")
    await cards(env, results, theme, "window", ["Window program"], t)
    lib.CALLS.clear()
    await dd_set(page, 'button[aria-label="Window host"]', "tauri")
    await sent(results, f"{t}: Window: the program saves footprint.windowHost", 'PUT /api/settings {"footprint": {"windowHost": "tauri"}}')
    await cards(env, results, theme, "screen-watch", ["Screen watch"], t)
    lib.CALLS.clear()
    # A real daemon keeps what the dark pass saved, the stand-in does not: the click saves the other of what the page shows.
    was = await page.js("(() => { const b = document.querySelector('[aria-label=\"Confirm a hit with the cloud model\"]'), on = b.checked ?? b.getAttribute('aria-checked') === 'true'; b.click(); return on; })()")
    await sent(results, f"{t}: Screen watch: the cloud switch saves screenWatch.cloudConfirm", 'PUT /api/settings {"screenWatch": {"cloudConfirm": %s}}' % ("false" if was else "true"))
    # The stand-in keeps what the first theme saved, so the second theme saves other values.
    close, logs, alive, battery = ("30", "80", "5", "false") if theme == "dark" else ("40", "90", "6", "true")
    await cards(env, results, theme, "footprint", ["Window", "What is kept", "Local models and power"], t)
    await number_saves(env, results, "Window", "Close a hidden window after (seconds)", close, f"{t}: Storage and power: the Window card saves its changed key only", 'PUT /api/settings {"footprint": {"windowCloseAfterSecs": %s}}' % close)
    await number_saves(env, results, "What is kept", "Logs may take (MB)", logs, f"{t}: Storage and power: What is kept saves its changed key only", 'PUT /api/settings {"footprint": {"logsMaxMb": %s}}' % logs)
    await number_saves(env, results, "Local models and power", "Keep a local model loaded (minutes)", alive, f"{t}: Storage and power: Local models and power saves its changed key only", 'PUT /api/settings {"footprint": {"keepAliveMinutes": %s}}' % alive)
    lib.CALLS.clear()
    await page.js("document.querySelector('input[aria-label=\"Save power on battery\"], input[title=\"Save power on battery\"], [title=\"Save power on battery\"] input').click()")
    await sent(results, f"{t}: Storage and power: a switch saves at once", 'PUT /api/settings {"footprint": {"batterySaver": %s}}' % battery)


async def voice(env, results, theme):
    page, t = env.page, theme
    await cards(env, results, theme, "voice", ["Live session", "At start"], t)
    lib.CALLS.clear()
    await page.js(f"{CARD('Live session')}.querySelector('input[type=checkbox]').click()")
    await sent(results, f"{t}: Voice: a switch of Live session saves voice.pauseMedia", 'PUT /api/settings {"voice": {"pauseMedia": %s}}' % ("false" if theme == "dark" else "true"))
    await cards(env, results, theme, "voice-audio", ["Audio"], t)
    lib.CALLS.clear()
    await page.js("[...document.querySelectorAll('[aria-label=Audio] button')][%d].click()" % (1 if theme == "dark" else 0))
    await sent(results, f"{t}: Audio: the place saves voice.audio", 'PUT /api/settings {"voice": {"audio": "%s"}}' % ("daemon" if theme == "dark" else "page"))
    await cards(env, results, theme, "speech", ["Speech"], t)
    lib.CALLS.clear()
    await page.js("[...document.querySelectorAll('[aria-label=\"Voice engine\"] button')][%d].click()" % (1 if theme == "dark" else 0))
    await sent(results, f"{t}: Speech: the engine saves voice.engine", 'PUT /api/settings {"voice": {"engine": "%s"}}' % ("pipeline" if theme == "dark" else "live"))
    await cards(env, results, theme, "voice-thinking", ["Thinking"], t)
    lib.CALLS.clear()
    await page.js("[...document.querySelectorAll('[aria-label=Thinking] button')][%d].click()" % (1 if theme == "dark" else 0))
    await sent(results, f"{t}: Thinking: the choice saves voice.brain", 'PUT /api/settings {"voice": {"brain": "%s"}}' % ("auto" if theme == "dark" else "live"))


async def telegram(env, results, theme):
    page, t = env.page, theme
    BOT.update(configured=True, paired=True)
    await cards(env, results, theme, "telegram", ["Telegram bot"], t)
    lib.CALLS.clear()
    await page.js("document.querySelector('.settings-detail .ui-toggle input').click()")
    await sent(results, f"{t}: Telegram: the bot switch saves enabled", 'PUT /api/telegram {"enabled": true}')
    await cards(env, results, theme, "telegram-notices", ["What goes to the chat"], t)
    results[f"{t}: What is sent: no link while the bot is paired"] = await page.js("!document.querySelector('.settings-detail .ui-link-row')")
    lib.CALLS.clear()
    await page.js("document.querySelector('.settings-detail input[aria-label=\"Run progress\"]').click()")
    await sent(results, f"{t}: What is sent: run progress saves notifyRuns", 'PUT /api/telegram {"notifyRuns": false}')
    await cards(env, results, theme, "telegram-voice", ["Voice"], t)
    lib.CALLS.clear()
    await dd_set(page, '[aria-label="Voice replies"].dd-trigger', "always" if theme == "dark" else "never")
    await sent(results, f"{t}: Voice notes: the choice saves voiceReplies", 'PUT /api/telegram {"voiceReplies": "%s"}' % ("always" if theme == "dark" else "never"))
    for state, text in (({"configured": False, "paired": False}, "The bot has no token yet."), ({"configured": True, "paired": False}, "No chat is paired with the bot yet.")):
        BOT.update(state)
        for section in ("telegram-notices", "telegram-voice"):
            await show(env, theme, section)
            link = await page.js("document.querySelector('.settings-detail .ui-link-row')?.textContent ?? ''")
            results[f"{t}: {section}: '{text}' with a link to Telegram"] = link == text + "Open Telegram"
        await show(env, theme, "telegram-notices")
        results[f"{t}: without a paired chat ({text}) the morning report stays disabled"] = await page.js("document.querySelector('.settings-detail input[aria-label=\"Morning report\"]').disabled")
    BOT.update(configured=True, paired=True)


async def calendar(env, results, theme):
    page, t = env.page, theme
    await cards(env, results, theme, "calendar", ["Connection", "Calendars"], t)
    lib.CALLS.clear()
    await page.js("[...document.querySelectorAll('.cal-item')].find(r => r.textContent.includes('Work')).querySelector('input[type=checkbox]').click()")
    await sent(results, f"{t}: Calendar: switching a calendar on saves calendars and the default", 'PUT /api/settings {"calendar": {"calendars": ["me@example.com", "work"], "defaultCalendar": "me@example.com"}}')
    await cards(env, results, theme, "calendar-places", ["Places and travel"], t)
    home = "Street 1" if theme == "dark" else "Street 2"
    await page.js(f"{SET_VALUE}('.settings-detail input[placeholder^=Street]', '{home}')")
    await asyncio.sleep(0.2)
    lib.CALLS.clear()
    await page.js("[...document.querySelectorAll('.settings-detail button')].find(b => b.textContent === 'Save home').click()")
    await sent(results, f"{t}: Places and travel: the home address saves calendar.home", 'PUT /api/settings {"calendar": {"home": "%s"}}' % home)
    await cards(env, results, theme, "morning-report", ["Morning report"], t)
    lib.CALLS.clear()
    await page.js("document.querySelector('.settings-detail input[aria-label=\"Spoken\"]').click()")
    await sent(results, f"{t}: Morning report: the Spoken switch saves calendar.report.spoken", 'PUT /api/settings {"calendar": {"report": {"spoken": %s}}}' % ("false" if theme == "dark" else "true"))


# The Voice view itself (not Settings): where the outer boxes and the transcript stand once the page scrolled to the last line.
VOICE_AT = """JSON.stringify((() => { const m = document.querySelector('main'), t = document.querySelector('.transcript'), a = document.querySelector('.voice-side textarea');
  const mr = m.getBoundingClientRect(), r = a.getBoundingClientRect(), tr = t.getBoundingClientRect();
  return {main: m.scrollTop, placeholder: a.placeholder, whole: r.top >= mr.top - 1 && r.bottom <= Math.min(mr.bottom, innerHeight) + 1,
          own: t.scrollHeight > t.clientHeight + 1, end: t.scrollHeight - t.scrollTop - t.clientHeight < 2, high: Math.round(tr.height), lines: t.querySelectorAll('.tline').length}; })())"""


async def voice_view(env, results, theme):
    page = env.page
    history = [{"role": "user" if i % 2 == 0 else "assistant", "content": f"Line {i} of a long conversation that takes some room.", "via": "voice"} for i in range(40)]
    for w, h in ((1200, 820), (800, 600), (360, 640)):
        t = f"{theme} {w}x{h}"
        await env.size(w, h)
        await env.open(theme, ready=".transcript", hash="&view=voice", sessions={"s1": {"title": "Long", "updatedAt": "2026-11-29T09:00:00Z"}}, messages={"s1": history})
        await page.until("document.querySelectorAll('.tline').length === 40", "the history")
        await asyncio.sleep(1.2)  # the scroll to the last line is smooth
        at = json.loads(await page.js(VOICE_AT))
        ok = (at["main"] == 0, at["whole"] and at["placeholder"] == "Type into the live session...", at["own"] and at["end"] and at["high"] >= 96)
        if not all(ok):
            print("  ", t, at)
        results[f"{t}: Voice view: main is not scrolled"] = ok[0]
        results[f"{t}: Voice view: 'Type into the live session' is fully visible"] = ok[1]
        results[f"{t}: Voice view: the transcript scrolls in its own box, at its last line"] = ok[2]
        await page.shot(f"voice-view-{w}x{h}-{theme}")


PARTS = [general, desktop, voice, telegram, calendar, voice_view]
PAGES = ["general", "root", "desktop", "window", "screen-watch", "footprint", "voice", "voice-audio", "speech", "voice-thinking", "telegram", "telegram-notices", "telegram-voice", "calendar", "calendar-places", "morning-report"]


async def main():
    results = {}
    only = [p for p in os.environ.get("KAGENT_SPLIT_PARTS", "").split(",") if p]
    async with Env("kagent-ssplit", SHOTS) as env:
        for theme in ("dark", "light"):
            for part in PARTS:
                if only and part.__name__ not in only:
                    continue
                await part(env, results, theme)
            for section in PAGES if os.environ.get("KAGENT_SPLIT_SHOTS") else []:
                for w, h in ((1200, 820), (360, 640)):
                    await show(env, theme, section, w, h)
                    await env.page.shot(f"{section}-{w}x{h}-{theme}")
        # The stand-in answers 404 for the routes it does not know, which the browser logs.
        errors = [e for e in env.page.errors if "404" not in e]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    code = report(results)
    if code == 0 and not os.environ.get("KAGENT_SPLIT_SHOTS"):
        shutil.rmtree(SHOTS, ignore_errors=True)
    return code


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
