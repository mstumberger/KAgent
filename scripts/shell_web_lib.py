"""The helpers the shell suite and its modules share (moved from test-shell-web.py): the history, the address bar, real clicks and mouse buttons."""
import asyncio, json
import picker_web_lib as lib
import shell_matrix_lib as M

DATA = M.data()

PATH = "location.pathname"
NAV = "[...document.querySelectorAll('.sb-nav-item[aria-current=page] .sb-nav-label')].map(b => b.textContent.trim()).join()"

async def hist(page):
    h = await page.send("Page.getNavigationHistory")
    return h["currentIndex"], [e["url"] for e in h["entries"]]


async def where(page):
    return await page.js(PATH)


async def go_to(page, path):
    """The address bar: a navigation to `path` in the same window (the page loads again)."""
    await page.send("Page.navigate", url=f"http://127.0.0.1:{lib.PORT}{path}")
    await page.until(f"{PATH} === {json.dumps(path)} || !!document.querySelector('#sidebar-toggle')", f"the page at {path}")
    await asyncio.sleep(0.4)


async def click_nav(page, label):
    """A real click (the browser skips the history entries a page makes without a user gesture, so a test needs one).
    While Settings are open the sidebar shows their menu: Back (a real click too, the view before Settings opens) comes first."""
    if await page.js("!!document.querySelector('.sb-back')"):
        await real_click(page, ".sb-back")
        await page.until("!!document.querySelector('.sb-nav-item')", "the sidebar after Back")
    await page.js(f"window.__nav = [...document.querySelectorAll('.sb-nav-item')].find(b => b.textContent.trim().startsWith({json.dumps(label)})); 0")
    r = await page.js("(() => { const r = window.__nav.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()")
    await page.send("Input.dispatchMouseEvent", type="mousePressed", x=r[0], y=r[1], button="left", clickCount=1)
    await page.send("Input.dispatchMouseEvent", type="mouseReleased", x=r[0], y=r[1], button="left", clickCount=1)


async def mouse_button(page, button):
    await page.send("Input.dispatchMouseEvent", type="mousePressed", x=600, y=400, button=button, clickCount=1)
    await page.send("Input.dispatchMouseEvent", type="mouseReleased", x=600, y=400, button=button, clickCount=1)


async def real_click(page, sel):
    x, y = await page.center(sel)
    await page.send("Input.dispatchMouseEvent", type="mousePressed", x=x, y=y, button="left", clickCount=1)
    await page.send("Input.dispatchMouseEvent", type="mouseReleased", x=x, y=y, button="left", clickCount=1)


async def back_forward_state(page):
    return await page.js("({back: !document.querySelector('#nav-back').disabled, fwd: !document.querySelector('#nav-forward').disabled, backTitle: document.querySelector('#nav-back').title, fwdTitle: document.querySelector('#nav-forward').title})")

async def press(page, x, y, count=1):
    await page.send("Input.dispatchMouseEvent", type="mousePressed", x=x, y=y, button="left", clickCount=count)
    await page.send("Input.dispatchMouseEvent", type="mouseReleased", x=x, y=y, button="left", clickCount=count)
