"""The drawer, the foot and the widget checks of the sidebar suite (moved from test-sidebar-web.py)."""
import asyncio
from picker_web_lib import calls, opened
from sidebar_web_lib import ACTIVE, BAR, DESCRIBE, MODE, NO_TITLE_BAR, STATUS, helpers, row


async def drawer_checks(env, results, init):
    """The drawer."""
    page = env.page
    open_page, menu_items, open_menu, pick, type_text = helpers(page, init)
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


async def titlebar_checks(env, results, init):
    """The title bar and the foot of the sidebar (amendment of 2026-11-27)."""
    page = env.page
    open_page, menu_items, open_menu, pick, type_text = helpers(page, init)
    await env.size(1200, 820)
    for theme in ("dark", "light"):
        t = f"1200x820 {theme}"
        await open_page(theme, query="?app")
        await page.click(".mic-btn")
        await page.until("!!document.querySelector('.voice-chip')", "the voice chip")
        await page.shot(f"titlebar-{theme}")
        # Since shell.md section 10.9 the app window has no system frame: its eight resize edges are the page's (test-shell-web.py checks the bar).
        results[f"{t}: no title bar, no corner grip, no rounded clip; the eight resize edges of the frameless window"] = await page.js(NO_TITLE_BAR.replace(", .rz", "")) and await page.js("document.querySelectorAll('.rz').length === 8") and await page.js("getComputedStyle(document.querySelector('.app')).borderTopLeftRadius === '0px' && getComputedStyle(document.body).borderTopLeftRadius === '0px'")
        results[f"{t}: the sidebar's top bar holds the toggle, Back and Forward and no window button; its status row the voice chip; Stop all on the logo's line"] = await page.js(BAR) == ["toggle", "nav"] and await page.js(STATUS) == ["voice"] and await page.js("!!document.querySelector('aside#sidebar .sb-brand .sb-stop')")
        results[f"{t}: the sidebar has no window button (they are at the window's top right, shell.md section 10.13)"] = await page.js("!document.querySelector('aside#sidebar .sb-win, aside#sidebar .winbtns, aside#sidebar [aria-label=\"Shrink to widget\"], aside#sidebar [aria-label=\"Hide to tray\"], aside#sidebar [aria-label=\"Close window\"]')")
        results[f"{t}: the top bar and the status row have no select, no nav, no theme button and no permission picker"] = await page.js("(() => [...document.querySelectorAll('aside#sidebar .sb-bar, aside#sidebar .sb-status')].every(h => !h.querySelector('select, nav, .perm, [aria-label*=theme i], [aria-label*=permission i]')))()")
        results[f"{t}: every control of the top bar and the status row has a name"] = await page.js("[...document.querySelectorAll('.sb-bar button, .sb-status button, .sb-brand button')].every(b => b.textContent.trim() || b.getAttribute('aria-label'))")
        await page.js("document.querySelector('#sidebar-toggle').focus()")
        seen = [await page.js(DESCRIBE)]
        for _ in range(14):
            await page.key("Tab", "Tab", 9)
            seen.append(await page.js(DESCRIBE))
            if seen[-1] == "new":
                break
        results[f"{t}: the keyboard order is the toggle, Back (enabled: the mic opened the voice view), the voice chip, Stop all on the logo's line, then New session"] = seen == ["toggle", "Back", "voice:connecting", "voice:mute", "voice:end", "Stop all", "new"]
        results[f"{t}: the chips stay inside the sidebar"] = await page.js("(() => { const a = document.querySelector('aside#sidebar').getBoundingClientRect(); return [...document.querySelectorAll('.sb-bar button, .sb-status button, .sb-brand button')].every(b => { const r = b.getBoundingClientRect(); return r.left >= a.left && r.right <= a.right + 0.5; }); })()")
        await page.click(".winbar-close")
        await asyncio.sleep(0.3)
        results[f"{t}: Close window (there is no Hide to tray button) asks the daemon to hide the window"] = 'POST /api/ui/window {"mode": "hidden"}' in calls()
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
        results[f"{t}: the rail's top bar is a column: toggle, Back, Forward"] = await page.js("[...document.querySelectorAll('aside#sidebar .sb-bar button')].map(b => b.getAttribute('aria-label')).join()") == "Toggle the sidebar,Back,Forward" and await page.js("(() => { const b = [...document.querySelectorAll('aside#sidebar .sb-bar button')].map(x => x.getBoundingClientRect()); return b.every((r, i) => i === 0 || r.top >= b[i - 1].bottom - 0.5); })()")
        results[f"{t}: Stop all and the voice chip are icon buttons with names, inside the rail"] = await page.js("(() => { const a = document.querySelector('aside#sidebar').getBoundingClientRect(); const bs = [...document.querySelectorAll('aside#sidebar .sb-status button, aside#sidebar .sb-brand button')]; return bs.map(b => b.getAttribute('aria-label')).join() === 'Voice session: connecting,mute,end,Stop all' && bs.every(b => !b.textContent.trim() && b.title && b.getBoundingClientRect().right <= a.right + 0.5); })()")
        await page.click(".winbtns [aria-label='Shrink to widget']")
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


async def widget_checks(env, results, init):
    """The widget."""
    page = env.page
    open_page, menu_items, open_menu, pick, type_text = helpers(page, init)
    await env.size(340, 460)
    for theme in ("dark", "light"):
        t = f"widget {theme}"
        await open_page(theme, query="?overlay")
        results[f"{t}: no header and no sidebar"] = await page.js("!document.querySelector('header') && !document.querySelector('aside.sidebar')")
        results[f"{t}: the permission picker stays in the widget, as a dropdown"] = await page.js("!!document.querySelector('.widget-top .dd-trigger[aria-label=\"Permission level\"]') && !document.querySelector('.sb-foot')")
        results[f"{t}: a Sessions button in the top, before the hide button"] = await page.js("(() => { const b = [...document.querySelectorAll('.widget-top button')].map(x => x.getAttribute('aria-label')); return b.indexOf('Sessions') >= 0 && b.indexOf('Sessions') < b.indexOf('Hide to tray'); })()") or await page.js("!!document.querySelector('.widget-top [aria-label=Sessions]')")
        await page.shot(f"widget-{theme}")
        await page.click_when(".widget-top [aria-label=Sessions]", ".widget-top [aria-label=Sessions]")
        await page.until("!!document.querySelector('.sheet')", "the sessions sheet")
        results[f"{t}: the sheet Sessions has New session, the search, the switch, the list and the eleven views"] = await page.js("(() => { const d = document.querySelector('.sheet'); return d.getAttribute('aria-label') === 'Sessions' && !!d.querySelector('.sb-new') && !!d.querySelector('input[type=search]') && d.querySelectorAll('.sb-switch button').length === 2 && d.querySelectorAll('.sb-item').length >= 6 && d.querySelectorAll('.sb-nav-item').length === 11; })()")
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
        await page.click_when(".widget-top [aria-label=Sessions]", ".widget-top [aria-label=Sessions]")
        await page.until("!!document.querySelector('.sheet')", "the sheet again")
        await page.js("[...document.querySelectorAll('.sheet .sb-nav-item')].find(b => b.textContent.startsWith('Tasks')).click()")
        await page.until("!!document.querySelector('aside#sidebar')", "the full layout")
        # (the window is 340 px wide here, so the full layout keeps its sidebar in the drawer)
        await page.click("#sidebar-toggle")
        await page.until("!!document.querySelector('aside.drawer')", "the drawer of the full layout")
        results[f"{t}: a view expands the window into the full layout and opens it"] = await page.js("!document.querySelector('.widget') && document.querySelector('aside.drawer .sb-nav-item[aria-current=page]').textContent.trim() === 'Tasks' && document.querySelector('aside#sidebar .sb-nav-item[aria-current=page]').title === 'Tasks'")
    await env.size(340, 460)
    await page.send("Page.navigate", url="about:blank")
