"""Stop all stands on the logo's line and moves nothing (shell.md section 10.2), checks of the sidebar suite.
It runs last: it drops the init script of the other parts and loads the page with `Env.open`."""
import asyncio, json
import picker_web_lib as lib
from picker_web_lib import calls
from sidebar_web_lib import CFG, DESCRIBE

STOP = "[...document.querySelectorAll('button')].filter(b => b.getAttribute('aria-label') === 'Stop all' || b.textContent.trim() === 'Stop all')"


def stop_route(method, path, body):
    if path == "/api/stop-all" and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body)}")
        return 200, {"ok": True}
    return None


lib.ROUTES.append(stop_route)

# The y of what stands under the top of the sidebar `%s`: what is not drawn there is null.
YS = """(() => { const a = document.querySelector('%s'); const y = s => { const e = a.querySelector(s); return e ? Math.round(e.getBoundingClientRect().top * 10) / 10 : null; };
  return { new: y('[aria-label="New session"], .sb-new'), search: y('.sb-search input'), menu: y('nav.settings-nav .settings-nav-item'), back: y('.sb-back') }; })()"""
# The one button: where it is, its border, and what of the logo it covers.
SHAPE = """(() => { const all = %s; if (all.length !== 1) return { count: all.length };
  const b = all[0], a = b.closest('aside'), r = b.getBoundingClientRect(), ar = a.getBoundingClientRect(), s = getComputedStyle(b);
  const hit = e => { const q = e.getBoundingClientRect(); return q.width > 0 && getComputedStyle(e).visibility !== 'hidden' && q.left < r.right && q.right > r.left && q.top < r.bottom && q.bottom > r.top; };
  const probe = document.createElement('i'); probe.style.color = 'var(--bad)'; b.after(probe); const bad = getComputedStyle(probe).color; probe.remove();
  const word = a.querySelector('.sb-wordmark');
  return { count: 1, inside: r.left >= ar.left && r.right <= ar.right + 0.5 && r.top >= ar.top, covers: [...a.querySelectorAll('.sb-brand .sb-mark, .sb-wordmark, .sb-bar .icon-tab, .sb-bar #sidebar-toggle, .sb-new, .sb-top button')].filter(e => e !== b).some(hit),
    border: parseFloat(s.borderTopWidth), style: s.borderTopStyle, painted: s.borderTopColor !== 'rgba(0, 0, 0, 0)', ink: s.color === bad, radius: s.borderTopLeftRadius, height: Math.round(r.height),
    text: b.innerText.trim(), name: b.getAttribute('aria-label') || b.textContent.trim(), title: b.title, icon: !!b.querySelector('svg') && b.querySelector('svg').getBoundingClientRect().width > 0,
    where: b.closest('.sb-brand') ? 'brand' : b.closest('.sb-bar') ? 'bar' : b.closest('.sb-fill') ? 'fill' : 'other', mid: Math.round((r.top + r.bottom) / 2) }; })()""" % STOP
LOGO = """(() => { const b = document.querySelector('%s .sb-brand'); if (!b) return null; const m = b.querySelector('.sb-mark').getBoundingClientRect(), w = b.querySelector('.sb-wordmark'), a = b.getBoundingClientRect();
  return { left: Math.round(m.left), off: w ? Math.round((m.left - a.left) - (a.right - w.getBoundingClientRect().right)) : 0, cut: w ? w.scrollWidth > w.clientWidth : false, height: Math.round(a.height) }; })()"""


async def stop_checks(env, results, init):
    page = env.page
    if init["id"]:
        await page.send("Page.removeScriptToEvaluateOnNewDocument", identifier=init["id"])
        init["id"] = None

    async def load(theme, skin, running, width=None, rail=False, path=""):
        stored = f"localStorage.setItem('kagent.skin', '{skin}');"
        if width:
            stored += f"localStorage.setItem('kagent.panes', JSON.stringify({{sidebar: {width}}}));"
        if rail:
            stored += "localStorage.setItem('kagent.sidebar', JSON.stringify({view: 'projects', collapsed: true, closed: []}));"
        # once per load of this helper, after env.open has cleared the storage
        script = f"try {{ if (!sessionStorage.getItem('stop-' + performance.timeOrigin)) {{ sessionStorage.setItem('stop-' + performance.timeOrigin, '1'); {stored} }} }} catch (e) {{}}"
        await env.open(theme, init=script, path=path, ready="#sidebar-toggle", **{**CFG, "running": ["s2"] if running else []})
        await page.until("!!document.querySelector('aside#sidebar .sb-nav, aside#sidebar .settings-nav')", "the sidebar")
        if running:
            await page.until(f"{STOP}.length > 0", "Stop all")
        await asyncio.sleep(0.2)

    async def drawer():
        await page.click("#sidebar-toggle")
        await page.until("!!document.querySelector('aside.drawer')", "the drawer")
        await asyncio.sleep(0.3)

    # label, size, sidebar width, rail, path, drawer, the lines that hold the button in si and in kagent, the icon form
    cases = [("rail", (1200, 820), None, True, "", False, ("brand", "fill"), True),
             ("240 px", (1200, 820), 240, False, "", False, ("brand", "bar"), True),
             ("520 px", (1200, 820), 520, False, "", False, ("brand", "bar"), False),
             ("Settings 240 px", (1200, 820), 240, False, "settings", False, ("bar", "bar"), True),
             ("Settings 520 px", (1200, 820), 520, False, "settings", False, ("bar", "bar"), False),
             ("drawer 360x640", (360, 640), None, False, "", True, ("brand", "fill"), True),
             ("drawer 360x640 Settings", (360, 640), None, False, "settings", True, ("brand", "fill"), True)]
    for theme in ("dark", "light"):
        for skin in ("si", "kagent"):
            for label, size, width, rail, path, sheet, where, icon in cases:
                t = f"stop all, {theme} {skin} {label}"
                await env.size(*size)
                side = "aside.drawer" if sheet else "aside#sidebar"
                seen = {}
                for running in (False, True):
                    await load(theme, skin, running, width, rail, path)
                    if sheet:
                        await drawer()
                    seen[running] = (await page.js(YS % side), await page.js(YS % "aside#sidebar"), await page.js(LOGO % side), await page.js(f"{STOP}.length"))
                    if label in ("rail", "240 px", "520 px", "Settings 240 px", "drawer 360x640"):
                        await page.shot(f"stop-{theme}-{skin}-{label.split()[0].lower()}-{width or 0}-{int(running)}")
                idle, busy = seen[False], seen[True]
                results[f"{t}: New session, the search field, Back and the first settings entry do not move when something runs"] = idle[:2] == busy[:2] and any(v is not None for v in idle[0].values())
                results[f"{t}: no button while nothing runs, exactly one while something does"] = (idle[3], busy[3]) == (0, 1)
                shape = await page.js(SHAPE)
                want = where[0] if skin == "si" else where[1]
                # The drawer has none: the rail beside it keeps it.
                results[f"{t}: it stands on the {want} line, inside the sidebar, over nothing"] = shape.get("where") == want and shape.get("inside") and not shape.get("covers")
                results[f"{t}: a 1 px border in the danger colour, the small radius, 28 px high"] = shape.get("border", 0) >= 1 and shape.get("style") == "solid" and shape.get("painted") and shape.get("ink") and shape.get("radius") != "0px" and shape.get("height") == 28
                results[f"{t}: named Stop all with the kill switch's title, {'the icon alone' if icon else 'the words'}"] = shape.get("name") == "Stop all" and shape.get("title") == "Kill switch: cancel every running turn and tool" and (shape.get("text") == "" and shape.get("icon") if icon else shape.get("text") == "Stop all")
                if want == "brand" and not rail and not sheet:
                    a, b = idle[2], busy[2]
                    results[f"{t}: the logo's line keeps its height and the wordmark is whole"] = a["height"] == b["height"] and not b["cut"]
                    if width == 520:
                        results[f"{t}: the logo keeps its place, centred"] = a["left"] == b["left"] and abs(b["off"]) <= 1
                before = sum(c.startswith("POST /api/stop-all") for c in calls())
                await page.js(f"{STOP}.forEach(b => b.click())")
                await asyncio.sleep(0.4)
                sent = [c for c in calls() if c.startswith("POST /api/stop-all")][before:]
                results[f"{t}: one click posts one /api/stop-all with {{}}"] = sent == ["POST /api/stop-all {}"]
    # the keyboard follows what is seen
    await env.size(1200, 820)
    for skin, path, order in (("si", "", ["toggle", "Stop all", "new"]), ("kagent", "", ["toggle", "Stop all", "new"]), ("si", "settings", ["toggle", "Stop all", "Back"])):
        await load("dark", skin, True, path=path)
        await page.js("document.querySelector('#sidebar-toggle').focus()")
        seen = [await page.js(DESCRIBE)]
        for _ in range(8):
            await page.key("Tab", "Tab", 9)
            seen.append(await page.js(DESCRIBE))
            if seen[-1] == order[-1]:
                break
        results[f"stop all, {skin} /{path}: the keyboard goes from the toggle to Stop all to {order[-1]}"] = [s for s in seen if s in order] == order
        await page.js(f"{STOP}[0].focus()")
        await page.key("Tab", "Tab", 9, 8)
        await page.key("Tab", "Tab", 9)
        results[f"stop all, {skin} /{path}: it shows a focus ring from the keyboard"] = await page.js(f"(() => {{ const b = {STOP}[0]; return document.activeElement === b && getComputedStyle(b).outlineStyle !== 'none' && parseFloat(getComputedStyle(b).outlineWidth) >= 1; }})()")
