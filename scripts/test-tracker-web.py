#!/usr/bin/env python3
"""The time tracker in the window (docs/specs/time-tracker.md section 9), in headless Chrome against a mocked API.

The mock and the page driver are picker_web_lib.py; this suite adds the `/api/tracker` routes to it (its `ROUTES` hook), so no daemon is asked and
nothing is recorded. The window's event stream is its FAKE_WS: a check feeds the page a `trackerChanged` event (`window.__emit`), as the daemon does.
Checks: the title bar chip (tracking, paused, hidden when off or outside the hours, in every view, no way to close it), its popover (Pause,
Resume, Forget), the page Settings -> Time tracker (the switch, the state and the session line, the hours, the lists, retention, Delete everything
after a confirmation) and Today (blocks, their activities, deleting one). Dark and light at 1200x820, the widget at 340x460, the page at 700x500;
screenshots go to /tmp/kagent-v003-tracker-web-shots/. Run from the repo root with KAGENT_DIST set to a build of web/ (`npx vite build --outDir <dir>`) and
the two port variables."""
import asyncio, json, sys, time
import picker_web_lib as lib
from picker_web_lib import Env, calls, report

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
        {"start": a[0]["start"], "end": a[1]["end"], "seconds": 2400, "kind": "work", "project": "kagent", "folder": "", "branch": "KA-31-tracker", "activities": a},
        {"start": b[0]["start"], "end": b[0]["end"], "seconds": 600, "kind": "outside", "project": "", "folder": "", "branch": "", "activities": b}]}


STATE = {"view": view(), "day": day()}


def route(method, path, body):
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


async def open_page(env, theme, w, h, query="", hash="", ready=None, settings=None, **view_kw):
    STATE["view"], STATE["day"] = view(**view_kw), day()
    lib.STUB["settings"].pop("tracker", None)
    if settings is not None:
        lib.STUB["settings"]["tracker"] = settings
    await env.size(w, h)
    await env.open(theme, query=query, hash=hash, ready=ready)


async def chip_checks(env, results, theme):
    page = env.page
    t = f"{theme}/1200x820"
    await open_page(env, theme, 1200, 820, settings={"enabled": True})
    await page.until(f"!!document.querySelector('{CHIP}')", "the chip from GET /api/tracker")
    results[f"{t}: the chip is in the title bar, a clock and the word tracking"] = await page.js(f"(() => {{ const c = document.querySelector('{CHIP}'); return !!c.closest('header') && !!c.querySelector('svg') && {LABEL} === 'tracking' && c.dataset.state === 'tracking'; }})()")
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
        await page.js(f"location.hash = '#token=abc123&view={v}'; location.reload()")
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


async def narrow(env, results, theme):
    page = env.page
    await open_page(env, theme, 700, 500, hash=HASH, settings={"enabled": True})
    await page.until("!!document.querySelector('.trk-block')", "the page at 700x500")
    await page.js("document.querySelector('.trk-head').click()")
    results[f"700x500 {theme}: the page does not scroll sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth + 1")
    await page.shot(f"narrow-{theme}")


async def main():
    results = {}
    async with Env("kagent-tracker", "/tmp/kagent-v003-tracker-web-shots") as env:
        for theme in ("dark", "light"):
            await chip_checks(env, results, theme)
            await page_checks(env, results, theme)
            await narrow(env, results, theme)
        errors = list(env.page.errors)
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
