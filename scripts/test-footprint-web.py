#!/usr/bin/env python3
"""The card "Power and growth" of System, Overview (footprint.md section 7.6), in headless Chrome against the mocked API
(picker_web_lib.py; this suite adds `/api/footprint/growth` and `/api/footprint/sweep` through its `ROUTES` hook). Dark and light at
1200x820, and 700x500; screenshots go to /tmp/kagent-v003-footprint-shots/. Run from the repo root with KAGENT_DIST set to a build of web/
(`npx vite build --outDir <dir>`) and the two port variables (KAGENT_TEST_PORT, KAGENT_TEST_CDP)."""
import tempfile
import asyncio, sys
import picker_web_lib as lib
from picker_web_lib import Env, calls, report

HASH = "&view=system"
from footprint_web_mock import CONSUMERS, MB, STATE, growth


async def open_card(env, theme, g):
    STATE["g"] = g
    STATE["fail"] = False
    await env.open(theme, hash=HASH)
    await env.page.until("!!document.querySelector('.pg .pg-state')", "the Power and growth card")


async def checks(env, results, theme):
    page = env.page
    t = f"{theme} 1200x820"
    await env.size(1200, 820)
    await open_card(env, theme, growth())
    results[f"{t}: on mains the card says so and no consumer is marked slowed"] = await page.js("document.querySelector('.pg-state').textContent === 'On mains' && document.querySelectorAll('.pg-slowed li').length === 8 && [...document.querySelectorAll('.pg-slowed li')].every(l => l.dataset.slowed === 'false' && l.textContent.includes('normal'))")
    results[f"{t}: the stores show size against cap, and a store without a cap says so"] = await page.js("(() => { const s = id => document.querySelector(`.pg-store[data-id=${id}]`).textContent; return s('logs').includes('4.0 MB of 50.0 MB') && s('screenshots').includes('7.0 MB of 500.0 MB') && s('audit').includes('no cap') && !document.querySelector('.pg-over'); })()")
    results[f"{t}: the last sweep says what it trimmed and what it left, with the reason"] = await page.js("(() => { const l = document.querySelector('.pg-last').textContent; return l.includes('screenshots 12 file(s), 3.0 MB') && l.includes('logs 2 file(s), 90 KB') && l.includes('app-profile is in use'); })()")
    results[f"{t}: the models line names what KAgent keeps loaded and the last unload"] = await page.js("(() => { const m = document.querySelector('.pg-models').textContent; return m.includes('qwen2.5:7b (kept 600 s') && m.includes('Keep-alive 10 min') && m.includes('gemma3:4b unloaded'); })()")
    await page.shot(f"mains-{theme}")
    # --- Sweep now: one POST (the owner's click), and the card shows the new sweep
    await page.js("document.querySelector('.pg-sweep').click()")
    await page.until("document.querySelector('.pg-trimmed') && document.querySelector('.pg-trimmed').textContent === 'nothing to trim'", "the new sweep")
    results[f"{t}: Sweep now is one POST and the card shows the result"] = calls().count("POST /api/footprint/sweep") == 1
    # --- on battery
    await open_card(env, theme, growth(battery=True))
    results[f"{t}: on battery it says since when, with the charge, and every consumer says what it does"] = await page.js("(() => { const s = document.querySelector('.pg-power').textContent; return s.includes('On battery since') && s.includes('63 %') && document.querySelectorAll('.pg-slowed li[data-slowed=true]').length === 8 && document.querySelector('[data-consumer=quota]').textContent.includes('every 4 times as long') && document.querySelector('[data-consumer=weekly_check]').textContent.includes('postponed until mains'); })()")
    await page.shot(f"battery-{theme}")
    await open_card(env, theme, growth(battery=True, saver=False))
    results[f"{t}: with the saver off the reading is shown and nothing is marked slowed"] = await page.js("document.querySelector('.pg-power').textContent.includes('battery saver is off') && document.querySelectorAll('.pg-slowed li[data-slowed=true]').length === 0")
    # --- over a cap, and no sweep yet
    await open_card(env, theme, growth(over=True, sweep=None))
    results[f"{t}: a store over its cap is marked, and before the first sweep the card says none has run"] = await page.js("document.querySelector('.pg-store[data-id=logs]').dataset.over === 'true' && document.querySelector('.pg-over').textContent.includes('over its cap') && document.querySelector('.pg-never').textContent.includes('No sweep has run yet')")
    results[f"{t}: a store's title says what is trimmed and what never is"] = await page.js("document.querySelector('.pg-store[data-id=logs]').title.includes('the oldest file first') && document.querySelector('.pg-store[data-id=logs]').title.includes('never: a file of the last 24 hours')")
    # --- the route fails: the card is not shown, the rest of Overview is
    STATE["fail"] = True
    await env.open(theme, hash=HASH)
    await page.until("!!document.querySelector('.footprint .fp-row')", "the footprint card without the growth card")
    results[f"{t}: when the growth route fails the card is left out and the cost card stays"] = await page.js("!document.querySelector('.pg')")


async def narrow(env, results, theme):
    page = env.page
    await env.size(700, 500)
    await open_card(env, theme, growth(battery=True, over=True))
    results[f"{theme} 700x500: no horizontal scroll with the card"] = await page.js("document.documentElement.scrollWidth <= innerWidth && document.querySelector('.pg').scrollWidth <= document.querySelector('.pg').clientWidth + 1")
    await page.shot(f"narrow-{theme}")
    await env.size(1200, 820)


SET_VIS = "window.__vis = v => { Object.defineProperty(document, 'visibilityState', {get: () => v, configurable: true}); document.dispatchEvent(new Event('visibilitychange')); }; true"
HIDE = "window.__vis('hidden'); true"
SHOW = "window.__vis('visible'); true"


async def idle(env, results, theme):
    """footprint.md section 8.5: a hidden page stops its timers, catches up on return; section 8.2: the draft and the place survive the window."""
    page = env.page
    t = f"{theme} idle"
    await env.size(1200, 820)
    await env.open(theme, hash=HASH)
    await page.until("!!document.querySelector('.footprint .fp-row')", "the footprint card")
    await page.js(SET_VIS)
    await page.js("window.__n = 0; window.__f = []; const of = window.fetch; window.fetch = (u, ...a) => { window.__f.push(String(u)); return of(u, ...a); }; setInterval(() => { window.__n++; }, 50); true")
    await asyncio.sleep(0.5)
    results[f"{t}: a visible page runs its timers"] = await page.js("window.__n >= 4 && window.__kagentIdle.activeIntervals() >= 1")
    await page.js(HIDE)
    await asyncio.sleep(0.2)
    stopped = await page.js("window.__n")
    await asyncio.sleep(0.6)
    results[f"{t}: a hidden page stops every timer (none runs, the counter stands still)"] = await page.js(f"window.__kagentIdle.isIdle() && window.__kagentIdle.activeIntervals() === 0 && window.__n === {stopped}")
    await page.js("window.__f.length = 0; true")
    await asyncio.sleep(5.3)
    quiet = await page.js("window.__f.length")
    results[f"{t}: a hidden page makes no requests of its own"] = quiet == 0
    await page.js(SHOW)
    await asyncio.sleep(0.8)
    results[f"{t}: shown again, the timers run and the page reads state, sessions and the open conversation once"] = await page.js("window.__n > " + str(stopped) + " && !window.__kagentIdle.isIdle() && ['/api/state', '/api/sessions'].every(p => window.__f.some(u => u.includes(p)))")
    results[f"{t}: a short blink (under 5 s) reads nothing again"] = await page.js("(async () => { window.__f.length = 0; window.__vis('hidden'); await new Promise(r => setTimeout(r, 300)); window.__vis('visible'); await new Promise(r => setTimeout(r, 300)); return !window.__f.some(u => u.includes('/api/sessions')); })()")


async def survives_the_window(env, results, theme):
    page = env.page
    t = f"{theme} reopen"
    reopen = lambda: page.send("Page.navigate", url=f"http://127.0.0.1:{lib.PORT}/?app&resume#ticket=abc123")
    await env.open(theme, hash=HASH)
    await page.until("!!document.querySelector('.footprint .fp-row')", "system view")
    results[f"{t}: the place is kept in the profile"] = await page.js("localStorage.getItem('kagent.place') === '/system'")
    await reopen()
    await page.until("!!document.querySelector('#sidebar-toggle')", "the window opened again")
    await asyncio.sleep(0.6)
    results[f"{t}: a window the daemon opens again (`resume`) comes back to the place it was closed at"] = await page.js("location.pathname === '/system'")
    await page.send("Page.navigate", url=f"http://127.0.0.1:{lib.PORT}/?app#ticket=abc123")
    await page.until("!!document.querySelector('#sidebar-toggle')", "an app window without resume")
    await asyncio.sleep(0.6)
    results[f"{t}: an address that does not ask to resume opens the chat as before"] = await page.js("location.pathname === '/chat' || location.pathname === '/'  || location.pathname.startsWith('/chat/')")
    # The composer: text typed and not sent is in the profile, and in the composer of the next window.
    await env.open(theme)
    await page.until("!!document.querySelector('.composer')", "the composer")
    await page.js("window.dispatchEvent(new CustomEvent('kagent-composer', {detail: 'half a message'})); true")
    await asyncio.sleep(0.6)
    results[f"{t}: unsent composer text is written to the profile"] = await page.js("localStorage.getItem('kagent.draft') === 'half a message'")
    await reopen()
    await page.until("!!document.querySelector('.composer')", "the composer of the next window")
    await asyncio.sleep(0.4)
    results[f"{t}: the next window's composer has it again"] = await page.js("[...document.querySelectorAll('.composer textarea, .composer input:not([type=file])')].some(e => e.value === 'half a message')")


async def main():
    results = {}
    async with Env("kagent-footprint", tempfile.gettempdir() + "/kagent-v003-footprint-shots") as env:
        for theme in ("dark", "light"):
            await checks(env, results, theme)
            await narrow(env, results, theme)
        await idle(env, results, "dark")
        await survives_the_window(env, results, "dark")
        errors = [e for e in env.page.errors if "500" not in str(e)]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
