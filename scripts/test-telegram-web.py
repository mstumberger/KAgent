#!/usr/bin/env python3
"""Telegram (bots.md section 7 and 10): Settings -> Telegram, in headless Chrome against the mocked API.

The mock and the page driver are picker_web_lib.py; this suite adds the `/api/telegram` routes to it (its `ROUTES` hook), so no Telegram
host is ever reached and no token is read. The window's event stream is its FAKE_WS: a check feeds the page a `telegramStatus` event
(`window.__emit`). Dark and light at 1200x820, and 700x500; screenshots go to /tmp/kagent-v003-telegram-shots/. Run from the repo root
with KAGENT_DIST set to a build of web/ (`npx vite build --outDir <dir>`)."""
import tempfile
import asyncio, json, sys
import picker_web_lib as lib
from picker_web_lib import Env, calls, report

HASH = "&view=settings&section=telegram"
TOKEN = "123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw"
STATE = {"paired": False, "strangers": 0, "last": None, "puts": [], "unpaired": 0, "token": False, "enabled": True}


def view():
    owner = {"firstName": "Marko", "userId": 42} if STATE["paired"] else None
    return {"enabled": STATE["enabled"], "configured": STATE["token"], "status": "polling" if STATE["paired"] else "unpaired", "botUsername": "kagent_bot", "paired": STATE["paired"],
            "chatId": 42 if STATE["paired"] else None, "owner": owner, "pairedAt": "2026-11-28T09:00:00+01:00" if STATE["paired"] else None, "strangers": {"count": STATE["strangers"], "lastAttempt": STATE["last"]},
            "lastError": None, "pendingCode": None, "pairingLockedUntil": None}


def route(method, path, body):
    if path == "/api/telegram" and method == "GET":
        return 200, view()
    if path == "/api/telegram" and method == "PUT":
        lib.CALLS.append(f"PUT /api/telegram {json.dumps(body, sort_keys=True)}")
        lib.merge(lib.STUB["settings"].setdefault("telegram", {}), body)
        return 200, view()
    if path == "/api/telegram/token" and method == "POST":
        lib.CALLS.append("POST /api/telegram/token")
        STATE["token"] = True
        return 200, {"botUsername": "kagent_bot"}
    if path == "/api/telegram/pairing" and method == "DELETE":
        lib.CALLS.append("DELETE /api/telegram/pairing")
        STATE["paired"] = False
        return 200, {}
    if path == "/api/settings" and method == "PUT" and "calendar" in (body or {}):
        lib.CALLS.append(f"PUT /api/settings {json.dumps(body, sort_keys=True)}")
        lib.merge(lib.STUB["settings"], body)
        return 200, lib.STUB["settings"]
    return None


lib.ROUTES.append(route)


async def emit(page, ev):
    await page.js(f"window.__emit({json.dumps(ev)})")
    await asyncio.sleep(0.2)


def toggle(label):
    return f"document.querySelector('[role=switch][aria-label=\"{label}\"], input[type=checkbox][aria-label=\"{label}\"], [title=\"{label}\"]')"


async def checks(env, results, theme):
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    STATE.update(paired=False, strangers=0, last=None, token=True, enabled=True)
    lib.STUB["settings"]["telegram"] = {"enabled": True}
    lib.STUB["settings"].pop("calendar", None)
    await env.open(theme, hash=HASH)
    await page.until("!!document.querySelector('.tg-status')", "the page")
    text = await page.js("document.querySelector('.tg-status').innerText")
    results[f"{t}: unpaired: waiting for pairing, no owner line, no stranger so far"] = "Waiting for pairing" in text and await page.js("!document.querySelector('[data-fact=owner]')") and "No messages from strangers so far." in text
    note = await page.js("document.querySelector('.ui-note').textContent")
    results[f"{t}: the page with the pairing warns who can talk to KAgent there"] = all(w in note for w in ("Only your own Telegram account", "Allow Groups", "Inline Mode"))
    no_unpair = await page.js("![...document.querySelectorAll('button')].some(b => b.textContent.trim() === 'Unpair')")
    await goto(page, "telegram-notices")
    results[f"{t}: unpaired: no Unpair button, the morning report cannot be switched"] = no_unpair and await page.js(f"{toggle('Morning report')}.disabled")
    warning = await page.js("document.body.innerText")
    results[f"{t}: the page says only the owner's own account is served, and to turn off groups and inline mode in BotFather"] = "Only your own Telegram account" in warning and "Allow Groups" in warning and "Inline Mode" in warning
    await page.shot(f"unpaired-notices-{theme}")
    await goto(page, "telegram")
    await page.shot(f"unpaired-{theme}")

    STATE.update(paired=True, strangers=3, last="2026-11-28T09:30:00+01:00")
    await emit(page, {"type": "telegramStatus", "status": "polling", "detail": ""})
    await page.until("!!document.querySelector('[data-fact=owner]')", "the owner line after the status event")
    results[f"{t}: paired: the owner's name and id are shown"] = "Marko" in await page.js("document.querySelector('[data-fact=owner]').textContent") and "user id 42" in await page.js("document.querySelector('[data-fact=owner]').textContent")
    s = await page.js("(() => { const e = document.querySelector('[data-fact=strangers]'); return [e.dataset.count, e.textContent]; })()")
    results[f"{t}: the counter of refused strangers and the last attempt are shown"] = s[0] == "3" and s[1].startswith("3 messages from strangers ignored, last attempt")
    STATE["strangers"] = 1
    await emit(page, {"type": "telegramStatus", "status": "polling", "detail": ""})
    results[f"{t}: one stranger is told in the singular"] = (await page.js("document.querySelector('[data-fact=strangers]').textContent")).startswith("1 message from strangers ignored")
    await page.shot(f"paired-{theme}")

    # the switches of what is sent
    await goto(page, "telegram-notices")
    lib.CALLS.clear()
    results[f"{t}: run progress is on by default"] = await page.js(f"{toggle('Run progress')}.getAttribute('aria-checked') === 'true' || {toggle('Run progress')}.checked === true")
    await page.js(f"{toggle('Run progress')}.click()")
    await asyncio.sleep(0.4)
    results[f"{t}: switching run progress off saves notifyRuns false"] = 'PUT /api/telegram {"notifyRuns": false}' in calls()
    results[f"{t}: the live message is pinned by default"] = await page.js(f"{toggle('Pin the live message')}.getAttribute('aria-checked') === 'true' || {toggle('Pin the live message')}.checked === true")
    lib.CALLS.clear()
    await page.js(f"{toggle('Pin the live message')}.click()")
    await asyncio.sleep(0.4)
    results[f"{t}: switching the pin off saves pinRunMessage false"] = 'PUT /api/telegram {"pinRunMessage": false}' in calls()
    results[f"{t}: the line for a card nobody answered is off by default"] = await page.js(f"{toggle('Tell me about a card nobody answered')}.getAttribute('aria-checked') !== 'true' && {toggle('Tell me about a card nobody answered')}.checked !== true")
    lib.CALLS.clear()
    await page.js(f"{toggle('Tell me about a card nobody answered')}.click()")
    await asyncio.sleep(0.4)
    results[f"{t}: switching it on saves notifyUnanswered true"] = 'PUT /api/telegram {"notifyUnanswered": true}' in calls()
    # T2 (bots.md section 3.1): when an answer is also a voice note.
    await goto(page, "telegram-voice")
    voice = "[aria-label=\"Voice replies\"]"
    results[f"{t}: voice replies are 'When I speak' by default"] = await page.js(f"document.querySelector('{voice}').textContent.includes('When I speak')")
    # The Voice card (bots.md section 7): the providers, a link to the Speech card, the limits and the privacy line.
    results[f"{t}: the Voice card says no speech-to-text provider is set, and no text-to-speech one"] = await page.js("document.querySelector('[data-fact=stt]').textContent === 'No speech-to-text provider set: voice notes are not read.' && document.querySelector('[data-fact=tts]').textContent === 'No text-to-speech provider set: answers stay text.'")
    results[f"{t}: the Voice card links to the Speech card"] = await page.js("document.querySelector('[data-fact=voice-providers] a').getAttribute('href') === '#view=settings&section=speech'")
    results[f"{t}: the Voice card names the limits and where the audio goes"] = await page.js("document.querySelector('[data-fact=voice-limits]').textContent === '20 MB, 5 minutes' && document.querySelector('[data-fact=voice-privacy]').textContent.includes('The audio of a voice note goes to the speech-to-text provider you set')")
    await lib.dd_set(page, f"{voice}.dd-trigger", "always")
    await asyncio.sleep(0.4)
    results[f"{t}: choosing Always saves voiceReplies"] = 'PUT /api/telegram {"voiceReplies": "always"}' in calls()
    await goto(page, "telegram-notices")
    await page.js(f"{toggle('Push alerts')}.click()")
    await asyncio.sleep(0.4)
    results[f"{t}: switching alerts off saves notifyAlerts false"] = 'PUT /api/telegram {"notifyAlerts": false}' in calls()
    await page.js(f"{toggle('Morning report')}.click()")
    await asyncio.sleep(0.4)
    results[f"{t}: the morning report switch saves the calendar's own setting"] = 'PUT /api/settings {"calendar": {"report": {"telegram": false}}}' in calls()

    # Unpair, and the token field never shows a token
    await goto(page, "telegram")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent.trim() === 'Unpair').click()")
    await asyncio.sleep(0.4)
    results[f"{t}: Unpair calls the pairing route and the owner line goes"] = "DELETE /api/telegram/pairing" in calls() and await page.js("!document.querySelector('[data-fact=owner]')")
    await page.js("(() => { const i = document.querySelector('input[type=password]'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, '" + TOKEN + "'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent.trim() === 'Save token').click()")
    await asyncio.sleep(0.5)
    body = await page.js("document.body.innerText + document.body.innerHTML")
    results[f"{t}: a saved token is not shown anywhere and the field is cleared"] = TOKEN not in body and await page.js("document.querySelector('input[type=password]').value === ''") and "POST /api/telegram/token" in calls()


async def goto(page, section):
    """Another page of Telegram, without a reload: the fake event stream and the recorded calls stay."""
    await page.js(f"history.pushState(null, '', '/settings/{section}'); window.dispatchEvent(new PopStateEvent('popstate'))")
    ready = {"telegram": ".tg-status", "telegram-notices": "[aria-label='Run progress'], [title='Run progress']", "telegram-voice": "[data-fact=voice-providers]"}[section]
    await page.until(f"document.querySelector('.settings')?.dataset.section === '{section}' && !!document.querySelector({json.dumps(ready)})", f"section {section}")
    await asyncio.sleep(0.4)


async def narrow(env, results, theme):
    page = env.page
    await env.size(700, 500)
    STATE.update(paired=True, strangers=12, last="2026-11-28T09:30:00+01:00")
    await env.open(theme, hash=HASH)
    await page.until("!!document.querySelector('[data-fact=owner]')", "the page at 700x500")
    results[f"700x500 {theme}: the page does not scroll sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"narrow-{theme}")


async def main():
    results = {}
    async with Env("kagent-telegram", tempfile.gettempdir() + "/kagent-v003-telegram-shots") as env:
        for theme in ("dark", "light"):
            await checks(env, results, theme)
            await narrow(env, results, theme)
        errors = list(env.page.errors)
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
