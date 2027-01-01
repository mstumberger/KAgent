#!/usr/bin/env python3
"""The shell (docs/specs/shell.md) in headless Chrome against a mocked API: the router (each address opens its place, reload, old links,
the token never in the address or the history, Back and Forward by button, key and mouse button, an open menu closes first, scroll is
restored), the matrix of every page at every size with zero findings, the conversation menu (rename, move, drag, archive, delete and undo), the
window's ready (section 10.8) and the main window's own bar (section 10.9).

Dark and light; screenshots in /tmp/kagent-v003-shell-shots/test/. Run from the repo root with KAGENT_DIST set to a build of web/
(`npx vite build --outDir <dir>`)."""
import tempfile
import asyncio, json, os, sys
import picker_web_lib as lib
import shell_matrix_lib as M
from picker_web_lib import Env, calls, report
from shell_web_lib import DATA, hist, press
from shell_router_web import router
from shell_conversations_web import conversations

SHOTS = tempfile.gettempdir() + "/kagent-v003-shell-shots/test"


async def tickets(env, results, theme):
    """The window's one-time ticket (shell.md section 10.4): exchanged once and gone from the address; a used one and an old
    `#token=` address are refused with their sentences, and nothing is stored."""
    t = theme
    page = env.page
    await env.open(theme, **DATA)
    cur, urls = await hist(page)
    results[f"{t}: the window opens with a ticket: the token is stored, the fragment is gone"] = await page.js("localStorage.getItem('kagent.token') === 'abc123' && location.hash === ''") and all("ticket=" not in u and "abc123" not in u for u in urls)
    for frag, sentence, name in (("ticket=used0", "ticket is used or expired", "a used ticket"), ("token=abc123", "no longer accepted there", "an address with the token")):
        await page.js("localStorage.removeItem('kagent.token')")
        # From another document: a fragment change of the same address would not load the page again.
        await page.send("Page.navigate", url="about:blank")
        await page.send("Page.navigate", url=f"http://127.0.0.1:{lib.PORT}/#{frag}")
        await page.until("!!document.querySelector('.gate [role=alert]')", f"the gate for {name}")
        cur, urls = await hist(page)
        results[f"{t}: {name} is refused with its sentence, nothing stored, the fragment gone"] = sentence in await page.js("document.querySelector('.gate').innerText") and await page.js("localStorage.getItem('kagent.token') === null && location.hash === ''") and frag not in urls[cur]
    await page.shot(f"refused-{theme}")


SOCKET_TICKETS = {"fail": 0, "asked": 0}


def socket_ticket_route(method, path, body):
    """The ticket of the sockets (token-guard.md section 4.2): a new one each time; `fail` answers 503 that many times (the network
    or the daemon gone for a moment)."""
    if path == "/api/socket-ticket" and method == "POST":
        SOCKET_TICKETS["asked"] += 1
        if SOCKET_TICKETS["fail"] > 0:
            SOCKET_TICKETS["fail"] -= 1
            return 503, {"error": {"code": "unavailable", "message": "the daemon is starting"}}
        return 200, {"ticket": f"{SOCKET_TICKETS['asked']:064x}", "expiresInSecs": 30}
    return None


lib.ROUTES.append(socket_ticket_route)
# After the stand-in socket of picker_web_lib: every address the page opens is recorded.
RECORD_SOCKETS = "(() => { const F = window.WebSocket; window.__wsurls = []; window.WebSocket = function (url, ...rest) { window.__wsurls.push(String(url)); return new F(url, ...rest); }; Object.assign(window.WebSocket, { OPEN: 1, CONNECTING: 0, CLOSING: 2, CLOSED: 3 }); })();"


async def socket_tickets(env, results, theme):
    """The events socket opens with a one-time ticket and never the token (token-guard.md section 4.2); after a network break, and
    after the daemon went away and came back, the page asks a new ticket and connects again by itself."""
    t, page = theme, env.page
    SOCKET_TICKETS.update(fail=0, asked=0)
    await env.open(theme, init=RECORD_SOCKETS, **DATA)
    await page.until("window.__wsurls.some(u => u.includes('/ws?'))", "the events socket")
    first = [u for u in await page.js("window.__wsurls") if "/ws?" in u]
    token = await page.js("localStorage.getItem('kagent.token')")
    results[f"{t}: the events socket opens with a ticket and the token is in no socket address"] = bool(token) and len(first) == 1 and "/ws?ticket=" in first[0] and all(token not in u for u in await page.js("window.__wsurls"))
    # A network break: the socket closes and the first ticket request fails; the page tries again with its backoff.
    SOCKET_TICKETS["fail"] = 1
    asked = SOCKET_TICKETS["asked"]
    await page.js("window.__socks.filter(s => s.onclose).forEach(s => s.onclose()); 0")
    await page.until("window.__wsurls.filter(u => u.includes('/ws?')).length >= 2", "the socket again after a network break", 12)
    urls = [u for u in await page.js("window.__wsurls") if "/ws?" in u]
    results[f"{t}: after a network break the page asks a new ticket and connects again by itself"] = SOCKET_TICKETS["asked"] == asked + 2 and urls[1] != urls[0] and "ticket=" in urls[1]
    # The daemon restarted: the socket closes, a new ticket opens a new one; nothing is shown to the owner.
    await page.js("window.__socks.slice(-1).forEach(s => s.onclose && s.onclose()); 0")
    await page.until("window.__wsurls.filter(u => u.includes('/ws?')).length >= 3", "the socket again after a daemon restart", 12)
    urls = [u for u in await page.js("window.__wsurls") if "/ws?" in u]
    results[f"{t}: after a daemon restart a fresh ticket opens the socket, the owner does nothing"] = len(set(urls)) == 3 and not await page.js("!!document.querySelector('.gate [role=alert]')")


async def matrix(env, results):
    """The matrix of every page at every size, dark and light: any finding fails (shell.md section 3)."""
    found = await M.run_matrix(env, tempfile.gettempdir() + "/kagent-v003-shell-shots/after")
    bad = {k: v for k, v in found.items() if v}
    for (theme, page, size), fs in sorted(bad.items()):
        for f in fs[:3]:
            print(f"FINDING {theme} {page} {size}: {f['kind']} {f['at'][:60]} | {f['detail'][:80]}")
    results[f"the matrix of {len(found)} cells (every page, every size, dark and light) has no finding"] = not bad


def source_has_no_native_select(results):
    """The source-level half of the rule (the matrix cannot open every dialog): a `<select` anywhere in web/src fails."""
    found = M.native_selects_in_source()
    if found:
        print("NATIVE SELECT in the source:", found)
    results["no `<select` in web/src outside the dropdown's own files"] = not found


MAXIMIZED = {"on": False}


def window_calls(method, path, body):
    """The window routes of the daemon, recorded (the stand-in has none of its own). A maximize toggles the stand-in's state."""
    if path in ("/api/ui/window", "/api/ui/frame", "/api/ui/ready") and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body)}")
        if path == "/api/ui/window" and isinstance(body, dict) and "maximize" in body:
            MAXIMIZED["on"] = not MAXIMIZED["on"]
            return 200, {"ok": True, "maximized": MAXIMIZED["on"]}
        return 200, {"ok": True}
    return None


lib.ROUTES.append(window_calls)
READY = "POST /api/ui/ready null"
READY_COMPACT = 'POST /api/ui/ready {"layout": "compact"}'  # the switch names the layout it painted (shell.md section 10.14)


async def window_ready(env, results, theme):
    """W2 (shell.md section 10.8): the first paint is the theme's background before any script, the policy still holds, and the
    window's page says `ready` once after its first paint and again after a switch of layout; a browser tab says nothing."""
    t, page = theme, env.page
    html = open(os.path.join(lib.DIST, "index.html")).read()
    module = html.find('type="module"')
    results[f"{t}: index.html paints the dark background and reads the stored theme before any script of the app"] = 0 < html.replace(" ", "").find("html{background:#0b1020}") < module and 0 < html.find("kagent.theme") < module and "#eef2fa" in html
    results[f"{t}: the Content Security Policy still holds (inline allowed only as before, nothing remote)"] = "default-src 'self'; script-src 'self' 'unsafe-inline' blob:; style-src 'self' 'unsafe-inline'" in html and "frame-src 'none'" in html and "connect-src 'self'" in html
    await env.open(theme, query="?app", **DATA)
    await asyncio.sleep(0.6)
    results[f"{t}: the window's page posts ready once after its first paint"] = calls().count(READY) == 1
    await page.click(".winbtns [aria-label='Shrink to widget']")
    await page.until("!!document.querySelector('.widget-status')", "the widget")
    await asyncio.sleep(0.6)
    results[f"{t}: after a switch of layout it posts ready again naming the layout, after the daemon was asked for the window"] = calls().count(READY) == 1 and calls().count(READY_COMPACT) == 1 and calls().index('POST /api/ui/window {"mode": "compact"}') < len(calls()) - 1 and calls()[-1] == READY_COMPACT
    # The stored theme paints before the app: a light theme sets the background on the page's first script.
    await env.open("light", **DATA)
    results[f"{t}: with the light theme stored the page's background is the light one from the first script"] = await page.js("document.documentElement.style.background") in ("rgb(238, 242, 250)", "#eef2fa")
    await env.open(theme, **DATA)
    await asyncio.sleep(0.4)
    results[f"{t}: a page in a browser tab posts no ready"] = READY not in calls()


async def main_bar_layout(env, results, theme):
    """The place of the main window's bar and of its buttons (in both themes)."""
    t, page = theme, env.page
    MAXIMIZED["on"] = False
    await env.size(1200, 820)
    await env.open(theme, query="?app", **DATA)
    await page.until("!!document.querySelector('.winbar')", "the main window's bar")
    results[f"{t}: the bar runs across the top of the view"] = await page.js("(() => { const b = document.querySelector('.winbar').getBoundingClientRect(), v = document.querySelector('.view').getBoundingClientRect(); return b.top < 8 && b.width >= v.width - 2 && b.height >= 24; })()")
    results[f"{t}: the buttons are reachable (no edge covers them)"] = all([await page.js(f"(() => {{ const b = document.querySelector('{sel}'), r = b.getBoundingClientRect(); return document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)?.closest('button') === b; }})()") for sel in (".winbar-max", ".winbar-close")])


async def main_bar(env, results, theme):
    """W3 (shell.md section 10.9): the main window has no system frame; the page's bar moves it, a double click and its Maximize button maximize
    and restore it, Close hides it, and the resize edges resize it (not while maximized). A browser tab and the widget have none of it."""
    t, page = theme, env.page
    await main_bar_layout(env, results, theme)
    results[f"{t}: the bar holds Shrink to widget, Minimize, Maximize, then Close window"] = await page.js("[...document.querySelectorAll('.winbar button')].map(b => b.getAttribute('aria-label')).join()") == "Shrink to widget,Minimize,Maximize,Close window"
    results[f"{t}: Maximize says what it does"] = await page.js("document.querySelector('.winbar-max').title === 'Maximize the window'")
    results[f"{t}: the eight resize edges are there (the window has no frame)"] = await page.js("document.querySelectorAll('.rz').length") == 8
    # The empty part of the bar: left of the buttons.
    x, y = await page.js("(() => { const b = document.querySelector('.winbar').getBoundingClientRect(); return [b.x + b.width / 2, b.y + b.height / 2]; })()")
    lib.CALLS.clear()
    await press(page, x, y)
    await asyncio.sleep(0.3)
    results[f"{t}: pointer down on the bar starts the daemon's move and the release stops it"] = [c for c in calls() if "/api/ui/frame" in c][:2] == ['POST /api/ui/frame {"drag": "move"}', 'POST /api/ui/frame {"drag": "stop"}']
    # Two presses within 400 ms are a double click: wait longer than that after the drag above.
    await asyncio.sleep(0.5)
    lib.CALLS.clear()
    await press(page, x, y, 1)
    await press(page, x, y, 2)
    await asyncio.sleep(0.4)
    results[f"{t}: a double click on the bar asks to maximize, and starts no second drag"] = calls().count('POST /api/ui/window {"maximize": "toggle"}') == 1 and calls().count('POST /api/ui/frame {"drag": "move"}') == 1
    results[f"{t}: maximized: the button says Restore and the resize edges are gone"] = await page.js("(() => { const b = document.querySelector('.winbar-max'); return b.getAttribute('aria-label') === 'Restore' && b.title === 'Restore the window' && !document.querySelector('.rz'); })()")
    lib.CALLS.clear()
    await page.click(".winbar-max")
    await asyncio.sleep(0.3)
    results[f"{t}: Restore asks again and the edges come back"] = calls() == ['POST /api/ui/window {"maximize": "toggle"}'] and await page.js("document.querySelector('.winbar-max').getAttribute('aria-label') === 'Maximize' && document.querySelectorAll('.rz').length === 8")
    lib.CALLS.clear()
    await page.click(".winbar-max")
    await asyncio.sleep(0.3)
    results[f"{t}: a click on a button of the bar starts no drag"] = not any("/api/ui/frame" in c for c in calls())
    await page.shot(f"main-bar-{theme}")
    await env.open(theme, **DATA)
    results[f"{t}: a browser tab has no bar and no resize edges"] = await page.js("!document.querySelector('.winbar, .rz')")


async def main():
    results = {}
    source_has_no_native_select(results)
    async with Env("kagent-shell-test", SHOTS, settle=True) as env:
        # What does not depend on the theme or the size runs once (factory.md section 11.6); the light theme keeps the bar's place and the matrix.
        await router(env, results, "dark")
        await tickets(env, results, "dark")
        await socket_tickets(env, results, "dark")
        await window_ready(env, results, "dark")
        await main_bar(env, results, "dark")
        await main_bar_layout(env, results, "light")
        await conversations(env, results, "dark")
        await matrix(env, results)
        # The 404s are routes of the stand-in; the 409 is the refusal of a delete the suite asked for; the 401 the used ticket; the 503
        # the socket ticket refused on purpose during the network break.
        errors = [e for e in env.page.errors if "404" not in e and "409" not in e and "401" not in e and "503" not in e]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


if not os.path.isfile(os.path.join(lib.DIST, "index.html")):
    sys.exit(f"test-shell-web: no build of the window in {lib.DIST}. Make one (cd web && npx vite build --outDir /tmp/kagent-dist) and set KAGENT_DIST to its folder.")
sys.exit(asyncio.run(main()))
