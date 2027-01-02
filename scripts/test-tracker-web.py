#!/usr/bin/env python3
"""The time tracker in the window (docs/specs/time-tracker.md section 9), in headless Chrome against a mocked API.

The mock and the page driver are picker_web_lib.py; this suite adds the `/api/tracker` routes to it (its `ROUTES` hook), so no daemon is asked and
nothing is recorded. The window's event stream is its FAKE_WS: a check feeds the page a `trackerChanged` event (`window.__emit`), as the daemon does.
Checks: the chip in the sidebar's status row (the title bar until 2026-11-30) (tracking, paused, hidden when off or outside the hours, in every view, no way to close it), its popover (Pause,
Resume, Forget), the page Settings -> Time tracker (the switch, the state and the session line, the hours, the lists, retention, Delete everything
after a confirmation) and Today (blocks, their activities, deleting one). Dark at 1200x820 (layout and colour in both themes), the widget at 340x460, the page at 700x500;
screenshots go to /tmp/kagent-v003-tracker-web-shots/. Run from the repo root with KAGENT_DIST set to a build of web/ (`npx vite build --outDir <dir>`) and
the two port variables."""
import tempfile
import asyncio, json, sys
import picker_web_lib as lib
from picker_web_lib import Env, calls, report
import footprint_web_mock  # answers /api/footprint/growth for the card of Overview
from tracker_web_lib import CHIP, HASH, HOURS, LABEL, POP, STATE, button, emit, open_page, route, view
from tracker_k2_web import breaks_checks, evidence_checks, k2_checks


lib.ROUTES.append(route)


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
    await lib.in_themes(page, results, f"{t}: the popover says nothing about titles and stays inside the window", f"(() => {{ const r = document.querySelector('{POP}').getBoundingClientRect(); return r.left >= 0 && r.right <= innerWidth && r.bottom <= innerHeight && !document.querySelector('{POP}').innerText.includes('main.rs'); }})()")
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
    await lib.in_themes(page, results, f"{t}: the widget shows the chip and its popover fits", f"(() => {{ const r = document.querySelector('{POP}').getBoundingClientRect(); return r.left >= 0 && r.right <= innerWidth && r.bottom <= innerHeight && r.width > 200 && document.documentElement.scrollWidth <= innerWidth + 1; }})()")
    await page.shot(f"widget-{theme}")


# While `__hold` is set the next answer of GET /api/tracker stays in the page until `__release()`; with `__lose` the next Pause reaches the daemon
# and its answer is lost.
SLOW = """(() => {
  const real = window.fetch;
  window.fetch = async (url, init) => {
    const path = new URL(url, location.href).pathname, method = init?.method ?? 'GET';
    const hold = window.__hold && path === '/api/tracker' && method === 'GET';
    if (hold) window.__hold = false;
    const answer = await real(url, init);
    if (hold) await new Promise((go) => { window.__release = go; });
    if (window.__lose && path === '/api/tracker/pause') { window.__lose = false; throw new TypeError('the answer was lost'); }
    return answer;
  };
})()"""


async def order_checks(env, results, theme):
    """An older answer never replaces a newer one (section 9): the first read is held, something newer is shown, then the first answer arrives."""
    page = env.page
    t = f"{theme}/1200x820 order"
    changed = {"type": "trackerChanged"}

    async def held(old, now):
        """A read that the daemon answered with `old` and that is still on its way, while the daemon is at `now`."""
        await open_page(env, theme, 1200, 820, settings={"enabled": True}, state=now)
        await page.until(f"!!document.querySelector('{CHIP}')", "the chip")
        await page.js(SLOW)
        STATE["view"] = view(state=old)
        await page.js(f"window.__hold = true; window.__emit({json.dumps(changed)})")
        await page.until("!!window.__release", "the held answer")
        STATE["view"] = view(state=now)

    async def late():
        """The held answer arrives; the time is for what must not happen."""
        await page.js("window.__release()")
        await asyncio.sleep(0.4)

    await held("paused", "recording")
    await emit(page, changed)
    await late()
    results[f"{t}: of two reads the newer one stays when the first answer comes last"] = await page.js(f"{LABEL} === 'tracking'")

    await held("recording", "recording")
    await page.click(f"{CHIP} button")
    await page.js(f"{button('Pause 15 min')}.click()")
    await page.until(f"{LABEL} === 'paused'", "paused")
    await late()
    results[f"{t}: a read from before Pause does not undo it"] = await page.js(f"{LABEL} === 'paused'")

    await held("recording", "recording")
    await page.click(f"{CHIP} button")
    await page.js(f"window.__lose = true; {button('Pause 15 min')}.click()")
    await page.until(f"{LABEL} === 'paused'", "paused, read again")
    await late()
    results[f"{t}: after a Pause whose answer was lost the state read again stays"] = await page.js(f"{LABEL} === 'paused'")

    await held("recording", "recording")
    lib.STUB["settings"]["tracker"] = {"enabled": False}
    await emit(page, {"type": "settingsChanged", "settings": lib.STUB["settings"]})
    await page.until(f"!document.querySelector('{CHIP}')", "no chip when switched off")
    await late()
    results[f"{t}: a read from before the switch was turned off does not bring the chip back"] = await page.js(f"!document.querySelector('{CHIP}')")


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
    await open_page(env, theme, 1200, 820, hash=HOURS, settings={"enabled": True})
    await page.until("!!document.querySelector('textarea[name=excludeTitles]')", "the hours page")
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
    await open_page(env, theme, 1200, 820, hash=HASH, settings={"enabled": True})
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
    await lib.in_themes(page, results, f"700x500 {theme}: the page does not scroll sideways", "document.documentElement.scrollWidth <= innerWidth + 1")
    await page.shot(f"narrow-{theme}")


async def main():
    results = {}
    async with Env("kagent-tracker", tempfile.gettempdir() + "/kagent-v003-tracker-web-shots", settle=True) as env:
        # Once, in the dark theme: what depends on the theme is measured in both by lib.in_themes (factory.md section 11.6).
        await chip_checks(env, results, "dark")
        await order_checks(env, results, "dark")
        await page_checks(env, results, "dark")
        await k2_checks(env, results, "dark")
        await breaks_checks(env, results, "dark")
        await evidence_checks(env, results, "dark")
        await narrow(env, results, "dark")
        # The refusal of a bad ticket key (a 400 the check asks for) is logged by the browser.
        errors = [e for e in env.page.errors if "/api/tracker/current" not in str(e)]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
