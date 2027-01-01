#!/usr/bin/env python3
# gate-needs: python 3.12
"""Several conversations at once (docs/specs/shell.md section 5.1) in headless Chrome against a mocked API: Ctrl/Cmd+click, Shift+click,
Space and Shift+arrows, the bar (count, Move, Archive, Delete, Clear), Escape, the skips (a running conversation, one with an approval
waiting), one Undo for all, the drag of a selection, a range that crosses a closed folder, and the drawer at 700x500.

Dark and light; screenshots in /tmp/kagent-v003-multiselect-shots/. Run from the repo root with KAGENT_DIST set to a build of web/
(`npx vite build --outDir <dir>`)."""
import tempfile
import asyncio, json, sys
import picker_web_lib as lib
from picker_web_lib import Env, calls, report

KA, OT = "/home/me/code/kagent", "/home/me/code/other"
SHOTS = tempfile.gettempdir() + "/kagent-v003-multiselect-shots"
SESSIONS = {f"p{i:02d}": {"title": f"Alpha {i:02d}", "updatedAt": f"2026-12-03T12:{(59 - i):02d}:00Z", "project": KA} for i in range(1, 41)}
SESSIONS.update({f"o{i}": {"title": f"Beta {i}", "updatedAt": f"2026-12-02T10:{(59 - i):02d}:00Z", "project": OT} for i in range(1, 4)})
SESSIONS.update({f"m{i}": {"title": f"Gamma {i}", "updatedAt": f"2026-12-01T10:{(59 - i):02d}:00Z"} for i in range(1, 4)})
APPROVAL = {"kind": "tool", "requestId": "r1", "sessionId": "p07", "callId": "c1", "tool": "shell", "input": {"command": "ls"}, "summary": "run ls", "reason": "asks", "risk": "medium",
            "privileged": False, "destructive": False, "canRemember": True, "ruleKey": "shell ls", "preview": "ls"}
CFG = dict(sessions=SESSIONS, dirs=[KA, OT], running=["p05"], approvals=[APPROVAL], projects=[{"path": KA, "name": "kagent", "agentsMd": True}, {"path": OT, "name": "other", "agentsMd": False}])

TITLE = lambda t: json.dumps(t)
row = lambda title: f"[...document.querySelectorAll('.sb-item')].find(r => r.querySelector('.sb-title') && r.querySelector('.sb-title').textContent === {TITLE(title)})"
SELECTED = "[...document.querySelectorAll('.sb-item.selected .sb-title')].map(e => e.textContent)"
COUNT = "(document.querySelector('.sb-selcount') || {}).textContent || ''"
group_of = lambda title: f"(() => {{ let n = {row(title)}; while (n && !n.classList.contains('sb-group')) n = n.parentElement; return n ? n.querySelector('.sb-section-name').textContent : null; }})()"
TOASTS = "[...document.querySelectorAll('.toast')].map(t => t.textContent)"
CTRL, SHIFT = 2, 8


async def click(page, title, mods=0):
    """A real click on a row (scrolled into view), with the modifier keys held."""
    await page.js(f"{row(title)}.scrollIntoView({{block: 'center'}})")
    x, y = await page.center(f"[data-sid='{await page.js(row(title) + '.querySelector(\".sb-row-main\").dataset.sid')}']")
    for kind in ("mousePressed", "mouseReleased"):
        await page.send("Input.dispatchMouseEvent", type=kind, x=x, y=y, button="left", clickCount=1, modifiers=mods)
    await asyncio.sleep(0.12)


async def focus(page, title):
    await page.js(f"{row(title)}.scrollIntoView({{block: 'center'}}); {row(title)}.querySelector('.sb-row-main').focus()")


async def bar_button(page, label):
    await page.js(f"[...document.querySelectorAll('.sb-selbar button')].find(b => b.textContent.trim() === {TITLE(label)}).click()")
    await asyncio.sleep(0.2)


async def pick(page, label):
    await page.until("!!document.querySelector('.menu')", "the menu")
    await page.js(f"[...document.querySelectorAll('.menu [role=menuitem]')].find(i => i.textContent.startsWith({TITLE(label)})).click()")
    await asyncio.sleep(0.25)


async def clear_all(page):
    if await page.js("!!document.querySelector('.sb-selbar')"):
        await page.js("[...document.querySelectorAll('.sb-selbar button')].find(b => b.textContent.trim() === 'Clear').click()")
        await asyncio.sleep(0.1)


def drag(title, target, step):
    return f"""(() => {{ window.__dt = window.__dt || new DataTransfer(); const dt = window.__dt; const r = {row(title)};
      const g = [...document.querySelectorAll('.sb-group')].find(x => x.querySelector('.sb-section-name') && x.querySelector('.sb-section-name').textContent === {TITLE(target)});
      r.dispatchEvent(new DragEvent('dragstart', {{bubbles: true, dataTransfer: dt}})); g.dispatchEvent(new DragEvent('dragover', {{bubbles: true, cancelable: true, dataTransfer: dt}}));
      g.dispatchEvent(new DragEvent('drop', {{bubbles: true, cancelable: true, dataTransfer: dt}})); window.__dt = null; }})()"""


async def until_call(page, call, count=1, seconds=10):
    end = asyncio.get_event_loop().time() + seconds
    while asyncio.get_event_loop().time() < end:
        if calls().count(call) >= count:
            return True
        await asyncio.sleep(0.1)
    return False


async def one_theme(env, results, theme):
    t, page = theme, env.page
    knob = "try { localStorage.setItem('kagent.undo-ms', '1500'); } catch (e) {}"
    await env.size(1200, 820)
    await env.open(theme, init=knob, **CFG)
    await page.until("document.querySelectorAll('.sb-item').length > 40", "the list")
    results[f"{t}: no bar while nothing is selected"] = await page.js("!document.querySelector('.sb-selbar')")

    # Ctrl+click picks, again unpicks; the row is not opened.
    open_before = await page.js("location.pathname")
    await click(page, "Alpha 02", CTRL)
    results[f"{t}: Ctrl+click selects a row and shows the bar with the count ('1 selected'), without opening it"] = await page.js(SELECTED) == ["Alpha 02"] and await page.js(COUNT) == "1 selected" and await page.js("location.pathname") == open_before
    results[f"{t}: the bar is a toolbar with Move, Archive, Delete and Clear"] = await page.js("[document.querySelector('.sb-selbar').getAttribute('role'), [...document.querySelectorAll('.sb-selbar button')].map(b => b.textContent.trim())]") == ["toolbar", ["Clear", "Move", "Archive", "Delete"]]
    await click(page, "Alpha 04", CTRL)
    await click(page, "Alpha 02", CTRL)
    results[f"{t}: Ctrl+click on a selected row takes it out"] = await page.js(SELECTED) == ["Alpha 04"]
    await clear_all(page)
    # Shift+click: from the anchor to the row, in the order drawn.
    await click(page, "Alpha 02", CTRL)
    await click(page, "Alpha 06", SHIFT)
    results[f"{t}: Shift+click selects the rows from the anchor to the clicked row"] = await page.js(SELECTED) == [f"Alpha {i:02d}" for i in range(2, 7)] and await page.js(COUNT) == "5 selected"
    await click(page, "Alpha 03", SHIFT)
    results[f"{t}: a second Shift+click moves the end of the range (the anchor stays)"] = await page.js(SELECTED) == ["Alpha 02", "Alpha 03"]
    await page.shot(f"selected-{theme}")
    # A range from a row far down the list (scrolled out of view) and across a closed folder: made from the list, not from what is on the screen.
    await clear_all(page)
    await page.js("[...document.querySelectorAll('.sb-section')].find(b => b.textContent.includes('other')).click()")
    await page.until(f"{row('Beta 1')} === undefined", "the folder 'other' closed")
    await click(page, "Alpha 38", CTRL)
    await click(page, "Gamma 2", SHIFT)
    got = await page.js(SELECTED)
    results[f"{t}: a range crossing a closed folder takes the rows that are drawn and none of the closed one"] = got == ["Alpha 38", "Alpha 39", "Alpha 40", "Gamma 1", "Gamma 2"]
    await page.js("[...document.querySelectorAll('.sb-section')].find(b => b.textContent.includes('other')).click()")
    await page.until(f"{row('Beta 1')} !== undefined", "the folder 'other' open")
    results[f"{t}: rows of a folder that was closed and opened again are not selected"] = await page.js(SELECTED) == ["Alpha 38", "Alpha 39", "Alpha 40", "Gamma 1", "Gamma 2"]
    await page.js("[...document.querySelectorAll('.sb-section')].find(b => b.textContent.includes('other')).click()")
    await page.until(f"{row('Beta 1')} === undefined", "closed again")
    await page.js("[...document.querySelectorAll('.sb-section')].find(b => b.textContent.includes('other')).click()")
    await clear_all(page)
    await click(page, "Alpha 01", CTRL)
    await click(page, "Gamma 3", SHIFT)
    results[f"{t}: a range over the whole list (46 rows, most scrolled out of view) selects all of them"] = await page.js(COUNT) == "46 selected"
    await clear_all(page)

    # Keyboard: Space, Shift+arrows, Escape.
    await focus(page, "Alpha 20")
    await page.key(" ", "Space", 32, 0, " ")
    results[f"{t}: Space toggles the focused row and does not open it"] = await page.js(SELECTED) == ["Alpha 20"] and await page.js("location.pathname") == open_before
    await page.key("ArrowDown", "ArrowDown", 40, 8)
    await page.key("ArrowDown", "ArrowDown", 40, 8)
    results[f"{t}: Shift+ArrowDown extends the selection and moves the focus"] = await page.js(SELECTED) == ["Alpha 20", "Alpha 21", "Alpha 22"] and await page.js("document.activeElement.textContent.includes('Alpha 22')")
    await page.key("ArrowUp", "ArrowUp", 38, 8)
    results[f"{t}: Shift+ArrowUp takes the last row back out"] = await page.js(SELECTED) == ["Alpha 20", "Alpha 21"]
    await page.key("ArrowDown", "ArrowDown", 40)
    results[f"{t}: an arrow alone moves the focus and keeps the selection"] = await page.js(SELECTED) == ["Alpha 20", "Alpha 21"] and await page.js("document.activeElement.textContent.includes('Alpha 22')")
    await page.key("Escape", "Escape", 27)
    results[f"{t}: Escape clears the selection and the bar goes"] = await page.js(SELECTED) == [] and await page.js("!document.querySelector('.sb-selbar')")
    await click(page, "Alpha 21", CTRL)
    await click(page, "Alpha 22", CTRL)
    await clear_all(page)
    results[f"{t}: Clear empties the selection"] = await page.js("!document.querySelector('.sb-selbar') && document.querySelectorAll('.sb-item.selected').length === 0")
    await click(page, "Alpha 21", CTRL)
    await click(page, "Alpha 22")
    results[f"{t}: a plain click ends the selection and opens the row"] = await page.js("!document.querySelector('.sb-selbar')") and (await page.js("location.pathname")).endswith("/p22")

    # Move: the bar's menu; every selected row gets the same PUT; the rows change section.
    await click(page, "Alpha 12", CTRL)
    await click(page, "Alpha 13", CTRL)
    await bar_button(page, "Move")
    results[f"{t}: Move on the bar lists the projects and No project"] = await page.js("[...document.querySelectorAll('.menu [role=menuitem]')].map(i => i.textContent.trim())") == ["kagent", "other", "No project"]
    await pick(page, "other")
    await page.until(f"{group_of('Alpha 12')} === 'other'", "the rows moved")
    results[f"{t}: Move puts every selected row in the folder with the single call, and the selection ends"] = (
        calls().count(f'PUT /api/sessions/p12/project {json.dumps({"path": OT})}') == 1 and calls().count(f'PUT /api/sessions/p13/project {json.dumps({"path": OT})}') == 1
        and await page.js(group_of("Alpha 13")) == "other" and await page.js("!document.querySelector('.sb-selbar')"))
    results[f"{t}: one notice sums the move up"] = any("Moved 2 to other." in x for x in await page.js(TOASTS))
    await page.js("document.querySelectorAll('.toast-close').forEach(b => b.click())")

    # Archive: the running one and the one with an approval waiting are skipped, named, and stay selected.
    n = len(calls())
    for title in ("Alpha 05", "Alpha 07", "Alpha 08"):
        await click(page, title, CTRL)
    await bar_button(page, "Archive")
    await page.until(f"{row('Alpha 08')} === undefined", "Alpha 08 archived")
    new = calls()[n:]
    results[f"{t}: Archive calls the daemon only for the rows that are idle"] = new == ['PUT /api/sessions/p08/archive {"archived": true}']
    toast = " ".join(await page.js(TOASTS))
    results[f"{t}: the notice says how many were skipped and why (running, waiting for an approval)"] = 'Archived 1.' in toast and 'Skipped 2' in toast and '"Alpha 05" (running)' in toast and '"Alpha 07" (waiting for an approval)' in toast
    results[f"{t}: the skipped rows stay selected and the archived one leaves the selection"] = await page.js(SELECTED) == ["Alpha 05", "Alpha 07"] and await page.js(COUNT) == "2 selected"
    await page.js("document.querySelectorAll('.toast-close').forEach(b => b.click())")
    await clear_all(page)

    # Delete: one toast, one Undo for all; a running conversation is never touched.
    n = len(calls())
    for title in ("Alpha 09", "Alpha 10", "Alpha 11", "Alpha 05"):
        await click(page, title, CTRL)
    await bar_button(page, "Delete")
    await page.until(f"{row('Alpha 09')} === undefined && {row('Alpha 11')} === undefined", "the three hidden")
    toasts = await page.js(TOASTS)
    results[f"{t}: Delete hides the idle rows at once and says 'Deleted 3 conversations.' once, with Undo"] = any("Deleted 3 conversations." in x and "Undo" in x for x in toasts) and not any(c.startswith("DELETE") for c in calls()[n:]) and await page.js(row("Alpha 10") + " === undefined")
    results[f"{t}: the running conversation is named as skipped, stays in the list and stays selected"] = any('Skipped 1' in x and '"Alpha 05" (running)' in x for x in toasts) and await page.js(SELECTED) == ["Alpha 05"]
    await page.js("[...document.querySelectorAll('.toast-action')].find(b => b.textContent === 'Undo').click()")
    await page.until(f"{row('Alpha 09')} !== undefined && {row('Alpha 10')} !== undefined && {row('Alpha 11')} !== undefined", "undone")
    await asyncio.sleep(2.2)
    results[f"{t}: one Undo shows all three again, and nothing is deleted when the time is over"] = not any(c.startswith("DELETE") for c in calls()[n:])
    await page.js("document.querySelectorAll('.toast-close').forEach(b => b.click())")
    await clear_all(page)
    n = len(calls())
    for title in ("Alpha 09", "Alpha 10", "Alpha 11"):
        await click(page, title, CTRL)
    await bar_button(page, "Delete")
    ok = [await until_call(page, f"DELETE /api/sessions/{i}", seconds=6) for i in ("p09", "p10", "p11")]
    results[f"{t}: when the toast ends the daemon is called once for each of the three, and for no other"] = all(ok) and sorted(c for c in calls()[n:] if c.startswith("DELETE")) == ["DELETE /api/sessions/p09", "DELETE /api/sessions/p10", "DELETE /api/sessions/p11"]
    await page.js("document.querySelectorAll('.toast-close').forEach(b => b.click())")

    # The open conversation is among the deleted ones: another opens, and Undo opens it again.
    await click(page, "Alpha 14")
    await page.until("location.pathname.endsWith('/p14')", "Alpha 14 open")
    await click(page, "Alpha 14", CTRL)
    await click(page, "Alpha 15", CTRL)
    await bar_button(page, "Delete")
    await page.until(f"{row('Alpha 14')} === undefined", "hidden")
    await page.until("!location.pathname.endsWith('/p14') && !location.pathname.endsWith('/p15')", "another opens")
    await page.js("[...document.querySelectorAll('.toast-action')].find(b => b.textContent === 'Undo').click()")
    await page.until("location.pathname.endsWith('/p14')", "Alpha 14 open again")
    results[f"{t}: when the open conversation is among those deleted another opens, and Undo opens it again"] = True
    await page.js("document.querySelectorAll('.toast-close').forEach(b => b.click())")

    # Drag: a selected row carries the selection; an unselected row goes alone.
    await clear_all(page)
    await click(page, "Alpha 16", CTRL)
    await click(page, "Alpha 17", CTRL)
    n = len(calls())
    await page.js(drag("Alpha 16", "other", "drop"))
    await page.until(f"{group_of('Alpha 17')} === 'other'", "both dragged")
    results[f"{t}: dragging a selected row onto a project moves the whole selection"] = sorted(calls()[n:]) == sorted([f'PUT /api/sessions/p16/project {json.dumps({"path": OT})}', f'PUT /api/sessions/p17/project {json.dumps({"path": OT})}']) and await page.js(group_of("Alpha 16")) == "other"
    await page.js("document.querySelectorAll('.toast-close').forEach(b => b.click())")
    await click(page, "Alpha 18", CTRL)
    await click(page, "Alpha 19", CTRL)
    n = len(calls())
    await page.js(drag("Alpha 21", "other", "drop"))
    await page.until(f"{group_of('Alpha 21')} === 'other'", "one dragged")
    results[f"{t}: dragging a row that is not selected moves only that row and leaves the selection"] = calls()[n:] == [f'PUT /api/sessions/p21/project {json.dumps({"path": OT})}'] and await page.js(SELECTED) == ["Alpha 18", "Alpha 19"]
    await page.js("document.querySelectorAll('.toast-close').forEach(b => b.click())")

    # The selection ends when the list changes shape.
    await page.js("(() => { const i = document.querySelector('.sb-search input'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, 'Alpha 3'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await page.until("document.querySelectorAll('.sb-item').length === 10", "the search")
    results[f"{t}: a search ends the selection"] = await page.js("!document.querySelector('.sb-selbar')")
    await click(page, "Alpha 31", CTRL)
    await click(page, "Alpha 33", SHIFT)
    results[f"{t}: a range in the search result follows the result"] = await page.js(SELECTED) == ["Alpha 31", "Alpha 32", "Alpha 33"]
    await page.js("(() => { const i = document.querySelector('.sb-search input'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, ''); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await page.until("document.querySelectorAll('.sb-item').length > 10", "the list again")

    # Narrow: the drawer; the bar stays inside it.
    await env.size(700, 500)
    await page.click_when("#sidebar-toggle", "#sidebar-toggle")
    await page.until("!!document.querySelector('aside.sidebar .sb-item')", "the drawer")
    await asyncio.sleep(0.4)
    await click(page, "Alpha 22", CTRL)
    await click(page, "Alpha 24", SHIFT)
    box = await page.js("(() => { const b = document.querySelector('.sb-selbar').getBoundingClientRect(); const a = document.querySelector('.sb-selbar').closest('aside').getBoundingClientRect(); return [b.left >= a.left - 1, b.right <= a.right + 1, b.bottom <= innerHeight, document.documentElement.scrollWidth <= innerWidth]; })()")
    results[f"{t}: at 700x500 the drawer shows the bar inside itself and the page does not scroll sideways"] = box == [True, True, True, True] and await page.js(COUNT) == "3 selected"
    await page.shot(f"narrow-{theme}")
    await bar_button(page, "Clear")
    await env.size(1200, 820)


async def main():
    results = {}
    async with Env("kagent-multiselect", SHOTS) as env:
        for theme in ("dark", "light"):
            await one_theme(env, results, theme)
        errors = [e for e in env.page.errors if "404" not in e and "409" not in e]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
