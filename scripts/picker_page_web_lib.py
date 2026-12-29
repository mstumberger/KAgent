"""The page-side helpers of the suites: the size of a PNG, the Dropdown helpers (dd_*) and the calls to the mock's own `/__` routes while the page runs.
Moved from scripts/picker_web_lib.py, which imports every name back by name."""
import asyncio, json, time, urllib.request
from picker_fixtures_web_lib import PORT


def png_size(data):
    """(width, height) of a PNG, from its IHDR."""
    import struct
    return struct.unpack(">II", data[16:24]) if data[:8] == b"\x89PNG\r\n\x1a\n" else (1, 1)


def uploads():
    return json.loads(urllib.request.urlopen(f"http://127.0.0.1:{PORT}/__uploads").read())["uploads"]


async def dd_open(page, trigger_sel):
    """Open the list of a Dropdown (the themed select of the settings screen) with a real click on its trigger."""
    # The page may still be moving when this is called (a save just re-rendered the card, a toast came in): a click at
    # coordinates read a moment ago then misses the trigger. So: wait until the trigger stands still, click, and when
    # the list did not open, read the place again and click again (the screen-watch suite failed every other run).
    where = f"(() => {{ const r = document.querySelector({json.dumps(trigger_sel)}).getBoundingClientRect(); return Math.round(r.x) + ',' + Math.round(r.y); }})()"
    for attempt in range(4):
        await page.js(f"document.querySelector({json.dumps(trigger_sel)}).scrollIntoView({{block: 'center'}})")
        before = await page.js(where)
        await asyncio.sleep(0.12)
        if await page.js(where) != before:
            continue
        x, y = await page.center(trigger_sel)
        await page.send("Input.dispatchMouseEvent", type="mousePressed", x=x, y=y, button="left", clickCount=1)
        await page.send("Input.dispatchMouseEvent", type="mouseReleased", x=x, y=y, button="left", clickCount=1)
        try:
            await page.until("!!document.querySelector('.dd-list')", f"the list of {trigger_sel}", seconds=2)
            return
        except RuntimeError:
            if attempt == 3:
                raise
    await page.until("!!document.querySelector('.dd-list')", f"the list of {trigger_sel}")


async def dd_set(page, trigger_sel, value, seconds=10):
    """Choose the option whose value is `value` in the Dropdown of `trigger_sel`."""
    option = f"[...document.querySelectorAll('.dd-list [role=option]')].find(o => o.dataset.value === {json.dumps(value)})"
    # The option is found and clicked in one evaluation. The list closes on any scroll or click outside it, at any time
    # between two evaluations: when it is not open, it is opened again. Under load it can be open before its option is there.
    pick = f"(() => {{ if (!document.querySelector('.dd-list')) return 'closed'; const o = {option}; if (!o) return 'missing'; o.click(); return 'picked'; }})()"
    failed = f"dropdown {trigger_sel!r}: the option {value!r} could not be picked"
    end = time.time() + seconds
    state = "closed"
    while state != "picked":
        if time.time() >= end:
            why = "the list kept closing" if state == "closed" else "the open list has no such option"
            raise RuntimeError(f"{failed}: {why}")
        if state == "closed":
            try:
                await dd_open(page, trigger_sel)
            except RuntimeError as e:
                raise RuntimeError(f"{failed}: {e}") from e
        else:
            await asyncio.sleep(0.1)
        state = await page.js(pick)
    await page.until("!document.querySelector('.dd-list')", f"the list closed by the pick of {value!r} in {trigger_sel}")


async def dd_values(page, trigger_sel):
    """The values of the options of a Dropdown (its list is opened and closed)."""
    await dd_open(page, trigger_sel)
    values = await page.js("[...document.querySelectorAll('.dd-list [role=option]')].map(o => o.dataset.value)")
    await page.key("Escape", "Escape", 27)
    await page.until("!document.querySelector('.dd-list')", "the list closed")
    return values


def set_task(**body):
    """Change a task of the mock while the page runs: `id`, and `text` (its output), `status`, `exitCode`."""
    urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{PORT}/__output", data=json.dumps(body).encode(), method="POST", headers={"Content-Type": "application/json"})).read()


def reads():
    return json.loads(urllib.request.urlopen(f"http://127.0.0.1:{PORT}/__reads").read())["reads"]


def local(**body):
    """Change the local models view of the mock while the page runs (S47)."""
    urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{PORT}/__local", data=json.dumps(body).encode(), method="POST", headers={"Content-Type": "application/json"})).read()


def hold(path):
    """The next GET of this local models route waits until `release()` (S47)."""
    urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{PORT}/__hold", data=json.dumps({"path": path}).encode(), method="POST", headers={"Content-Type": "application/json"})).read()


async def held():
    """True once the held request has arrived (waits up to 15 s for it)."""
    return json.loads((await asyncio.to_thread(lambda: urllib.request.urlopen(f"http://127.0.0.1:{PORT}/__held", timeout=30).read())))["held"]


def release():
    urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{PORT}/__release", data=b"{}", method="POST", headers={"Content-Type": "application/json"})).read()


def watch(**body):
    """Change the screen watch of the mock while the page runs (S48); no arguments: it ended."""
    urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{PORT}/__watch", data=json.dumps(body).encode(), method="POST", headers={"Content-Type": "application/json"})).read()


def usage_set(view):
    """Change the view of GET /api/usage the mock answers, while the page runs."""
    urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{PORT}/__usage", data=json.dumps(view).encode(), method="POST", headers={"Content-Type": "application/json"})).read()


def setting_puts():
    return json.loads(urllib.request.urlopen(f"http://127.0.0.1:{PORT}/__settingputs").read())["puts"]


def calls():
    return json.loads(urllib.request.urlopen(f"http://127.0.0.1:{PORT}/__calls").read())["calls"]


def opened():
    return json.loads(urllib.request.urlopen(f"http://127.0.0.1:{PORT}/__opened").read())["opened"]


def configure(**kw):
    urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{PORT}/__cfg", data=json.dumps(kw).encode(), method="POST", headers={"Content-Type": "application/json"})).read()


THEMES = ("dark", "light")


async def by_theme(page, expr):
    """`expr` (one synchronous expression that measures the page) in each theme: {"dark": value, "light": value}. The theme is only `data-theme` on the
    page's root (theme.ts) and the rest is CSS, so the state a scenario reached is measured in both themes without reaching it twice."""
    return await page.js(f"""(() => {{ const d = document.documentElement.dataset, was = d.theme; if (!was) throw new Error('the page has no theme'); const measure = () => ({expr});
      try {{ return Object.fromEntries({json.dumps(THEMES)}.map((t) => {{ d.theme = t; return [t, measure()]; }})); }} finally {{ d.theme = was; }} }})()""")


async def in_themes(page, results, name, expr):
    """A check of layout or colour in both themes: `name` holds the word dark, and the same check in the light theme is filed under light."""
    assert "dark" in name, name
    for theme, value in (await by_theme(page, expr)).items():
        results[name.replace("dark", theme, 1)] = value is True


async def measured(page, results, name, expr):
    """The value of a measurement in the dark theme, for the checks that follow; the light theme must measure the same (a check of its own)."""
    values = await by_theme(page, expr)
    results[f"{name}: measures the same in the light theme"] = values["light"] == values["dark"]
    if values["light"] != values["dark"]:
        print("  ", name, values)
    return values["dark"]
