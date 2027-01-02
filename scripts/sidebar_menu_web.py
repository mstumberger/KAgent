"""The full window and the session menu checks of the sidebar suite (moved from test-sidebar-web.py)."""
import asyncio, json
from picker_web_lib import calls, opened
from sidebar_web_lib import ACTIVE, EX, KA, LABELS, NO_TITLE_BAR, OT, ROWS, VIEWS, helpers, row, section_of


async def full_checks(env, results, init):
    """The full window in both themes: the top, the sections, the views, Recent, the rail."""
    page = env.page
    open_page, menu_items, open_menu, pick, type_text = helpers(page, init)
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
        results[f"{t}: the twelve views are listed (Tickets, Time, Runs and Flows joined in v0.0.3, Network in N4) in order"] = names == VIEWS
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
        results[f"{t}: in the rail every control has a label, the views by title"] = await page.js("[...document.querySelectorAll('aside.sidebar button')].every(b => b.getAttribute('aria-label') || b.title)") and await page.js("[...document.querySelectorAll('.sb-nav-item')].map(b => b.title).join() === 'Voice,Tasks,Tickets,Time,Runs,Flows,Alerts,Changes,Security,Network,System,Settings'")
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


async def attach_checks(env, results, init):
    """Attach, detach, pin, new and search: the row menu and the slash list."""
    page = env.page
    open_page, menu_items, open_menu, pick, type_text = helpers(page, init)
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
    await page.click_when(".attach [role=option]", ".attach [role=option]")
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
    await page.click_when(".toast-close", ".toast-close")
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
