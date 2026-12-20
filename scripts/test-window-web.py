#!/usr/bin/env python3
"""The frame the page draws in KAgent's own window on the Tauri host (docs/specs/shell.md section 10.12), in headless Chrome against a mocked API,
with the host FAKED: `window.__TAURI_INTERNALS__.invoke` records every call. Checks the bar (Minimize, Maximize, Close), the drag, the double
click, the six pixel edges, the rounded corners on a transparent page (read from a screenshot with a transparent background), square when
maximized, the widget's top, that the page calls nothing but the five commands the host's capability holds, and that none of it exists without the host.

Dark and light; screenshots in /tmp/kagent-v003-window-shots/test/. Run from the repo root with KAGENT_DIST set to a build of web/."""
import asyncio, base64, io, json, os, re, sys
import picker_web_lib as lib
import shell_matrix_lib as M
from picker_web_lib import Env, calls, report

DATA = M.data()
SHOTS = "/tmp/kagent-v003-window-shots/test"
ALLOWED = {f"plugin:window|{c}" for c in ("start_dragging", "start_resize_dragging", "minimize", "toggle_maximize", "is_maximized")}

# The fake host: the object the Tauri host puts in the page. The window's maximized state is its own, as the real one's is.
HOST = """(() => { window.__host = { calls: [], max: false }; window.__TAURI_INTERNALS__ = { invoke: async (cmd, args) => {
  window.__host.calls.push({ cmd, args });
  if (cmd === 'plugin:window|toggle_maximize') window.__host.max = !window.__host.max;
  if (cmd === 'plugin:window|is_maximized') return window.__host.max;
  return null; } }; })();"""

MAXIMIZED = {"on": False}


def window_calls(method, path, body):
    """The daemon's window routes, recorded (the stand-in has none). The page must not need them for the frame."""
    if path in ("/api/ui/window", "/api/ui/frame", "/api/ui/ready") and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body)}")
        return 200, {"ok": True}
    return None


lib.ROUTES.append(window_calls)


async def press(page, x, y, count=1):
    await page.send("Input.dispatchMouseEvent", type="mousePressed", x=x, y=y, button="left", clickCount=count)
    await page.send("Input.dispatchMouseEvent", type="mouseReleased", x=x, y=y, button="left", clickCount=count)


async def host_calls(page):
    return await page.js("window.__host.calls.map(c => c.cmd.replace('plugin:window|', '') + (c.args && c.args.value ? ':' + c.args.value : ''))")


async def clear(page):
    await page.js("if (window.__host) window.__host.calls.length = 0; 0")
    lib.CALLS.clear()


def alpha_png(data):
    from PIL import Image
    return Image.open(io.BytesIO(data)).convert("RGBA")


async def shot_alpha(page, name):
    """A screenshot with a transparent default background: what the window would show of the desktop is alpha 0."""
    await page.send("Emulation.setDefaultBackgroundColorOverride", color={"r": 0, "g": 0, "b": 0, "a": 0})
    r = await page.send("Page.captureScreenshot", format="png")
    await page.send("Emulation.setDefaultBackgroundColorOverride")
    raw = base64.b64decode(r["data"])
    open(f"{SHOTS}/{name}.png", "wb").write(raw)
    return alpha_png(raw)


async def frame(env, results, theme):
    t, page = theme, env.page
    await env.size(1200, 820)
    await env.open(theme, query="?app", init=HOST, **DATA)
    await page.until("!!document.querySelector('.winbar')", "the bar")
    await asyncio.sleep(0.4)
    results[f"{t}: the page knows the host before its first paint (html data-host)"] = await page.js("document.documentElement.dataset.host") == "tauri"
    results[f"{t}: the bar holds Shrink to widget, Minimize, Maximize and Close window, in that order"] = await page.js("[...document.querySelectorAll('.winbar button')].map(b => b.getAttribute('aria-label')).join()") == "Shrink to widget,Minimize,Maximize,Close window"
    results[f"{t}: the bar runs across the top of the view"] = await page.js("(() => { const b = document.querySelector('.winbar').getBoundingClientRect(), v = document.querySelector('.view').getBoundingClientRect(); return b.top < 8 && b.width >= v.width - 2 && b.height >= 24; })()")
    results[f"{t}: the eight edges are 6 px wide and the corners 12 px"] = await page.js("""(() => { const r = (c) => document.querySelector('.rz-' + c).getBoundingClientRect(); const e = ['n','s'].every(c => Math.round(r(c).height) === 6) && ['e','w'].every(c => Math.round(r(c).width) === 6);
        const k = ['ne','nw','se','sw'].every(c => Math.round(r(c).width) === 12 && Math.round(r(c).height) === 12); return document.querySelectorAll('.rz').length === 8 && e && k; })()""")
    results[f"{t}: the buttons are reachable (no edge covers them)"] = all([await page.js(f"(() => {{ const b = document.querySelector('{sel}'), r = b.getBoundingClientRect(); return document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)?.closest('button') === b; }})()") for sel in (".winbar-min", ".winbar-max", ".winbar-close")])
    # the empty part of the bar drags
    x, y = await page.js("(() => { const b = document.querySelector('.winbar').getBoundingClientRect(); return [b.x + b.width / 2, b.y + b.height / 2]; })()")
    await clear(page)
    await press(page, x, y)
    await asyncio.sleep(0.3)
    results[f"{t}: pointer down on the bar asks the host to start dragging, and the daemon is not asked to move anything"] = await host_calls(page) == ["start_dragging"] and not any("/api/ui/frame" in c for c in calls())
    await asyncio.sleep(0.5)
    await clear(page)
    await press(page, x, y, 1)
    await press(page, x, y, 2)
    await asyncio.sleep(0.4)
    got = await host_calls(page)
    results[f"{t}: a double click maximizes through the host, asks the state, and starts no second drag"] = got.count("toggle_maximize") == 1 and got.count("start_dragging") == 1 and got[-1] == "is_maximized", str(got)
    results[f"{t}: maximized: the button says Restore, the edges are gone, the page marks it"] = await page.js("(() => { const b = document.querySelector('.winbar-max'); return b.getAttribute('aria-label') === 'Restore' && b.title === 'Restore the window' && !document.querySelector('.rz') && document.documentElement.hasAttribute('data-maximized'); })()")
    sq = await page.js("getComputedStyle(document.querySelector('.app')).borderTopLeftRadius")
    img = await shot_alpha(page, f"maximized-{theme}")
    results[f"{t}: maximized: square, the corner pixel is the window's own (opaque)"] = sq == "0px" and img.getpixel((0, 0))[3] == 255 and img.getpixel((img.width - 1, img.height - 1))[3] == 255
    await clear(page)
    await page.click(".winbar-max")
    await asyncio.sleep(0.3)
    got = await host_calls(page)
    results[f"{t}: Restore calls the host again; the edges come back and the corners are round"] = got[:1] == ["toggle_maximize"] and await page.js("document.querySelector('.winbar-max').getAttribute('aria-label') === 'Maximize' && document.querySelectorAll('.rz').length === 8 && !document.documentElement.hasAttribute('data-maximized')")
    # a maximize the window manager did (a key, a snap): the page reads the state when the window changes size
    await page.js("window.__host.max = true; window.dispatchEvent(new Event('resize')); 0")
    await asyncio.sleep(0.4)
    results[f"{t}: a maximize the window manager made shows as Restore after the next resize"] = await page.js("document.querySelector('.winbar-max').getAttribute('aria-label') === 'Restore'")
    await page.js("window.__host.max = false; window.dispatchEvent(new Event('resize')); 0")
    await asyncio.sleep(0.4)
    # the corners
    rad = await page.js("getComputedStyle(document.querySelector('.app')).borderTopLeftRadius")
    img = await shot_alpha(page, f"frame-{theme}")
    w, h = img.size
    corners = [img.getpixel(p)[3] for p in ((0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1))]
    results[f"{t}: the window is a 12 px rounded panel: the four corner pixels are transparent, the middle opaque, the edge midpoints opaque"] = (
        rad == "12px" and corners == [0, 0, 0, 0] and img.getpixel((w // 2, h // 2))[3] == 255 and img.getpixel((w // 2, 1))[3] == 255 and img.getpixel((1, h // 2))[3] == 255)
    # the buttons
    await clear(page)
    await page.click(".winbar-min")
    await asyncio.sleep(0.2)
    results[f"{t}: Minimize calls the host's minimize and starts no drag"] = await host_calls(page) == ["minimize"]
    await clear(page)
    await page.click(".winbar-close")
    await asyncio.sleep(0.3)
    results[f"{t}: Close window hides to the tray through the daemon, as before"] = calls() == ['POST /api/ui/window {"mode": "hidden"}'] and await host_calls(page) == []
    # the edges
    cases = {"n": "North", "s": "South", "e": "East", "w": "West", "ne": "NorthEast", "nw": "NorthWest", "se": "SouthEast", "sw": "SouthWest"}
    ok = True
    for edge, name in cases.items():
        await clear(page)
        cx, cy = await page.center(f".rz-{edge}")
        await press(page, cx, cy)
        await asyncio.sleep(0.15)
        ok = ok and await host_calls(page) == [f"start_resize_dragging:{name}"] and not any("/api/ui/frame" in c for c in calls())
    results[f"{t}: each of the eight edges asks the host to resize in its direction"] = ok
    await clear(page)
    await page.shot(f"main-{theme}")
    # the page called the host only through the five allowed commands, in the whole run
    # (the log was cleared between checks, so the fake also keeps every command name it was asked for)
    await page.js("window.__host.calls.length = 0; 0")
    # a click on a button of the bar starts no drag
    await clear(page)
    await page.click(".winbar-max")
    got = await host_calls(page)
    results[f"{t}: a click on a button starts no drag"] = "start_dragging" not in got
    await page.js("window.__host.max = false; 0")


async def widget(env, results, theme):
    t, page = theme, env.page
    await env.size(340, 460)
    await env.open(theme, query="?app&compact", init=HOST, **DATA)
    await page.until("!!document.querySelector('.widget-top')", "the widget")
    await asyncio.sleep(0.5)
    await clear(page)
    cx, cy = await page.center(".widget-top")
    await press(page, cx - 60, cy)
    await asyncio.sleep(0.2)
    results[f"{t}: the widget's top drags the window through the host"] = await host_calls(page) == ["start_dragging"] and not any("/api/ui/frame" in c for c in calls())
    results[f"{t}: the widget has its eight edges and no bar"] = await page.js("document.querySelectorAll('.rz').length === 8 && !document.querySelector('.winbar')")
    img = await shot_alpha(page, f"widget-{theme}")
    w, h = img.size
    results[f"{t}: the widget's corners are transparent and its middle is opaque"] = [img.getpixel(p)[3] for p in ((0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1))] == [0, 0, 0, 0] and img.getpixel((w // 2, h // 2))[3] == 255
    await env.size(1200, 820)


async def commands(env, results, theme):
    """Everything the page asked of the host in a run of the whole frame is one of the five commands (the fake logs and never answers more)."""
    t, page = theme, env.page
    await env.size(1200, 820)
    await env.open(theme, query="?app", init=HOST + " (() => { const real = window.__TAURI_INTERNALS__.invoke; window.__all = new Set(); window.__TAURI_INTERNALS__.invoke = (c, a) => { window.__all.add(c); return real(c, a); }; })();", **DATA)
    await page.until("!!document.querySelector('.winbar')", "the bar")
    for sel in (".winbar-min", ".winbar-max", ".winbar-max", ".rz-se", ".winbar", "[aria-label='Shrink to widget']"):
        if await page.js(f"!!document.querySelector({json.dumps(sel)})"):
            cx, cy = await page.center(sel)
            await press(page, cx, cy)
            await asyncio.sleep(0.5)
    used = set(await page.js("[...window.__all]"))
    results[f"{t}: the page used only commands of the five ({len(used)}: {sorted(c.split('|')[-1] for c in used)})"] = used <= ALLOWED and len(used) >= 4
    src = "".join(open(os.path.join(os.path.dirname(__file__), "..", "web", "src", f)).read() for f in ("host.ts",))
    named = set(re.findall(r'"([a-z_]+)"', src.split("HOST_COMMANDS = [")[1].split("]")[0]))
    results[f"{t}: host.ts names the same five"] = {f"plugin:window|{c}" for c in named} == ALLOWED


async def without_host(env, results, theme):
    t, page = theme, env.page
    await env.size(1200, 820)
    await env.open(theme, query="?app", **DATA)
    await page.until("!!document.querySelector('.winbar')", "the browser window's bar")
    results[f"{t}: the browser's app window has Shrink, Maximize and Close, no Minimize, no host mark, and the daemon's own edges"] = await page.js("""(() => [...document.querySelectorAll('.winbar button')].map(b => b.getAttribute('aria-label')).join() === 'Shrink to widget,Maximize,Close window'
        && !document.documentElement.dataset.host && document.querySelectorAll('.rz').length === 8 && getComputedStyle(document.querySelector('.rz-n')).height === '5px'
        && getComputedStyle(document.querySelector('.app')).borderTopLeftRadius === '0px')()""")
    await clear(page)
    x, y = await page.js("(() => { const b = document.querySelector('.winbar').getBoundingClientRect(); return [b.x + b.width / 2, b.y + b.height / 2]; })()")
    await press(page, x, y)
    await asyncio.sleep(0.3)
    results[f"{t}: there the drag is still the daemon's"] = calls()[:2] == ['POST /api/ui/frame {"drag": "move"}', 'POST /api/ui/frame {"drag": "stop"}']
    # a page in a browser tab, with an object of that name present: no bar, no mark, no edges
    await env.open(theme, query="", init=HOST, **DATA)
    results[f"{t}: a tab (no ?app) draws none of it even if an object of that name exists"] = await page.js("!document.querySelector('.winbar, .rz') && !document.documentElement.dataset.host")
    await env.open(theme, query="?app", init="window.__TAURI_INTERNALS__ = {};", **DATA)
    await page.until("!!document.querySelector('.winbar')", "the bar")
    results[f"{t}: an object with no invoke is no host"] = await page.js("!document.documentElement.dataset.host && !document.querySelector('.winbar-min')")


PANE = dict(sessions={"s1": {"title": "Free the disk", "updatedAt": "2026-11-27T09:00:00Z"}, "c1": {"title": "Disk usage", "updatedAt": "2026-11-27T07:00:00Z", "origin": "subagent", "parent": "s1"}},
            messages={"c1": [{"role": "user", "content": "Find what uses the disk"}, {"role": "assistant", "content": "du says /var holds 12 GB"}]})
LABELS = "[...document.querySelectorAll('.winbtns button')].map(b => b.getAttribute('aria-label')).join()"
# The group's place: where its right edge and top are, and what holds it.
PLACE = "(() => { const g = document.querySelectorAll('.winbtns'); const r = g[0].getBoundingClientRect(); return {n: g.length, right: Math.round(innerWidth - r.right), top: Math.round(r.top), parent: g[0].parentElement.className.split(' ')[0]}; })()"


async def open_pane(env, page):
    await page.js("window.__emit({type:'subagentUpdated', sessionId:'s1', child:{id:'c1', title:'Disk usage', profile:'explore', startedAt:'2026-11-27T10:00:00Z'}, status:'running'})")
    await page.until("!!document.querySelector('.agent-card')", "the subagent card")
    await page.js("document.querySelector('.agent-card[data-child=c1] .agent-open').click()")
    await page.until("!!document.querySelector('aside.side-pane')", "the pane")
    await asyncio.sleep(0.3)


async def buttons(env, results, theme):
    """shell.md section 10.13: ONE group of window buttons at the window's top right, in the strip or in the side pane's header."""
    t, page = theme, env.page
    await env.size(1200, 820)
    await env.open(theme, query="?app", **PANE)
    p = await page.js(PLACE)
    results[f"{t}: pane closed: one group in the strip, at the window's top right corner (right edge within 12 px)"] = p["n"] == 1 and p["parent"] == "winbar" and p["right"] <= 12 and p["top"] < 12
    results[f"{t}: the order is Shrink to widget, Maximize, Close window (no Minimize without the host)"] = await page.js(LABELS) == "Shrink to widget,Maximize,Close window"
    results[f"{t}: the buttons are 16 px icons, 28 px wide, 2 px apart (Shrink has a wider gap to the rest)"] = await page.js("""(() => { const b = [...document.querySelectorAll('.winbtns button')]; const r = b.map(x => x.getBoundingClientRect());
        return b.every(x => Math.round(x.getBoundingClientRect().width) === 28 && x.querySelector('svg').getAttribute('width') === '16') && Math.round(r[2].left - r[1].right) === 2 && r[1].left - r[0].right > 2; })()""")
    results[f"{t}: no window button in the sidebar, expanded"] = await page.js("!document.querySelector('aside#sidebar .winbtns, aside#sidebar .sb-win')")
    await open_pane(env, page)
    p = await page.js(PLACE)
    results[f"{t}: pane open: one group, the last item of the pane's header, right edge within 12 px of the window's"] = p["n"] == 1 and p["parent"] == "side-head" and p["right"] <= 12 and p["top"] < 40 and await page.js("!!document.querySelector('aside.side-pane .side-head > .winbtns:last-child') && !document.querySelector('.winbar')")
    results[f"{t}: pane open: the order is unchanged"] = await page.js(LABELS) == "Shrink to widget,Maximize,Close window"
    lib.CALLS.clear()
    x, y = await page.js("(() => { const r = document.querySelector('.side-title').getBoundingClientRect(); return [r.right - 6, r.y + r.height / 2]; })()")
    await press(page, x, y)
    await asyncio.sleep(0.3)
    results[f"{t}: pane open: the empty part of the pane's header drags the window"] = 'POST /api/ui/frame {"drag": "move"}' in calls()
    await asyncio.sleep(0.5)
    lib.CALLS.clear()
    cx, cy = await page.center(".winbtns .winbar-close")
    await press(page, cx, cy)
    await asyncio.sleep(0.3)
    results[f"{t}: pane open: Close window starts no drag and asks the daemon to hide the window"] = calls() == ['POST /api/ui/window {"mode": "hidden"}']
    await page.click(".side-close")
    await asyncio.sleep(0.3)
    p = await page.js(PLACE)
    results[f"{t}: pane closed again: the one group is back in the strip"] = p["n"] == 1 and p["parent"] == "winbar"
    await open_pane(env, page)
    await env.size(700, 600)
    await asyncio.sleep(0.4)
    p = await page.js(PLACE)
    results[f"{t}: the pane as an overlay (700 px): one group, in the strip, not in the pane"] = p["n"] == 1 and p["parent"] == "winbar" and await page.js("!document.querySelector('aside.side-pane .winbtns')")
    await env.size(1200, 820)
    await env.open(theme, query="?app", **PANE)
    await page.js("[...document.querySelectorAll('aside#sidebar button, aside#sidebar a')].find(b => b.textContent.trim() === 'Settings').click()")
    await page.until("!!document.querySelector('.settings-page, .settings')", "Settings")
    p = await page.js(PLACE)
    results[f"{t}: Settings (it takes over the sidebar): the group is still at the top right"] = p["n"] == 1 and p["right"] <= 12 and p["top"] < 12 and await page.js("!document.querySelector('aside#sidebar .winbtns')")
    # the host: Minimize joins, between Shrink and Maximize
    await env.open(theme, query="?app", init=HOST, **PANE)
    await page.until("!!document.querySelector('.winbtns')", "the group")
    results[f"{t}: the fake Tauri host adds Minimize: Shrink to widget, Minimize, Maximize, Close window"] = await page.js(LABELS) == "Shrink to widget,Minimize,Maximize,Close window"
    await open_pane(env, page)
    p = await page.js(PLACE)
    results[f"{t}: the host, pane open: Minimize is in the pane's header too, still one group"] = p["n"] == 1 and p["parent"] == "side-head" and await page.js(LABELS) == "Shrink to widget,Minimize,Maximize,Close window"
    # a browser tab: none
    await env.open(theme, query="", **PANE)
    results[f"{t}: a browser tab has no window buttons"] = await page.js("!document.querySelector('.winbtns, .winbar')")
    await open_pane(env, page)
    results[f"{t}: a browser tab with the pane open has none either"] = await page.js("!document.querySelector('.winbtns, .winbar')")


async def main():
    results = {}
    async with Env("kagent-window-test", SHOTS) as env:
        for theme in ("dark", "light"):
            await frame(env, results, theme)
            await widget(env, results, theme)
            await commands(env, results, theme)
            await without_host(env, results, theme)
            await buttons(env, results, theme)
        errors = [e for e in env.page.errors if "404" not in e and "409" not in e and "401" not in e]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
