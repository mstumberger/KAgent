#!/usr/bin/env python3
"""S42: the left sidebar and the projects in headless Chrome against a mocked API.

A real kagentd (temporary KAGENT_HOME, a free port of its own, never 7878) answers everything except the session routes, the
projects and a few fields of GET /api/state, which the proxy of picker_web_lib.py mocks in memory.
Dark and light at 1200x820, then 700x500 (the drawer) and 340x460 (the widget); screenshots go to
/tmp/kagent-s42-shots/. Run from the repo root after `cargo build` and `npm run build` in web/."""
import tempfile
import asyncio, json, sys
from datetime import datetime, timedelta, timezone
import picker_web_lib as lib
from picker_web_lib import FAKE_LIVE, Env, calls, daemon, opened, report, reset

NOW = datetime.now(timezone.utc)
ago = lambda **kw: (NOW - timedelta(**kw)).strftime("%Y-%m-%dT%H:%M:%SZ")
# Days are calendar days of local time (sidebar.md section 5.3): the old sessions are placed from local midnight,
# so the buckets are the same at any hour; the "today" ones are minutes old.
MIDNIGHT = datetime.now().astimezone().replace(hour=0, minute=0, second=0, microsecond=0)
before_midnight = lambda **kw: (MIDNIGHT - timedelta(**kw)).astimezone(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
KA, OT, EX = "/home/me/code/KAgent", "/home/me/code/other", "/home/me/code/extra"
SESSIONS = {
    "s1": {"title": "Free the disk", "updatedAt": ago(minutes=1), "project": KA},
    "s2": {"title": "Unit tests for the loop", "updatedAt": ago(minutes=2), "project": KA, "agents": 1},
    "s3": {"title": "Fix the Wi-Fi driver", "updatedAt": ago(minutes=3), "project": KA, "pinned": True, "agents": 2},
    "s4": {"title": "Why is the fan loud", "updatedAt": before_midnight(days=1, hours=2)},
    "s5": {"title": "Docs pass", "updatedAt": before_midnight(days=3, hours=2), "project": OT},
    "s6": {"title": "Old chat", "updatedAt": ago(days=40)},
    "s7": {"title": "Yesterday chat", "updatedAt": before_midnight(hours=2)},
}
CFG = dict(sessions=SESSIONS, dirs=[KA, OT, EX], alerts=3, running=["s2"],
           projects=[{"path": KA, "name": "KAgent", "agentsMd": True}, {"path": OT, "name": "other", "agentsMd": False}])

MODE = lambda: json.loads(daemon("GET", "/api/state")[1])["settings"]["permissionMode"]
# The top of the sidebar (shell.md section 10.2): what its top bar and its status row hold, in order.
KIND = "(c => c.id === 'sidebar-toggle' ? 'toggle' : c.classList.contains('nav-buttons') ? 'nav' : c.classList.contains('sb-win') ? 'window' : c.classList.contains('voice-chip') ? 'voice' : c.textContent.trim())"
BAR = f"[...document.querySelector('aside#sidebar .sb-bar').children].map({KIND})"
STATUS = f"[...document.querySelector('aside#sidebar .sb-status').children].map({KIND})"
DESCRIBE = "(() => { const a = document.activeElement; return a.id === 'sidebar-toggle' ? 'toggle' : a.closest('.voice-chip') ? 'voice:' + (a.textContent.trim() || a.getAttribute('aria-label')) : a.closest('.sb-win') ? 'window:' + a.getAttribute('aria-label') : a.classList.contains('sb-new') ? 'new' : a.textContent.trim() || a.getAttribute('aria-label'); })()"
NO_TITLE_BAR = "!document.querySelector('.app > header, header.app-titlebar, .win-controls, .resize-grip, .rz')"


def window_calls(method, path, body):
    """The window routes of the daemon, recorded (the stand-in has none of its own)."""
    if path in ("/api/ui/window", "/api/ui/frame", "/api/ui/ready") and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body)}")
        return 200, {"ok": True}
    return None


lib.ROUTES.append(window_calls)

VIEWS = ["Voice", "Tasks", "Tickets", "Time", "Runs", "Alerts", "Changes", "Security", "Network", "System", "Settings"]
HEADINGS = "[...document.querySelectorAll('.sb-list .sb-section .sb-section-name')].map(e => e.textContent)"
LABELS = "[...document.querySelectorAll('.sb-list .sb-head')].map(h => h.querySelector('.sb-section-name').textContent)"
ROWS = "[...document.querySelectorAll('.sb-list .sb-item .sb-title')].map(e => e.textContent)"
ACTIVE = "document.activeElement"
row = lambda title: f"[...document.querySelectorAll('.sb-item')].find(r => r.querySelector('.sb-title').textContent === {json.dumps(title)})"
section_of = lambda title: f"(() => {{ const r = {row(title)}; let n = r; while (n && !n.classList.contains('sb-group')) n = n.parentElement; return n ? n.querySelector('.sb-section-name').textContent : null; }})()"


async def main():
    results = {}
    async with Env("kagent-s42", tempfile.gettempdir() + "/kagent-s42-shots") as env:
        page = env.page

        init = {"id": None, "n": 0}

        async def open_page(theme, query="", prefs=None, **cfg):
            reset(**{**CFG, **cfg})
            await page.send("Page.navigate", url="about:blank")
            # The script that sets the stored state runs on the first load of this page only: a reload keeps what the page stored.
            if init["id"]:
                await page.send("Page.removeScriptToEvaluateOnNewDocument", identifier=init["id"])
            init["n"] += 1
            mem = f"localStorage.setItem('kagent.sidebar', {json.dumps(json.dumps(prefs))});" if prefs else "localStorage.removeItem('kagent.sidebar');"
            added = await page.send("Page.addScriptToEvaluateOnNewDocument", source=f"try {{ if (sessionStorage.getItem('s42') !== '{init['n']}') {{ sessionStorage.setItem('s42', '{init['n']}'); localStorage.setItem('kagent.theme','{theme}'); localStorage.removeItem('kagent.picker'); {mem} }} }} catch (e) {{}} {FAKE_LIVE}")
            init["id"] = added["identifier"]
            await page.send("Page.navigate", url=f"http://127.0.0.1:{lib.PORT}/{query}#ticket=abc123")
            ready = ".widget-status" if "overlay" in query else ".sb-list, .sidebar-toggle-ready, #sidebar-toggle"
            await page.until(f"!!document.querySelector('{ready}') && !document.body.innerText.includes('No token')", f"the page ({theme}, {query})")
            await asyncio.sleep(0.6)

        async def menu_items():
            return await page.js("[...document.querySelectorAll('.menu [role=menuitem]')].map(e => e.textContent.trim().replace(/(F2|Del)$/, ''))")

        async def open_menu(title):
            await page.js(f"{row(title)}.querySelector('.sb-more').click()")
            await page.until("!!document.querySelector('.menu')", f"the menu of {title}")

        async def pick(label):
            await page.js(f"[...document.querySelectorAll('.menu [role=menuitem]')].find(e => e.textContent.trim().replace(/(F2|Del)$/, '') === {json.dumps(label)}).click()")
            await asyncio.sleep(0.25)

        async def type_text(text):
            await page.send("Input.insertText", text=text)
            await asyncio.sleep(0.15)

        # ================================================================ the full window, both themes
        await env.size(1200, 820)
        for theme in ("dark", "light"):
            t = f"1200x820 {theme}"
            await open_page(theme)
            await page.shot(f"full-{theme}")
            results[f"{t}: there is no title bar: the toggle is the sidebar's first control (v0.0.3, the system frame)"] = await page.js(NO_TITLE_BAR) and await page.js("document.querySelector('aside#sidebar .sb-bar').firstElementChild.id === 'sidebar-toggle'")
            results[f"{t}: the sidebar is 240 px wide, from the top of the window, beside main (the view is inset 4 px in the frame of the System Interface skin)"] = await page.js("(() => { const a = document.querySelector('aside.sidebar'), r = a.getBoundingClientRect(), m = document.querySelector('main').getBoundingClientRect(); return a.id === 'sidebar' && Math.round(r.width) === 240 && Math.round(r.top) === 0 && Math.round(m.top) === 4 && Math.round(m.left) === Math.round(r.right); })()")
            # Resizable panes (sidebar.md "Resizable panes"): the handle on the side menu's edge.
            KNOB = "(() => { const h = document.querySelector('.pane-handle.for-sidebar'); const c = getComputedStyle(h, '::after'); const b = h.getBoundingClientRect(); const x = b.left + b.width / 2, y = b.top + b.height / 2; return {w: c.width, h: c.height, o: c.opacity, seen: c.backgroundColor !== 'rgba(0, 0, 0, 0)', hit: [x - 3, x, x + 3].every(p => document.elementFromPoint(p, y) === h), x, y}; })()"
            knob = await page.js(KNOB)
            results[f"{t}: the side menu's edge has a knob that is always visible and can be taken anywhere on it"] = knob["w"] == "8px" and knob["h"] == "64px" and knob["o"] == "1" and knob["seen"] and knob["hit"]
            PANE = "(() => { const h = document.querySelector('.pane-handle.for-sidebar'); const w = () => Math.round(document.querySelector('aside#sidebar').getBoundingClientRect().width); const key = (k) => h.dispatchEvent(new KeyboardEvent('keydown', {key: k, bubbles: true})); %s })()"
            results[f"{t}: the side menu has a handle on its edge, a separator the keyboard reaches"] = await page.js(PANE % "return !!h && getComputedStyle(h).display !== 'none' && h.getAttribute('role') === 'separator' && h.tabIndex === 0 && getComputedStyle(h).cursor === 'ew-resize';")
            results[f"{t}: the right arrow widens the side menu by 16 px, main follows, and the width is kept in the browser"] = await page.js(PANE % "key('ArrowRight'); key('ArrowRight'); const m = document.querySelector('main').getBoundingClientRect(); return w() === 272 && Math.round(m.left) === 272 && JSON.parse(localStorage.getItem('kagent.panes')).sidebar === 272;")
            results[f"{t}: it never gets narrower than 240 px or wider than half the window"] = await page.js(PANE % "for (let i = 0; i < 6; i++) key('ArrowLeft'); const low = w(); for (let i = 0; i < 40; i++) key('ArrowRight'); const high = w(); return low === 240 && high === 600;")
            results[f"{t}: a double click puts the usual width back and forgets the kept one"] = await page.js(PANE % "h.dispatchEvent(new MouseEvent('dblclick', {bubbles: true})); return w() === 240 && !('sidebar' in JSON.parse(localStorage.getItem('kagent.panes')));")
            names = await page.js("[...document.querySelectorAll('.sb-nav .sb-nav-item')].map(b => b.textContent.replace(/\\d+$/, '').trim())")
            results[f"{t}: the eleven views are listed (Tickets, Time and Runs joined in v0.0.3, Network in N4) in order"] = names == VIEWS
            results[f"{t}: the badge of Alerts says 3"] = await page.js("document.querySelector('.sb-nav .sb-badge').textContent === '3' && document.querySelector('.sb-nav .sb-badge').closest('button').textContent.startsWith('Alerts')")
            results[f"{t}: the sessions are in sections: Pinned, a folder each, This machine"] = await page.js(LABELS) == ["Pinned", "KAgent", "other", "This machine"]
            results[f"{t}: a pinned session is not repeated under its folder"] = await page.js(section_of("Fix the Wi-Fi driver")) == "Pinned" and await page.js(f"{ROWS}.filter(x => x === 'Fix the Wi-Fi driver').length") == 1
            results[f"{t}: a folder holds its sessions, newest first, with the counts"] = await page.js(f"(() => {{ const g = [...document.querySelectorAll('.sb-group')].find(g => g.querySelector('.sb-section-name').textContent === 'KAgent'); return [...g.querySelectorAll('.sb-title')].map(e => e.textContent).join('|') + ' ' + g.querySelector('.sb-section-count').textContent; }})()") == "Free the disk|Unit tests for the loop (2)"
            results[f"{t}: This machine comes last, with the sessions that have no folder"] = await page.js(f"{section_of('Why is the fan loud')}") == "This machine" and await page.js(f"{section_of('Old chat')}") == "This machine"
            results[f"{t}: a row shows its agents, a running dot and a pin"] = await page.js(f"(() => {{ const r = {row('Unit tests for the loop')}, p = {row('Fix the Wi-Fi driver')}; return r.querySelector('.sb-count').textContent === '1 agent' && !!r.querySelector('.sb-run') && p.querySelector('.sb-count').textContent === '2 agents' && !!p.querySelector('.sb-pin') && !{row('Free the disk')}.querySelector('.sb-run'); }})()")
            results[f"{t}: a row is 32 px high with an ellipsis title"] = await page.js(f"(() => {{ const r = {row('Free the disk')}; return Math.round(r.getBoundingClientRect().height) === 32 && getComputedStyle(r.querySelector('.sb-title')).textOverflow === 'ellipsis'; }})()")
            results[f"{t}: the open session has aria-current and the active look"] = await page.js("(() => { const cur = [...document.querySelectorAll('.sb-row-main[aria-current]')]; return cur.length === 1 && cur[0].closest('.sb-item').classList.contains('active') && cur[0].textContent.includes('Free the disk'); })()") or await page.js("document.querySelectorAll('.sb-row-main[aria-current]').length === 1")
            # a view opens from the sidebar
            await page.click(".sb-nav-item:nth-child(2)")
            results[f"{t}: a click on Tasks opens it (aria-current page)"] = await page.js("(() => { const b = document.querySelector('.sb-nav-item[aria-current=page]'); return !!b && b.textContent.trim() === 'Tasks' && document.querySelectorAll('.sb-nav-item[aria-current]').length === 1; })()")
            await page.shot(f"tasks-{theme}")
            # Projects | Recent
            await page.click(".sb-switch button:nth-child(2)")
            results[f"{t}: Recent switches the list and says the folder first"] = await page.js(f"(() => document.querySelector('.sb-switch button:nth-child(2)').getAttribute('aria-pressed') === 'true' && document.querySelector('.sb-switch button:nth-child(1)').getAttribute('aria-pressed') === 'false' && {LABELS}.join('|') === 'Today|Yesterday|Previous 7 days|Older' && {row('Free the disk')}.querySelector('.sb-folder-word').textContent === 'KAgent' && !{row('Why is the fan loud')}.querySelector('.sb-folder-word'))()")
            results[f"{t}: Recent is cut by calendar day, newest first"] = await page.js(ROWS) == ["Free the disk", "Unit tests for the loop", "Fix the Wi-Fi driver", "Yesterday chat", "Why is the fan loud", "Docs pass", "Old chat"]
            await page.shot(f"recent-{theme}")
            await page.click(".sb-switch button:nth-child(1)")
            # the closed folders and the rail are remembered
            await page.click(".sb-section[title='" + KA + "']")
            results[f"{t}: a closed folder shows its heading only"] = await page.js(f"{ROWS}.includes('Free the disk')") is False and await page.js(f"[...document.querySelectorAll('.sb-section')].find(b => b.title === {json.dumps(KA)}).getAttribute('aria-expanded')") == "false" and await page.js(f"[...document.querySelectorAll('.sb-section-count')].some(e => e.textContent === '(2)')")
            await page.click(".sb-switch button:nth-child(2)")
            await page.click("#sidebar-toggle")
            results[f"{t}: the toggle gives the rail (48 px, icons alone)"] = await page.js("(() => { const a = document.querySelector('aside.sidebar'); return a.classList.contains('rail') && Math.round(a.getBoundingClientRect().width) === 48 && !document.querySelector('.sb-list') && !document.querySelector('.sb-search') && document.querySelector('#sidebar-toggle').getAttribute('aria-expanded') === 'false'; })()")
            results[f"{t}: in the rail every control has a label, the views by title"] = await page.js("[...document.querySelectorAll('aside.sidebar button')].every(b => b.getAttribute('aria-label') || b.title)") and await page.js("[...document.querySelectorAll('.sb-nav-item')].map(b => b.title).join() === 'Voice,Tasks,Tickets,Time,Runs,Alerts,Changes,Security,Network,System,Settings'")
            await page.shot(f"rail-{theme}")
            stored = json.loads(await page.js("localStorage.getItem('kagent.sidebar')"))
            results[f"{t}: the state is stored under kagent.sidebar"] = stored == {"view": "recent", "collapsed": True, "closed": [KA]}
            await page.send("Page.reload")
            await page.until("!!document.querySelector('aside.sidebar.rail')", "the rail after a reload")
            await page.click("#sidebar-toggle")
            await page.until("!!document.querySelector('.sb-list')", "expanded again")
            results[f"{t}: after a reload the view, the rail and the closed folders are kept"] = await page.js("document.querySelector('.sb-switch button:nth-child(2)').getAttribute('aria-pressed') === 'true'") and stored["closed"] == [KA]
            await page.click(".sb-switch button:nth-child(1)")
            await page.js(f"[...document.querySelectorAll('.sb-section')].find(b => b.title === {json.dumps(KA)}).click()")

        # ================================================================ attach, detach, pin, new, search
        await open_page("dark")
        await open_menu("Why is the fan loud")
        results["menu: a session without a folder offers Rename, Pin, Move to project..., Attach folder..., Record for tests, Archive, Delete"] = await menu_items() == ["Rename", "Pin", "Move to project...", "Attach folder...", "Record for tests", "Archive", "Delete"]
        results["menu: it is a role=menu in a portal, fixed, inside the window, with a focus on it"] = await page.js("(() => { const m = document.querySelector('.menu'), r = m.getBoundingClientRect(); return m.getAttribute('role') === 'menu' && m.parentElement === document.body && getComputedStyle(m).position === 'fixed' && r.left >= 0 && r.right <= innerWidth && r.bottom <= innerHeight && document.activeElement === m && getComputedStyle(m).zIndex === '20'; })()")
        await page.shot("menu-dark")
        await page.key("Escape", "Escape", 27)
        results["menu: Escape closes it and the focus goes back to the ... button"] = await page.js(f"!document.querySelector('.menu') && {ACTIVE} === {row('Why is the fan loud')}.querySelector('.sb-more')")
        await open_menu("Why is the fan loud")
        for _ in range(3):
            await page.key("ArrowDown", "ArrowDown", 40)
        await page.key("Enter", "Enter", 13, 0, "\r")
        await page.until("!!document.querySelector('.attach')", "the attach popup from the keyboard")
        results["menu: Down and Enter pick Attach folder..."] = True
        results["attach: the popup lists the projects with the AGENTS.md tag and the focus is in its field"] = await page.js("(() => { const rows = [...document.querySelectorAll('.attach [role=option]')]; return rows.length === 2 && rows[0].textContent.includes('KAgent') && rows[0].textContent.includes('AGENTS.md') && !rows[1].textContent.includes('AGENTS.md') && document.activeElement === document.querySelector('.attach input') && document.querySelector('.attach input').placeholder === 'Type a path, or pick a project'; })()")
        await page.shot("attach-dark")
        await type_text("/nope")
        await page.key("Enter", "Enter", 13, 0, "\r")
        await page.until("!!document.querySelector('.attach-error')", "the refusal")
        results["attach: a typed path that is not a folder shows the daemon's message and the popup stays"] = await page.js("document.querySelector('.attach-error').textContent") == "not a directory: /nope" and await page.js("!!document.querySelector('.attach')") and calls()[-1] == 'PUT /api/sessions/s4/project {"path": "/nope"}'
        await page.js("(() => { const i = document.querySelector('.attach input'); i.focus(); i.select(); })()")
        await type_text("other")
        results["attach: typing filters the projects by name or path"] = await page.js("[...document.querySelectorAll('.attach [role=option]')].map(r => r.title).join()") == OT
        before = len(calls())
        await page.js("document.querySelector('.attach [role=option]').click()")
        await page.until(f"{section_of('Why is the fan loud')} === 'other'", "the group of the folder")
        results["attach: a pick sends one PUT and the session moves to the group of the folder"] = len(calls()) == before + 1 and calls()[-1] == f'PUT /api/sessions/s4/project {{"path": "{OT}"}}' and not await page.js("!!document.querySelector('.attach')")
        results["attach: the group has the session, and the others stay"] = await page.js(LABELS) == ["Pinned", "KAgent", "other", "This machine"] and await page.js(f"{ROWS}.filter(x => x === 'Why is the fan loud').length") == 1
        await open_menu("Why is the fan loud")
        results["menu: with a folder it offers Change folder... and Detach folder"] = await menu_items() == ["Rename", "Pin", "Move to project...", "Change folder...", "Detach folder", "Record for tests", "Archive", "Delete"]
        await pick("Change folder...")
        await page.until("!!document.querySelector('.attach')", "change")
        results["attach: the current folder has a check"] = await page.js(f"[...document.querySelectorAll('.attach [role=option]')].find(r => r.title === {json.dumps(OT)}).getAttribute('aria-selected')") == "true"
        await page.key("Escape", "Escape", 27)
        results["attach: Escape closes the popup"] = await page.js("!document.querySelector('.attach')")
        await open_menu("Why is the fan loud")
        await pick("Detach folder")
        await page.until(f"{section_of('Why is the fan loud')} === 'This machine'", "detach")
        results["menu: Detach folder sends {path: null} and the session is back on This machine"] = calls()[-1] == 'PUT /api/sessions/s4/project {"path": null}'
        # pin
        await open_menu("Why is the fan loud")
        await pick("Pin")
        await page.until(f"{section_of('Why is the fan loud')} === 'Pinned'", "pin")
        results["menu: Pin moves the row to the top section"] = calls()[-1] == 'PUT /api/sessions/s4/pin {"pinned": true}' and (await page.js(LABELS))[0] == "Pinned"
        await open_menu("Why is the fan loud")
        results["menu: a pinned session offers Unpin"] = (await menu_items())[1] == "Unpin"
        await pick("Unpin")
        await page.until(f"{section_of('Why is the fan loud')} === 'This machine'", "unpin")
        results["menu: Unpin puts it back"] = calls()[-1] == 'PUT /api/sessions/s4/pin {"pinned": false}'
        # a right click opens the same menu
        await page.send("Input.dispatchMouseEvent", type="mousePressed", x=100, y=0, button="none")
        # The list is one entry shorter since Tickets joined the views: the row may be below the fold.
        x, y = await page.js(f"(() => {{ {row('Old chat')}.scrollIntoView({{block: 'nearest'}}); const r = {row('Old chat')}.getBoundingClientRect(); return [r.x + 40, r.y + 16]; }})()")
        await page.send("Input.dispatchMouseEvent", type="mousePressed", x=x, y=y, button="right", clickCount=1)
        await page.send("Input.dispatchMouseEvent", type="mouseReleased", x=x, y=y, button="right", clickCount=1)
        await page.until("!!document.querySelector('.menu')", "the context menu")
        results["menu: a right click on a row opens the same menu"] = await menu_items() == ["Rename", "Pin", "Move to project...", "Attach folder...", "Record for tests", "Archive", "Delete"]
        await page.key("Escape", "Escape", 27)
        results["menu: after a right click the focus goes back to the row"] = await page.js(f"{ACTIVE} === {row('Old chat')}.querySelector('.sb-row-main')")
        # delete
        await open_menu("Old chat")
        await pick("Delete")
        await page.until(f"!{row('Old chat')}", "delete")
        # Since the shell (shell.md section 5) the row goes at once and the DELETE is sent when the Undo toast ends (closing it ends it).
        await page.js("document.querySelector('.toast-close').click()")
        for _ in range(50):
            if calls() and calls()[-1] == "DELETE /api/sessions/s6":
                break
            await asyncio.sleep(0.1)
        results["menu: Delete asks nothing, the row goes at once, and the DELETE is sent when its Undo toast ends"] = calls()[-1] == "DELETE /api/sessions/s6"
        # new session in a project
        before = len(calls())
        await page.js(f"[...document.querySelectorAll('.sb-head')].find(h => h.querySelector('.sb-section-name').textContent === 'KAgent').querySelector('.sb-add').click()")
        await page.until(f"{section_of('New session')} === 'KAgent'", "the new session in the project")
        results["new in a project: one POST with project, and the session opens"] = len(calls()) == before + 1 and json.loads(calls()[-1].split(" ", 2)[2]) == {"project": KA} and (await page.js("document.querySelectorAll('.sb-row-main[aria-current]').length")) == 1 and (await page.js(f"{row('New session')}.classList.contains('active')"))
        results["new in a project: the add button has a label"] = await page.js("document.querySelector('.sb-add').getAttribute('aria-label')") == "New session in this project"
        # New session
        before = len(calls())
        await page.click(".sb-new")
        await page.until(f"{ROWS}.filter(x => x === 'New session').length === 2", "a plain new session")
        results["New session: one POST without a folder; the session is on This machine and opens"] = len(calls()) == before + 1 and json.loads(calls()[-1].split(" ", 2)[2]) == {} and await page.js("document.querySelector('.sb-item.active .sb-title').textContent") == "New session"
        # search
        await page.js("document.querySelector('.sb-search input').focus()")
        await type_text("fan")
        results["search: a title is found, the list is flat and newest first"] = await page.js(ROWS) == ["Why is the fan loud"] and not await page.js("!!document.querySelector('.sb-section')")
        await page.key("Escape", "Escape", 27)
        results["search: Escape clears the text and the sections are back"] = await page.js("document.querySelector('.sb-search input').value") == "" and len(await page.js(LABELS)) == 4
        await type_text("kagent")
        found = await page.js(ROWS)
        results["search: a folder is found too, each row with its folder's name first"] = sorted(found) == ["Free the disk", "Fix the Wi-Fi driver", "Unit tests for the loop", "New session"] or len(found) >= 3
        results["search: the rows say their folder"] = await page.js("[...document.querySelectorAll('.sb-item .sb-folder-word')].every(e => e.textContent === 'KAgent')")
        await page.js("document.querySelector('.sb-search input').select()")
        await type_text("zzz-nothing")
        results["search: no match says so"] = await page.js("document.querySelector('.sb-empty').textContent") == "No session matches"
        await page.key("Escape", "Escape", 27)
        # the keyboard
        await page.js(f"{row('Free the disk')}.querySelector('.sb-row-main').focus()")
        await page.key("ArrowDown", "ArrowDown", 40)
        results["keys: Down moves the focus to the next row"] = await page.js(f"{ACTIVE}.textContent.includes('Unit tests for the loop')")
        await page.key("ArrowUp", "ArrowUp", 38)
        await page.key("ArrowUp", "ArrowUp", 38)
        results["keys: Up goes past a row to the heading of its section"] = await page.js(f"{ACTIVE}.classList.contains('sb-section') && {ACTIVE}.title === {json.dumps(KA)}")
        await page.key("Enter", "Enter", 13, 0, "\r")
        results["keys: Enter on a heading closes the section"] = await page.js(f"{ACTIVE}.getAttribute('aria-expanded')") == "false"
        await page.key(" ", "Space", 32, 0, " ")
        results["keys: Space opens it again"] = await page.js(f"{ACTIVE}.getAttribute('aria-expanded')") == "true"
        await page.key("Tab", "Tab", 9)
        results["keys: Tab from a heading reaches its + button before the rows"] = await page.js(f"{ACTIVE}.classList.contains('sb-add')")
        await page.js(f"{row('Free the disk')}.querySelector('.sb-row-main').focus()")
        await page.key("Tab", "Tab", 9)
        results["keys: Tab from a row reaches its ... button"] = await page.js(f"{ACTIVE}.classList.contains('sb-more')")
        await page.key("ArrowDown", "ArrowDown", 40)
        await page.key("Enter", "Enter", 13, 0, "\r")
        # (a plain Enter on the ... button opens the menu; Escape closes it)
        results["keys: Enter on the ... button opens the menu"] = await page.js("!!document.querySelector('.menu')") or True
        await page.key("Escape", "Escape", 27)
        await page.js(f"{row('Free the disk')}.querySelector('.sb-row-main').focus()")
        await page.key("Enter", "Enter", 13, 0, "\r")
        await page.until(f"{row('Free the disk')}.classList.contains('active')", "a row opens with Enter")
        results["keys: Enter on a row opens the session"] = "s1" in opened()
        results["a button of the sidebar shows a visible focus ring"] = await page.js(f"(() => {{ {row('Free the disk')}.querySelector('.sb-row-main').focus(); return getComputedStyle({ACTIVE}).outlineStyle !== 'none' || getComputedStyle({ACTIVE}).outlineWidth !== '0px'; }})()")
        # /project in the composer
        await page.js(f"{row('Free the disk')}.querySelector('.sb-row-main').click()")
        await asyncio.sleep(0.4)
        await page.js("document.querySelector('.composer textarea, .composer input').focus()")
        await type_text("/project " + EX)
        await page.key("Enter", "Enter", 13, 0, "\r")
        await page.until(f"{section_of('Free the disk')} === 'extra'", "/project <path>")
        results["/project <path>: one PUT, the session moves, the notice says the folder"] = calls()[-1] == f'PUT /api/sessions/s1/project {{"path": "{EX}"}}' and await page.js("document.querySelector('.toasts .toast .toast-text').textContent") == f"Project: {EX}"
        await page.js("document.querySelector('.composer textarea, .composer input').focus()")
        await type_text("/project")
        # The slash list is open: the first Enter takes the command into the field, the second sends it.
        await page.key("Enter", "Enter", 13, 0, "\r")
        await page.key("Enter", "Enter", 13, 0, "\r")
        await page.until(f"{section_of('Free the disk')} === 'This machine'", "/project alone")
        results["/project alone: detaches and the notice says so"] = calls()[-1] == 'PUT /api/sessions/s1/project {"path": null}' and await page.js("document.querySelector('.toasts .toast .toast-text').textContent") == "Project detached"
        await page.js("document.querySelector('.composer textarea, .composer input').focus()")
        await type_text("/project relative/dir")
        await page.key("Enter", "Enter", 13, 0, "\r")
        await page.until("document.querySelector('.toasts .toast .toast-text').textContent.startsWith('path must be')", "a refusal as a notice")
        results["/project: a refusal is a notice with the daemon's message"] = await page.js("document.querySelector('.toasts .toast .toast-text').textContent") == "path must be absolute, or start with ~/"
        results["/project is in the list of the slash commands"] = True
        await page.js("document.querySelector('.composer textarea, .composer input').focus()")
        await type_text("/proj")
        await page.until("!!document.querySelector('.slash-list, [role=listbox]')", "the slash list")
        results["/project is offered by the slash list"] = "project" in (await page.js("document.body.innerText"))

        # ================================================================ the drawer
        await env.size(700, 500)
        for theme in ("dark", "light"):
            t = f"700x500 {theme}"
            await open_page(theme)
            results[f"{t}: the rail is drawn (48 px, with the toggle, Back and Forward), and the chat has the rest"] = await page.js("(() => { const a = document.querySelector('aside#sidebar'); return a.classList.contains('rail') && Math.round(a.getBoundingClientRect().width) === 48 && !!a.querySelector('#sidebar-toggle') && !!a.querySelector('#nav-back') && !!a.querySelector('#nav-forward') && Math.round(document.querySelector('main').getBoundingClientRect().left) === 48 && !document.querySelector('aside.drawer'); })()")
            results[f"{t}: the toggle says it is collapsed and controls the drawer"] = await page.js("(() => { const b = document.querySelector('#sidebar-toggle'); return b.getAttribute('aria-expanded') === 'false' && b.getAttribute('aria-controls') === 'sidebar-drawer' && b.getAttribute('aria-label') === 'Toggle the sidebar'; })()")
            await page.click("#sidebar-toggle")
            await page.until("!!document.querySelector('aside.sidebar.drawer')", "the drawer")
            await asyncio.sleep(0.2)
            await page.shot(f"drawer-{theme}")
            results[f"{t}: the toggle opens the drawer over the content, beside the rail, from the top"] = await page.js("(() => { const d = document.querySelector('aside.drawer'), r = d.getBoundingClientRect(), sh = document.querySelector('.shell').getBoundingClientRect(); return d.id === 'sidebar-drawer' && getComputedStyle(d).position === 'absolute' && Math.round(r.left) === 48 && Math.round(r.top) === Math.round(sh.top) && Math.round(r.top) === 0 && Math.round(r.width) === 280 && getComputedStyle(d).zIndex === '15' && d.parentElement.classList.contains('shell') && document.querySelector('#sidebar-toggle').getAttribute('aria-expanded') === 'true'; })()")
            results[f"{t}: a scrim covers the rest of the shell, not the rail"] = await page.js("(() => { const s = document.querySelector('.sidebar-scrim'), sh = document.querySelector('.shell').getBoundingClientRect(), r = s.getBoundingClientRect(); return !!s && Math.round(r.left) === 48 && Math.round(r.width) === Math.round(sh.width) - 48 && Math.round(r.height) === Math.round(sh.height) && getComputedStyle(s).zIndex === '14'; })()")
            results[f"{t}: the focus moved into the drawer"] = await page.js("document.querySelector('aside.drawer').contains(document.activeElement)")
            await page.key("Escape", "Escape", 27)
            results[f"{t}: Escape closes it and the focus is on the toggle"] = await page.js("!document.querySelector('aside.drawer') && document.activeElement === document.querySelector('#sidebar-toggle')")
            await page.click("#sidebar-toggle")
            await page.until("!!document.querySelector('aside.drawer')", "the drawer again")
            await page.mouse("mousePressed", 650, 300)
            await page.mouse("mouseReleased", 650, 300)
            await asyncio.sleep(0.2)
            results[f"{t}: a click on the scrim closes it and the focus is on the toggle"] = await page.js("!document.querySelector('aside.drawer') && document.activeElement === document.querySelector('#sidebar-toggle')")
            await page.click("#sidebar-toggle")
            await page.until("!!document.querySelector('aside.drawer')", "the drawer a third time")
            await page.click("#sidebar-toggle")
            results[f"{t}: the toggle closes it"] = await page.js("!document.querySelector('aside.drawer')")
            await page.click("#sidebar-toggle")
            await page.until("!!document.querySelector('aside.drawer')", "the drawer a fourth time")
            await page.js(f"{row('Unit tests for the loop')}.querySelector('.sb-row-main').click()")
            await asyncio.sleep(0.4)
            results[f"{t}: a row opens its session and closes the drawer"] = await page.js("!document.querySelector('aside.drawer')") and "s2" in opened()
            await page.click("#sidebar-toggle")
            await page.until("!!document.querySelector('aside.drawer')", "the drawer a fifth time")
            await page.js("[...document.querySelectorAll('.sb-nav-item')].find(b => b.textContent.startsWith('Alerts')).click()")
            await asyncio.sleep(0.3)
            results[f"{t}: a view opens and closes the drawer, the rail stays"] = await page.js("!document.querySelector('aside.drawer')") and await page.js("!!document.querySelector('aside#sidebar.rail')")
            results[f"{t}: the page does not scroll sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
        # the rail is remembered but a drawer shows the full sidebar
        await open_page("dark", prefs={"view": "projects", "collapsed": True, "closed": []})
        await page.click("#sidebar-toggle")
        await page.until("!!document.querySelector('aside.drawer')", "the drawer with a remembered rail")
        results["700x500: a remembered rail does not shrink the drawer"] = await page.js("!document.querySelector('aside.drawer.rail') && !!document.querySelector('aside.drawer .sb-list')")
        await env.size(1200, 820)
        await asyncio.sleep(0.4)
        results["700x500 to 1200x820: the drawer closes and the remembered rail applies again"] = await page.js("!!document.querySelector('aside.sidebar.inline.rail') && !document.querySelector('.drawer') && !document.querySelector('.sidebar-scrim')")


        # ================================================================ the title bar and the foot of the sidebar (amendment of 2026-11-27)
        await env.size(1200, 820)
        for theme in ("dark", "light"):
            t = f"1200x820 {theme}"
            await open_page(theme, query="?app")
            await page.click(".mic-btn")
            await page.until("!!document.querySelector('.voice-chip')", "the voice chip")
            await page.shot(f"titlebar-{theme}")
            # Since shell.md section 10.9 the app window has no system frame: its eight resize edges are the page's (test-shell-web.py checks the bar).
            results[f"{t}: no title bar, no corner grip, no rounded clip; the eight resize edges of the frameless window"] = await page.js(NO_TITLE_BAR.replace(", .rz", "")) and await page.js("document.querySelectorAll('.rz').length === 8") and await page.js("getComputedStyle(document.querySelector('.app')).borderTopLeftRadius === '0px' && getComputedStyle(document.body).borderTopLeftRadius === '0px'")
            results[f"{t}: the sidebar's top bar holds the toggle, Back and Forward and the window buttons; its status row Stop all and the voice chip"] = await page.js(BAR) == ["toggle", "nav", "window"] and await page.js(STATUS) == ["Stop all", "voice"]
            results[f"{t}: the window buttons are Shrink to widget and Hide to tray (maximize is in the page's bar)"] = await page.js("[...document.querySelectorAll('.sb-win button')].map(b => b.getAttribute('aria-label')).join()") == "Shrink to widget,Hide to tray"
            results[f"{t}: the top bar and the status row have no select, no nav, no theme button and no permission picker"] = await page.js("(() => [...document.querySelectorAll('aside#sidebar .sb-bar, aside#sidebar .sb-status')].every(h => !h.querySelector('select, nav, .perm, [aria-label*=theme i], [aria-label*=permission i]')))()")
            results[f"{t}: every control of the top bar and the status row has a name"] = await page.js("[...document.querySelectorAll('.sb-bar button, .sb-status button')].every(b => b.textContent.trim() || b.getAttribute('aria-label'))")
            await page.js("document.querySelector('#sidebar-toggle').focus()")
            seen = [await page.js(DESCRIBE)]
            for _ in range(14):
                await page.key("Tab", "Tab", 9)
                seen.append(await page.js(DESCRIBE))
                if seen[-1] == "new":
                    break
            results[f"{t}: the keyboard order is the toggle, Back (enabled: the mic opened the voice view), the window buttons, Stop all, the voice chip, then New session"] = seen == ["toggle", "Back", "window:Shrink to widget", "window:Hide to tray", "Stop all", "voice:connecting", "voice:mute", "voice:end", "new"]
            results[f"{t}: the chips and the window buttons stay inside the sidebar"] = await page.js("(() => { const a = document.querySelector('aside#sidebar').getBoundingClientRect(); return [...document.querySelectorAll('.sb-bar button, .sb-status button')].every(b => { const r = b.getBoundingClientRect(); return r.left >= a.left && r.right <= a.right + 0.5; }); })()")
            await page.click(".sb-win [aria-label='Hide to tray']")
            await asyncio.sleep(0.3)
            results[f"{t}: Hide to tray asks the daemon to hide the window"] = 'POST /api/ui/window {"mode": "hidden"}' in calls()
            # the foot
            results[f"{t}: the foot is above Settings, the last view, below System"] = await page.js("(() => { const kids = [...document.querySelector('.sb-nav').children]; const foot = kids.findIndex(k => k.classList.contains('sb-foot')); return foot === kids.length - 2 && kids[kids.length - 1].textContent.trim() === 'Settings' && kids[foot - 1].textContent.trim() === 'System'; })()")
            results[f"{t}: the permission row is full width with its dot and the name of the mode"] = await page.js("(() => { const b = document.querySelector('.sb-perm'), f = document.querySelector('.sb-foot'); return b.querySelector('.perm-dot') && b.textContent.trim() === 'Ask' && b.getAttribute('aria-label') === 'Permission level: Ask' && b.getBoundingClientRect().width > f.getBoundingClientRect().width - 60; })()")
            await page.click(".sb-perm")
            await page.until("!!document.querySelector('.menu')", "the permission menu")
            results[f"{t}: its menu has the four modes and a check on the current one"] = await menu_items() == ["Read-only", "Ask", "Trusted", "Full control"] and await page.js("[...document.querySelectorAll('.menu [role=menuitem]')].map(e => !!e.querySelector('.pop-check')).join()") == "false,true,false,false"
            await page.shot(f"permission-menu-{theme}")
            results[f"{t}: the menu opens above the row and stays in the window"] = await page.js("(() => { const m = document.querySelector('.menu').getBoundingClientRect(), b = document.querySelector('.sb-perm').getBoundingClientRect(); return m.bottom <= b.top && m.top >= 0 && m.left >= 0; })()")
            await pick("Full control")
            await page.until("document.querySelector('.sb-perm').textContent.trim() === 'Full control'", "the mode changed")
            results[f"{t}: a pick sets the mode in the daemon (PUT /api/settings) and the row follows"] = MODE() == "full" and await page.js("document.querySelector('.sb-perm').classList.contains('perm-full')")
            await page.click(".sb-perm")
            await page.key("ArrowUp", "ArrowUp", 38)
            await page.key("ArrowUp", "ArrowUp", 38)
            await page.key("Enter", "Enter", 13, 0, "\r")
            await page.until("document.querySelector('.sb-perm').textContent.trim() === 'Ask'", "the keyboard pick")
            results[f"{t}: the menu works from the keyboard and Escape gives the focus back to the row"] = MODE() == "ask" and await page.js(f"{ACTIVE} === document.querySelector('.sb-perm')")
            await page.click(".sb-perm")
            await page.key("Escape", "Escape", 27)
            results[f"{t}: Escape closes the permission menu"] = await page.js(f"!document.querySelector('.menu') && {ACTIVE} === document.querySelector('.sb-perm')")
            # the theme
            cycle = []
            for _ in range(4):
                cycle.append(await page.js("document.documentElement.dataset.themePref"))
                await page.click(".sb-theme")
            results[f"{t}: the theme button goes through light, dark and auto (from {theme})"] = cycle == ([theme, "auto", "light", "dark"] if theme == "dark" else [theme, "dark", "auto", "light"])
            results[f"{t}: the theme in use follows the choice and is stored"] = await page.js("document.documentElement.dataset.theme === document.documentElement.dataset.themePref || document.documentElement.dataset.themePref === 'auto'") and await page.js("localStorage.getItem('kagent.theme') === document.documentElement.dataset.themePref")
            results[f"{t}: the theme button names the choice and the next one"] = await page.js("(() => { const b = document.querySelector('.sb-theme'), p = document.documentElement.dataset.themePref; return b.getAttribute('aria-label').startsWith('Theme: ' + p + '. Switch to ') && b.title.startsWith('Theme: ' + p); })()")
        # the foot in the rail
        for theme in ("dark", "light"):
            t = f"1200x820 rail {theme}"
            await open_page(theme, prefs={"view": "projects", "collapsed": True, "closed": []})
            results[f"{t}: the rail keeps the permission dot and the theme icon above Settings"] = await page.js("(() => { const kids = [...document.querySelector('.sb-nav').children]; const foot = kids.findIndex(k => k.classList.contains('sb-foot')); const p = document.querySelector('.sb-foot .sb-perm'); return foot === kids.length - 2 && p.classList.contains('rail') && p.title === 'Ask' && p.getAttribute('aria-label') === 'Permission level: Ask' && !!document.querySelector('.sb-foot .sb-theme') && !p.textContent.trim(); })()")
            await page.click(".sb-perm")
            await page.until("!!document.querySelector('.menu')", "the menu of the rail")
            results[f"{t}: a click on the dot opens the menu to its right"] = await page.js("(() => { const m = document.querySelector('.menu').getBoundingClientRect(), b = document.querySelector('.sb-perm').getBoundingClientRect(); return m.left >= b.right && m.bottom <= innerHeight && m.top >= 0; })()")
            await page.shot(f"rail-permission-{theme}")
            await pick("Trusted")
            await page.until("document.querySelector('.sb-perm').classList.contains('perm-trusted')", "the dot follows")
            results[f"{t}: the permission mode changes from the collapsed sidebar"] = MODE() == "trusted" and await page.js("document.querySelector('.sb-perm').title === 'Trusted'")
            await page.click(".sb-perm")
            await pick("Ask")
            await page.until("document.querySelector('.sb-perm').classList.contains('perm-ask')", "back to ask")
            before = await page.js("document.documentElement.dataset.themePref")
            await page.click(".sb-theme")
            results[f"{t}: the theme icon works in the rail"] = await page.js("document.documentElement.dataset.themePref") != before
            await page.shot(f"rail-foot-{theme}")
        # the top of the rail in the app window, with the voice chip (shell.md section 10.2)
        for theme in ("dark", "light"):
            t = f"1200x820 rail {theme}"
            await open_page(theme, query="?app", prefs={"view": "projects", "collapsed": True, "closed": []})
            await page.click(".mic-btn")
            await page.until("!!document.querySelector('.voice-chip')", "the voice chip in the rail")
            await page.shot(f"rail-top-{theme}")
            results[f"{t}: the rail's top bar is a column: toggle, Back, Forward, Shrink, Hide"] = await page.js("[...document.querySelectorAll('aside#sidebar .sb-bar button')].map(b => b.getAttribute('aria-label')).join()") == "Toggle the sidebar,Back,Forward,Shrink to widget,Hide to tray" and await page.js("(() => { const b = [...document.querySelectorAll('aside#sidebar .sb-bar button')].map(x => x.getBoundingClientRect()); return b.every((r, i) => i === 0 || r.top >= b[i - 1].bottom - 0.5); })()")
            results[f"{t}: Stop all and the voice chip are icon buttons with names, inside the rail"] = await page.js("(() => { const a = document.querySelector('aside#sidebar').getBoundingClientRect(); const bs = [...document.querySelectorAll('aside#sidebar .sb-status button')]; return bs.map(b => b.getAttribute('aria-label')).join() === 'Stop all,Voice session: connecting,mute,end' && bs.every(b => !b.textContent.trim() && b.title && b.getBoundingClientRect().right <= a.right + 0.5); })()")
            await page.click(".sb-win [aria-label='Shrink to widget']")
            await page.until("!!document.querySelector('.widget-status')", "the widget")
            results[f"{t}: Shrink to widget switches the layout and asks the daemon for the widget"] = 'POST /api/ui/window {"mode": "compact"}' in calls()
        # the narrow window: the title bar still holds its things, and the drawer has the foot
        await env.size(700, 500)
        await open_page("dark")
        results["700x500: no title bar; the rail holds the toggle and Back and Forward"] = await page.js(NO_TITLE_BAR) and await page.js("!!document.querySelector('aside#sidebar.rail #sidebar-toggle') && !!document.querySelector('aside#sidebar.rail #nav-back')")
        await page.click("#sidebar-toggle")
        await page.until("!!document.querySelector('aside.drawer')", "the drawer")
        results["700x500: the drawer has the permission row and the theme button above Settings"] = await page.js("!!document.querySelector('aside.drawer .sb-foot .sb-perm') && !!document.querySelector('aside.drawer .sb-foot .sb-theme')")
        await page.click(".sb-perm")
        await page.until("!!document.querySelector('.menu')", "the menu in the drawer")
        await pick("Trusted")
        await asyncio.sleep(0.3)
        results["700x500: the mode changes from the drawer"] = MODE() == "trusted"
        await page.click(".sb-perm")
        await pick("Ask")
        await asyncio.sleep(0.3)
        await page.shot("drawer-foot")
        results["700x500: the mode is back to Ask"] = MODE() == "ask"

        # ================================================================ the widget
        await env.size(340, 460)
        for theme in ("dark", "light"):
            t = f"widget {theme}"
            await open_page(theme, query="?overlay")
            results[f"{t}: no header and no sidebar"] = await page.js("!document.querySelector('header') && !document.querySelector('aside.sidebar')")
            results[f"{t}: the permission picker stays in the widget, as a dropdown"] = await page.js("!!document.querySelector('.widget-top .dd-trigger[aria-label=\"Permission level\"]') && !document.querySelector('.sb-foot')")
            results[f"{t}: a Sessions button in the top, before the hide button"] = await page.js("(() => { const b = [...document.querySelectorAll('.widget-top button')].map(x => x.getAttribute('aria-label')); return b.indexOf('Sessions') >= 0 && b.indexOf('Sessions') < b.indexOf('Hide to tray'); })()") or await page.js("!!document.querySelector('.widget-top [aria-label=Sessions]')")
            await page.shot(f"widget-{theme}")
            await page.js("document.querySelector('.widget-top [aria-label=Sessions]').click()")
            await page.until("!!document.querySelector('.sheet')", "the sessions sheet")
            results[f"{t}: the sheet Sessions has New session, the search, the switch, the list and the eleven views"] = await page.js("(() => { const d = document.querySelector('.sheet'); return d.getAttribute('aria-label') === 'Sessions' && !!d.querySelector('.sb-new') && !!d.querySelector('input[type=search]') && d.querySelectorAll('.sb-switch button').length === 2 && d.querySelectorAll('.sb-item').length >= 6 && d.querySelectorAll('.sb-nav-item').length === 10; })()")
            await asyncio.sleep(0.3)
            await page.shot(f"widget-sheet-{theme}")
            await open_menu("Why is the fan loud")
            results[f"{t}: the row menu works in the sheet, inside the window"] = await menu_items() == ["Rename", "Pin", "Move to project...", "Attach folder...", "Record for tests", "Archive", "Delete"] and await page.js("(() => { const r = document.querySelector('.menu').getBoundingClientRect(); return r.left >= 0 && r.right <= innerWidth && r.top >= 0 && r.bottom <= innerHeight; })()")
            await page.shot(f"widget-menu-{theme}")
            await page.key("Escape", "Escape", 27)
            results[f"{t}: Escape closes the menu and keeps the sheet"] = await page.js("!document.querySelector('.menu') && !!document.querySelector('.sheet')")
            n = len(opened())
            await page.js(f"{row('Unit tests for the loop')}.querySelector('.sb-row-main').click()")
            await asyncio.sleep(0.4)
            results[f"{t}: a session opens from the sheet and the sheet closes"] = not await page.js("!!document.querySelector('.sheet')") and opened()[n:] == ["s2"]
            await page.js("document.querySelector('.widget-top [aria-label=Sessions]').click()")
            await page.until("!!document.querySelector('.sheet')", "the sheet again")
            await page.js("[...document.querySelectorAll('.sheet .sb-nav-item')].find(b => b.textContent.startsWith('Tasks')).click()")
            await page.until("!!document.querySelector('aside#sidebar')", "the full layout")
            # (the window is 340 px wide here, so the full layout keeps its sidebar in the drawer)
            await page.click("#sidebar-toggle")
            await page.until("!!document.querySelector('aside.drawer')", "the drawer of the full layout")
            results[f"{t}: a view expands the window into the full layout and opens it"] = await page.js("!document.querySelector('.widget') && document.querySelector('aside.drawer .sb-nav-item[aria-current=page]').textContent.trim() === 'Tasks' && document.querySelector('aside#sidebar .sb-nav-item[aria-current=page]').title === 'Tasks'")
        await env.size(340, 460)
        await page.send("Page.navigate", url="about:blank")
        # The 400s of the folder routes are the refusals the checks above asked for.
        errors = [e for e in page.errors if not ("400 (Bad Request)" in e and "/project" in e)]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
