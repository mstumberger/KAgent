#!/usr/bin/env python3
"""The time tracker in the window (docs/specs/time-tracker.md section 9), in headless Chrome against a mocked API.

The mock and the page driver are picker_web_lib.py; this suite adds the `/api/tracker` routes to it (its `ROUTES` hook), so no daemon is asked and
nothing is recorded. The window's event stream is its FAKE_WS: a check feeds the page a `trackerChanged` event (`window.__emit`), as the daemon does.
Checks: the chip in the sidebar's status row (the title bar until 2026-11-30) (tracking, paused, hidden when off or outside the hours, in every view, no way to close it), its popover (Pause,
Resume, Forget), the page Settings -> Time tracker (the switch, the state and the session line, the hours, the lists, retention, Delete everything
after a confirmation) and Today (blocks, their activities, deleting one). Dark and light at 1200x820, the widget at 340x460, the page at 700x500;
screenshots go to /tmp/kagent-v003-tracker-web-shots/. Run from the repo root with KAGENT_DIST set to a build of web/ (`npx vite build --outDir <dir>`) and
the two port variables."""
import tempfile
import asyncio, json, sys, time
import picker_web_lib as lib
from picker_web_lib import Env, calls, report, ticket
import footprint_web_mock  # answers /api/footprint/growth for the card of Overview

HASH = "&view=settings&section=time-tracker"
NOW = int(time.time())
SUPPORT = {"reader": "x11", "note": None}


def view(**kw):
    v = {"enabled": True, "state": "recording", "reason": None, "pausedUntil": None, "byHand": False, "support": SUPPORT, "currentTicket": None, "question": None}
    v.update(kw)
    return v


def act(i, start, end, kind="work", app="jetbrains-idea", title="kagent – main.rs", project="kagent", branch="KA-31-tracker"):
    return {"id": i, "start": start, "end": end, "kind": kind, "app": app if kind == "work" else "", "title": title if kind == "work" else "", "project": project if kind == "work" else "", "folder": "", "branch": branch if kind == "work" else "", "url": ""}


def day():
    a = [act(1, NOW - 7200, NOW - 5400), act(2, NOW - 5400, NOW - 4800, app="konsole", title="cargo test - Konsole")]
    b = [act(3, NOW - 3000, NOW - 2400, kind="outside")]
    return {"date": "2026-11-30", "workSeconds": 2400, "blocks": [
        {"start": a[0]["start"], "end": a[1]["end"], "seconds": 2400, "kind": "work", "project": "kagent", "folder": "", "branch": "KA-31-tracker", "ticket": "KA-31", "source": "branch", "notWork": False, "activities": a},
        {"start": b[0]["start"], "end": b[0]["end"], "seconds": 600, "kind": "outside", "project": "", "folder": "", "branch": "", "ticket": None, "source": None, "notWork": False, "activities": b}]}


STATE = {"view": view(), "day": day()}


READS = {"git": "commits", "shell": "commands", "ide": "projects", "browser": "pages", "agents": "sessions", "huddles": "huddles", "gh": "pull requests", "microphone": "calls"}
RUNS = {"git": ("ok", "", 3), "shell": ("ok", "", 12), "gh": ("notAvailable", "gh is not installed", None), "browser": ("notAvailable", "no Brave, Chrome, Chromium or Edge profile with a history was found under ~/.config", None)}


def evidence_day():
    """The day's evidence as the daemon reports it: a collector is on when its switch is, and a run shows only for one that is on."""
    on = (lib.STUB["settings"].get("tracker") or {}).get("evidence") or {}
    cols = []
    for name, reads in READS.items():
        status, note, count = RUNS.get(name, ("ok", "", 0)) if on.get(name) else ("off", "", None)
        cols.append({"name": name, "reads": reads, "on": bool(on.get(name)), "status": status, "note": note, "at": NOW if on.get(name) else None, "count": count, "truncated": False})
    item = {"id": 1, "source": "git", "kind": "commit", "start": NOW - 3000, "end": NOW - 3000, "title": "Fix the parser", "detail": "abc12345", "folder": ""}
    return {"date": "2026-11-30", "collectors": cols, "blocks": [{"start": NOW - 7200, "end": NOW - 4800, "project": "kagent", "folder": "", "ticket": "KA-31", "items": [item]}], "unplaced": []}


def route(method, path, body):
    if path == "/api/time/jira" and method == "GET":
        return 200, {"backend": {"chosen": None, "why": "none is available", "available": {"mcp": False, "acli": False, "rest": False}, "setting": "auto"}, "kind": "cloud", "address": "", "email": "", "mcpServer": "", "hasCredential": False, "state": "notConfigured", "lastTest": None}
    if path == "/api/time/evidence" and method == "GET":
        return 200, evidence_day()
    if path == "/api/time/evidence/collect" and method == "POST":
        lib.CALLS.append(f"POST {path}")
        return 200, evidence_day()
    if path == "/api/tracker" and method == "GET":
        return 200, STATE["view"]
    if path == "/api/tracker/pause" and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body, sort_keys=True)}")
        STATE["view"] = view(state="paused", pausedUntil=NOW + 900 if body.get("minutes") else "resumed")
        return 200, STATE["view"]
    if path == "/api/tracker/resume" and method == "POST":
        lib.CALLS.append(f"POST {path}")
        STATE["view"] = view()
        return 200, STATE["view"]
    if path == "/api/tracker/record-now" and method == "POST":
        lib.CALLS.append(f"POST {path}")
        STATE["view"] = view(byHand=True)
        return 200, STATE["view"]
    if path == "/api/tracker/forget" and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body, sort_keys=True)}")
        return 200, {"deleted": 2, "cut": 1}
    if path == "/api/tracker/today" and method == "GET":
        return 200, STATE["day"]
    if path.startswith("/api/tracker/activities/") and method == "DELETE":
        lib.CALLS.append(f"DELETE {path}")
        gone = int(path.rsplit("/", 1)[1])
        for blk in STATE["day"]["blocks"]:
            blk["activities"] = [x for x in blk["activities"] if x["id"] != gone]
        STATE["day"]["blocks"] = [blk for blk in STATE["day"]["blocks"] if blk["activities"]]
        return 200, {"deleted": gone}
    if path == "/api/tracker/activities" and method == "DELETE":
        lib.CALLS.append("DELETE /api/tracker/activities?confirm=true")
        STATE["day"] = {"date": "2026-11-30", "workSeconds": 0, "blocks": []}
        return 200, {"deleted": 3}
    if path == "/api/tracker/current" and method == "PUT":
        lib.CALLS.append(f"PUT {path} {json.dumps(body, sort_keys=True)}")
        key = (body or {}).get("ticket")
        if key and "-" not in key:
            return 400, {"error": {"code": "invalid_input", "message": "a ticket key looks like KA-31 or CYB-1234"}}
        STATE["view"] = view(currentTicket={"key": key.upper(), "since": NOW} if key else None)
        return 200, STATE["view"]
    if path == "/api/tracker/answer" and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body, sort_keys=True)}")
        return 200, {"answered": body["id"]}
    if path == "/api/tracker/reminder" and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body, sort_keys=True)}")
        return 200, {"rule": body["rule"], "answered": body["answer"]}
    if path.startswith("/api/tracker/ticket/") and method == "GET":
        return 200, {"key": path.rsplit("/", 1)[1], "date": "2026-11-30", "seconds": 3900, "blocks": []}
    if path == "/api/settings" and method == "PUT" and "tracker" in (body or {}):
        lib.CALLS.append(f"PUT /api/settings {json.dumps(body, sort_keys=True)}")
        lib.merge(lib.STUB["settings"].setdefault("tracker", {}), body["tracker"])
        if "enabled" in body["tracker"]:
            STATE["view"] = view() if body["tracker"]["enabled"] else view(enabled=False, state="off")
        return 200, lib.STUB["settings"]
    return None


lib.ROUTES.append(route)
CHIP, POP, LABEL = ".tracker-chip", ".tracker-pop", "document.querySelector('.tracker-label').textContent"


def button(label):
    return f"[...document.querySelectorAll('button')].find(b => b.textContent.trim() === {json.dumps(label)})"


async def emit(page, ev):
    await page.js(f"window.__emit({json.dumps(ev)})")
    await asyncio.sleep(0.3)


async def open_page(env, theme, w, h, query="", hash="", ready=None, settings=None, cfg=None, **view_kw):
    STATE["view"], STATE["day"] = view(**view_kw), day()
    lib.STUB["settings"].pop("tracker", None)
    if settings is not None:
        lib.STUB["settings"]["tracker"] = settings
    await env.size(w, h)
    await env.open(theme, query=query, hash=hash, ready=ready, **(cfg or {}))


async def chip_checks(env, results, theme):
    page = env.page
    t = f"{theme}/1200x820"
    await open_page(env, theme, 1200, 820, settings={"enabled": True})
    await page.until(f"!!document.querySelector('{CHIP}')", "the chip from GET /api/tracker")
    results[f"{t}: the chip is in the sidebar's status row, a clock and the word tracking"] = await page.js(f"(() => {{ const c = document.querySelector('{CHIP}'); return !!c.closest('aside#sidebar .sb-status') && !!c.querySelector('svg') && {LABEL} === 'tracking' && c.dataset.state === 'tracking'; }})()")
    results[f"{t}: it is named for a screen reader"] = await page.js(f"document.querySelector('{CHIP} button').getAttribute('aria-label').startsWith('Time tracker: tracking time')")
    await page.click(f"{CHIP} button")
    pop = await page.js(f"document.querySelector('{POP}').innerText")
    results[f"{t}: a click opens Pause 15, 30, 60, until resumed, and Forget the last 15 minutes"] = all(x in pop for x in ("Pause 15 min", "Pause 30 min", "Pause 60 min", "Pause until resumed", "Forget the last 15 minutes"))
    results[f"{t}: the popover says nothing about titles and stays inside the window"] = await page.js(f"(() => {{ const r = document.querySelector('{POP}').getBoundingClientRect(); return r.left >= 0 && r.right <= innerWidth && r.bottom <= innerHeight && !document.querySelector('{POP}').innerText.includes('main.rs'); }})()")
    await page.shot(f"chip-{theme}")
    await page.js(f"{button('Pause 15 min')}.click()")
    await page.until(f"{LABEL} === 'paused'", "paused")
    results[f"{t}: Pause 15 min posts the minutes and the chip says paused"] = 'POST /api/tracker/pause {"minutes": 15}' in calls() and await page.js(f"document.querySelector('{CHIP}').dataset.state === 'paused'")
    await page.click(f"{CHIP} button")
    results[f"{t}: a paused chip offers Resume, not Pause"] = await page.js(f"!!{button('Resume')} && !{button('Pause 15 min')}")
    await page.shot(f"paused-{theme}")
    await page.js(f"{button('Resume')}.click()")
    await page.until(f"{LABEL} === 'tracking'", "tracking again")
    results[f"{t}: Resume posts and the chip tracks again"] = "POST /api/tracker/resume" in calls()
    await page.click(f"{CHIP} button")
    await page.js(f"{button('Pause until resumed')}.click()")
    await page.until(f"{LABEL} === 'paused'", "paused until resumed")
    results[f"{t}: Pause until resumed posts no minutes"] = "POST /api/tracker/pause {}" in calls()
    await page.js(f"window.__emit({json.dumps({'type': 'trackerChanged'})})")
    STATE["view"] = view()
    await emit(page, {"type": "trackerChanged"})
    await page.until(f"{LABEL} === 'tracking'", "the event")
    await page.click(f"{CHIP} button")
    await page.js(f"{button('Forget the last 15 minutes')}.click()")
    await asyncio.sleep(0.4)
    results[f"{t}: Forget posts 15 minutes and says how many went"] = 'POST /api/tracker/forget {"minutes": 15}' in calls() and "Forgot the last 15 minutes" in await page.js("document.body.innerText")
    await page.click(f"{CHIP} button")
    await page.key("Escape", "Escape", 27)
    results[f"{t}: Escape closes the popover and the chip stays"] = await page.js(f"!document.querySelector('{POP}') && !!document.querySelector('{CHIP}')")
    # The daemon's word only.
    for state in ("off", "outsideHours", "unavailable"):
        STATE["view"] = view(state=state, enabled=state != "off", reason="not available on this session")
        await emit(page, {"type": "trackerChanged"})
        await page.until(f"!document.querySelector('{CHIP}')", f"no chip when {state}")
        results[f"{t}: no chip while the daemon says {state}"] = True
    STATE["view"] = view(state="locked")
    await emit(page, {"type": "trackerChanged"})
    await page.until(f"!!document.querySelector('{CHIP}')", "the chip while locked")
    results[f"{t}: the chip stays while the screen is locked (the tracker is on)"] = True
    STATE["view"] = view()
    await emit(page, {"type": "trackerChanged"})
    seen = {}
    for v in ("settings", "tasks", "alerts", "security", "system", "changes", "voice"):
        await page.js(f"location.hash = '#ticket=abc123&view={v}'; location.reload()")
        await asyncio.sleep(0.8)
        await page.until("!!document.querySelector('#sidebar-toggle')", f"the {v} view")
        await page.until(f"!!document.querySelector('{CHIP}')", f"the chip in {v}", seconds=5)
        seen[v] = await page.js(f"!!document.querySelector('{CHIP}')")
    results[f"{t}: the chip shows in every view"] = all(seen.values())
    results[f"{t}: nothing in the chip closes or hides it"] = await page.js(f"[...document.querySelectorAll('{CHIP} button')].every(b => !/close|hide|dismiss/i.test(b.getAttribute('aria-label') + b.textContent))")

    t = f"{theme}/340x460"
    await open_page(env, theme, 340, 460, query="?compact", settings={"enabled": True})
    await page.until(f"!!document.querySelector('{CHIP}')", "the chip in the widget")
    await page.click(f"{CHIP} button")
    results[f"{t}: the widget shows the chip and its popover fits"] = await page.js(f"(() => {{ const r = document.querySelector('{POP}').getBoundingClientRect(); return r.left >= 0 && r.right <= innerWidth && r.bottom <= innerHeight && r.width > 200 && document.documentElement.scrollWidth <= innerWidth + 1; }})()")
    await page.shot(f"widget-{theme}")


async def page_checks(env, results, theme):
    page = env.page
    t = f"{theme}/1200x820 page"
    await open_page(env, theme, 1200, 820, hash=HASH, state="off", enabled=False)
    await page.until("[...document.querySelectorAll('.ui-card h3')].some(h => h.textContent === 'Time tracker')", "the page")
    text = await page.js("document.body.innerText")
    results[f"{t}: the first-run card says what is and is not recorded and where it stays"] = all(x in text for x in ("What is recorded, and where", "Never recorded", "tracker.sqlite", "No route sends it anywhere"))
    results[f"{t}: it is off and the chip is not shown"] = not await page.js("document.querySelector('input[aria-label=\"Record my time\"]').checked") and not await page.js(f"!!document.querySelector('{CHIP}')")
    await page.shot(f"page-off-{theme}")
    await page.js("document.querySelector('input[aria-label=\"Record my time\"]').click()")
    await page.until(f"!!document.querySelector('{CHIP}')", "the chip after the switch")
    results[f"{t}: the switch is saved with PUT /api/settings and the chip appears"] = 'PUT /api/settings {"tracker": {"enabled": true}}' in calls()
    await page.until("document.querySelector('[data-testid=tracker-state]')?.textContent === 'Recording now'", "the state line")
    results[f"{t}: the state line and the session line say what is read"] = "xprop" in await page.js("document.querySelector('[data-testid=tracker-support]').textContent")
    STATE["view"] = view(state="outsideHours")
    await emit(page, {"type": "trackerChanged"})
    await page.until("!!document.querySelector('[data-testid=tracker-state]')", "state")
    results[f"{t}: outside the work hours the page says so and offers Record now"] = "nothing is recorded" in await page.js("document.querySelector('[data-testid=tracker-state]').textContent") and await page.js(f"!!{button('Record now')}")
    await page.js(f"{button('Record now')}.click()")
    await asyncio.sleep(0.3)
    results[f"{t}: Record now posts"] = "POST /api/tracker/record-now" in calls()
    STATE["view"] = view(state="unavailable", reason="not available on this session: a Wayland session of KDE does not tell which window has the focus", support={"reader": "none", "note": "not available on this session: a Wayland session of KDE does not tell which window has the focus"})
    await emit(page, {"type": "trackerChanged"})
    await page.until("document.querySelector('[data-testid=tracker-state]').textContent.includes('not available on this session')", "unavailable")
    results[f"{t}: a session that cannot be read says not available on this session and offers no Pause"] = await page.js(f"!{button('Pause 30 min')} && document.querySelector('[data-testid=tracker-support]').textContent.includes('not available on this session')")
    await page.shot(f"page-unavailable-{theme}")
    STATE["view"] = view()
    await emit(page, {"type": "trackerChanged"})

    # Work hours.
    await page.js("document.querySelector('input[aria-label=\"Work ends\"]').focus()")
    for expr, ok in (("17:30", True), ("07:00", False)):
        await page.js(f"(() => {{ const i = document.querySelector('input[aria-label=\"Work ends\"]'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, '{expr}'); i.dispatchEvent(new Event('input', {{bubbles: true}})); }})()")
        await asyncio.sleep(0.2)
        results[f"{t}: work hours {expr} {'can' if ok else 'cannot'} be saved"] = (not await page.js(f"{button('Save work hours')}.disabled")) == ok
    await page.js("(() => { const i = document.querySelector('input[aria-label=\"Work ends\"]'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, '17:30'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await asyncio.sleep(0.2)
    await page.js(f"{button('Save work hours')}.click()")
    await asyncio.sleep(0.4)
    results[f"{t}: Save work hours writes days and times"] = any('"workEnd": "17:30"' in c and '"workDays": [1, 2, 3, 4, 5]' in c for c in calls())

    # The lists.
    await page.js("(() => { const i = document.querySelector('textarea[name=workFolders]'); Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(i, '~/CyberGrid\\n/srv/work\\n'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await asyncio.sleep(0.2)
    await page.js(f"{button('Save work folders')}.click()")
    await asyncio.sleep(0.4)
    results[f"{t}: Save work folders writes one entry a line"] = any('"workFolders": ["~/CyberGrid", "/srv/work"]' in c for c in calls())
    results[f"{t}: the shipped exclusions are listed for the owner to edit"] = "keepassxc" in await page.js("document.querySelector('textarea[name=excludeApps]').value") and "incognito" in await page.js("document.querySelector('textarea[name=excludeTitles]').value")

    # Today.
    await page.until("!!document.querySelector('.trk-block')", "today")
    heads = await page.js("[...document.querySelectorAll('.trk-head')].map(b => b.innerText.replace(/\\s+/g, ' '))")
    results[f"{t}: Today lists the blocks with their time, duration, project and branch"] = len(heads) == 2 and "40 min" in heads[0] and "kagent on KA-31-tracker" in heads[0] and "10 min" in heads[1] and "outside work" in heads[1]
    await page.js("document.querySelector('.trk-head').click()")
    acts = await page.js("[...document.querySelectorAll('.trk-act')].map(a => a.innerText.replace(/\\s+/g, ' '))")
    results[f"{t}: a block opens to its activities with their titles; time outside work shows none"] = len(acts) == 2 and "konsole: cargo test - Konsole" in acts[1]
    await page.shot(f"today-{theme}")
    await page.js("document.querySelector('[aria-label=\"Delete activity 2\"]').click()")
    await page.until("document.querySelectorAll('.trk-act').length === 1", "the activity gone")
    results[f"{t}: Delete removes one activity (DELETE) and the list follows"] = "DELETE /api/tracker/activities/2" in calls()
    await page.js("document.querySelectorAll('.trk-head')[1].click()")
    results[f"{t}: an outside-work activity has no title to show"] = "nothing kept" in await page.js("document.querySelector('.trk-block[data-kind=outside]').innerText")

    # Data.
    await page.js(f"{button('Delete everything')}.click()")
    await page.until("!!document.querySelector('.ui-confirm-backdrop')", "the confirm")
    await page.js("[...document.querySelectorAll('.ui-confirm-backdrop button')].find(b => b.textContent.trim() === 'Cancel').click()")
    await asyncio.sleep(0.3)
    results[f"{t}: Delete everything asks first and Cancel deletes nothing"] = "DELETE /api/tracker/activities?confirm=true" not in calls()
    await page.js(f"{button('Delete everything')}.click()")
    await page.until("!!document.querySelector('.ui-confirm-backdrop')", "the confirm again")
    await page.js("[...document.querySelectorAll('.ui-confirm-backdrop button')].find(b => b.textContent.trim() === 'Delete everything').click()")
    await asyncio.sleep(0.5)
    results[f"{t}: confirming deletes everything"] = "DELETE /api/tracker/activities?confirm=true" in calls()
    await emit(page, {"type": "trackerChanged"})
    await page.until("document.body.innerText.includes('Nothing recorded today')", "the empty list")
    results[f"{t}: Today is empty after it"] = True


TICKETS = [ticket("KA-31", "The time tracker", "in_progress", priority="high"), ticket("KA-2", "Review the usage card", "todo")]
PROJECTS = [{"id": "inbox", "path": None, "name": "Inbox", "prefix": "IN", "count": 0}, {"id": "kagent-1", "path": "/home/me/code/kagent", "name": "kagent", "prefix": "KA", "count": 2}]
Q = {"id": "q1-5", "ticket": "KA-31", "text": "You seem to be on KA-31 now. Switch the timer?"}


def question_event():
    body = lambda a: {"id": Q["id"], "answer": a}
    return {"type": "notice", "level": "info", "text": Q["text"], "key": "tracker:switch", "kind": "info", "ms": 600000,
            "actions": [{"label": "Switch", "path": "/api/tracker/answer", "body": body("switch")}, {"label": "Stay", "path": "/api/tracker/answer", "body": body("stay")},
                        {"label": "Not work", "path": "/api/tracker/answer", "body": body("notwork")}]}


async def k2_checks(env, results, theme):
    page = env.page
    t = f"{theme}/1200x820 K2"
    await open_page(env, theme, 1200, 820, settings={"enabled": True}, currentTicket={"key": "KA-30", "since": NOW})
    await page.until(f"!!document.querySelector('{CHIP}')", "the chip")
    results[f"{t}: the chip shows the current ticket"] = await page.js("document.querySelector('.tracker-ticket')?.textContent === 'KA-30'") and "on KA-30" in await page.js(f"document.querySelector('{CHIP} button').getAttribute('aria-label')")
    for label, answer in (("Switch", "switch"), ("Stay", "stay"), ("Not work", "notwork")):
        await emit(page, question_event())
        await page.until("!!document.querySelector('.toast')", "the question")
        if label == "Switch":
            buttons = await page.js("[...document.querySelectorAll('.toast .toast-action')].map(b => b.textContent.trim())")
            results[f"{t}: the question is a notice with the buttons Switch, Stay and Not work"] = buttons == ["Switch", "Stay", "Not work"] and Q["text"] in await page.js("document.querySelector('.toast').innerText")
            await page.shot(f"question-{theme}")
        await page.js(f"[...document.querySelectorAll('.toast .toast-action')].find(b => b.textContent.trim() === {json.dumps(label)}).click()")
        await page.until("!document.querySelector('.toast')", f"the toast closed after {label}")
        results[f"{t}: {label} posts the answer {answer} for the question and closes the toast"] = f'POST /api/tracker/answer {{"answer": "{answer}", "id": "q1-5"}}' in calls()
    await emit(page, question_event())
    await asyncio.sleep(7)
    results[f"{t}: the question stays longer than an info toast (no answer is no change)"] = await page.js("!!document.querySelector('.toast')")
    # Settings: the current ticket and the switching question.
    await open_page(env, theme, 1200, 820, hash=HASH, settings={"enabled": True}, currentTicket={"key": "KA-30", "since": NOW})
    await page.until("!!document.querySelector('[data-testid=current-ticket]')", "the card")
    results[f"{t}: the page shows the current ticket"] = await page.js("document.querySelector('[data-testid=current-ticket]').textContent") == "KA-30"
    await page.js("(() => { const i = document.querySelector('input[aria-label=\"Set the current ticket\"]'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'cyb-77'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await page.js(f"{button('Set')}.click()")
    await page.until("document.querySelector('[data-testid=current-ticket]').textContent === 'CYB-77'", "the ticket set")
    results[f"{t}: Set puts the ticket and the page shows it"] = 'PUT /api/tracker/current {"ticket": "cyb-77"}' in calls()
    await page.js(f"{button('Clear')}.click()")
    await page.until("document.querySelector('[data-testid=current-ticket]').textContent === 'none'", "cleared")
    results[f"{t}: Clear puts null"] = 'PUT /api/tracker/current {"ticket": null}' in calls()
    await page.js("(() => { const i = document.querySelector('input[aria-label=\"Set the current ticket\"]'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'nonsense'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await page.js(f"{button('Set')}.click()")
    await page.until("document.body.innerText.includes('a ticket key looks like')", "the refusal")
    results[f"{t}: a bad key is refused with the daemon's words"] = True
    results[f"{t}: Speak the question is off and disabled while Notification only is on"] = await page.js("(() => { const i = document.querySelector('input[aria-label=\"Speak the question\"]'); return !i.checked && i.disabled; })()")
    await page.js("document.querySelector('input[aria-label=\"Notification only\"]').click()")
    await asyncio.sleep(0.3)
    results[f"{t}: Notification only is saved, and then the question can be spoken"] = any('"switch": {"notificationOnly": false}' in c for c in calls()) and await page.js("!document.querySelector('input[aria-label=\"Speak the question\"]').disabled")
    await page.js("document.querySelector('input[aria-label=\"Speak the question\"]').click()")
    await asyncio.sleep(0.3)
    results[f"{t}: Speak the question is saved"] = any('"switch": {"spoken": true}' in c for c in calls())
    await page.shot(f"switching-{theme}")
    # Today: the ticket and why.
    await page.until("!!document.querySelector('.trk-block')", "today")
    results[f"{t}: Today shows each block's ticket and why"] = await page.js("document.querySelector('.trk-ticket').textContent") == "KA-31" and "branch" in await page.js("document.querySelector('.trk-ticket').title")
    # The ticket's detail pane.
    await open_page(env, theme, 1200, 820, hash="&view=tickets", settings={"enabled": True}, cfg=dict(tickets=TICKETS, ticket_projects=PROJECTS, dirs=set(), projects=[], sessions={"s1": {"title": "Chat"}}))
    await page.until("!!document.querySelector('.tk-item')", "the tickets")
    await page.js("document.querySelector('.tk-item[data-key=\"KA-31\"]').click()")
    await page.until("!!document.querySelector('[data-testid=time-today]')", "the time line")
    results[f"{t}: a ticket's detail pane shows Time today"] = "1 h 05 min" in await page.js("document.querySelector('[data-testid=time-today]').innerText")
    await page.shot(f"ticket-{theme}")
    await open_page(env, theme, 1200, 820, hash="&view=tickets", cfg=dict(tickets=TICKETS, ticket_projects=PROJECTS, dirs=set(), projects=[], sessions={"s1": {"title": "Chat"}}))
    await page.until("!!document.querySelector('.tk-item')", "the tickets, tracker off")
    await page.js("document.querySelector('.tk-item[data-key=\"KA-31\"]').click()")
    await page.until("!!document.querySelector('.tk-detail')", "the pane")
    results[f"{t}: with the tracker off the pane has no time line and asks nothing"] = not await page.js("!!document.querySelector('[data-testid=time-today]')") and not any("/api/tracker/ticket" in c for c in calls())


def reminder_event():
    body = lambda a: {"rule": "stretch", "answer": a}
    return {"type": "notice", "level": "info", "text": "You have been at it for 50 minutes. Time to stretch.", "key": "tracker:break:stretch", "kind": "info", "ms": 120000,
            "actions": [{"label": "Done", "path": "/api/tracker/reminder", "body": body("done")}, {"label": "Snooze 10 min", "path": "/api/tracker/reminder", "body": body("snooze")},
                        {"label": "Not now", "path": "/api/tracker/reminder", "body": body("notnow")}]}


async def breaks_checks(env, results, theme):
    page = env.page
    t = f"{theme}/1200x820 breaks"
    await open_page(env, theme, 1200, 820, settings={"enabled": True})
    await page.until(f"!!document.querySelector('{CHIP}')", "the chip")
    for label, answer in (("Done", "done"), ("Snooze 10 min", "snooze"), ("Not now", "notnow")):
        await emit(page, reminder_event())
        await page.until("!!document.querySelector('.toast')", "the reminder")
        if label == "Done":
            results[f"{t}: a break reminder is a notice with Done, Snooze 10 min and Not now"] = await page.js("[...document.querySelectorAll('.toast .toast-action')].map(b => b.textContent.trim())") == ["Done", "Snooze 10 min", "Not now"]
            await page.shot(f"reminder-{theme}")
        await page.js(f"[...document.querySelectorAll('.toast .toast-action')].find(b => b.textContent.trim() === {json.dumps(label)}).click()")
        await page.until("!document.querySelector('.toast')", f"closed after {label}")
        results[f"{t}: {label} posts the answer {answer} for the rule"] = f'POST /api/tracker/reminder {{"answer": "{answer}", "rule": "stretch"}}' in calls()
    await open_page(env, theme, 1200, 820, hash=HASH, settings={"enabled": True})
    await page.until("!!document.querySelector('input[aria-label=\"Stretch reminder\"]')", "the breaks card")
    results[f"{t}: the breaks card shows the defaults: stretch 50, eyes 20, lunch from 12:00"] = await page.js("(() => { const q = (l) => document.querySelector(`[aria-label=\"${l}\"]`); return q('Stretch reminder').checked && q('Eyes reminder').checked && q('Lunch reminder').checked && q('Lunch from').value === '12:00' && !q('Speak the reminders').checked; })()")
    await page.js("document.querySelector('input[aria-label=\"Stretch reminder\"]').click()")
    await asyncio.sleep(0.3)
    results[f"{t}: switching stretch off saves it with its minutes"] = any('"stretch": {"min": 50, "on": false}' in c for c in calls())
    await page.js("document.querySelector('input[aria-label=\"Speak the reminders\"]').click()")
    await asyncio.sleep(0.3)
    results[f"{t}: speaking them is an opt-in that is saved"] = any('"spoken": true' in c and '"breaks"' in c for c in calls())
    await page.shot(f"breaks-{theme}")


async def evidence_checks(env, results, theme):
    page = env.page
    t = f"{theme}/1200x820 evidence"
    await open_page(env, theme, 1200, 820, hash=HASH, settings={"enabled": True, "evidence": {"git": True, "shell": True, "gh": True}})
    await page.until("!!document.querySelector('[data-testid=evidence-git]')", "the evidence card")
    text = lambda n: page.js(f"document.querySelector('[data-testid=evidence-state-{n}]').textContent")
    results[f"{t}: there is one switch per source, eight in all, all off unless the owner turned them on"] = await page.js("document.querySelectorAll('[data-testid^=evidence-state-]').length") == 8 and await text("microphone") == "Off"
    results[f"{t}: a source that is on says how many it found"] = "3 found" in await text("git") and "12 found" in await text("shell")
    results[f"{t}: a source that cannot be read says why and is not shown as zero"] = (await text("gh")).startswith("Not available: gh is not installed") and "0 found" not in await text("gh")
    results[f"{t}: a source that is off says Off"] = await text("ide") == "Off"
    await page.js("document.querySelector('input[aria-label=\"Evidence: Browser history\"]').click()")
    await asyncio.sleep(0.4)
    results[f"{t}: switching a source on saves only that switch"] = any('"evidence": {"browser": true}' in c for c in calls())
    results[f"{t}: and its state follows: not available with the reason"] = (await text("browser")).startswith("Not available: no Brave")
    await page.js(f"{button('Collect today')}.click()")
    await asyncio.sleep(0.4)
    results[f"{t}: Collect today posts a run and shows what was kept"] = "POST /api/time/evidence/collect" in calls() and "1 item(s) kept for 2026-11-30" in await page.js("document.querySelector('[data-testid=evidence-total]').textContent")
    results[f"{t}: the card does not scroll sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth + 1")
    await page.js("document.querySelector('[data-testid=evidence-git]').scrollIntoView({block: 'center'})")
    await page.shot(f"evidence-{theme}")


async def narrow(env, results, theme):
    page = env.page
    await open_page(env, theme, 700, 500, hash=HASH, settings={"enabled": True})
    await page.until("!!document.querySelector('.trk-block')", "the page at 700x500")
    await page.js("document.querySelector('.trk-head').click()")
    results[f"700x500 {theme}: the page does not scroll sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth + 1")
    await page.shot(f"narrow-{theme}")


async def main():
    results = {}
    async with Env("kagent-tracker", tempfile.gettempdir() + "/kagent-v003-tracker-web-shots") as env:
        for theme in ("dark", "light"):
            await chip_checks(env, results, theme)
            await page_checks(env, results, theme)
            await k2_checks(env, results, theme)
            await breaks_checks(env, results, theme)
            await evidence_checks(env, results, theme)
            await narrow(env, results, theme)
        # The refusal of a bad ticket key (a 400 the check asks for) is logged by the browser.
        errors = [e for e in env.page.errors if "/api/tracker/current" not in str(e)]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
