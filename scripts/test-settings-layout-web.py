#!/usr/bin/env python3
"""Settings take over the sidebar, every settings page fits every size, warnings stay inside their bar, the close button
(ui-settings.md section 22), in headless Chrome against the mocked API of picker_web_lib.py (a real kagentd on a temporary home answers the rest).

- (once, dark) the sidebar swap: Settings replaces the sidebar's content with Back and the menu (no second column), Back and Escape return the view the owner was on;
- every settings section x 2560x1440, 1920x1080, 1200x820, 800x600, 360x640 x dark and light: no sideways scroll of the page or of the page body, no
  control outside the column, the body of a page scrolls, the header leaves room for it;
- warnings at 360x640, 500x400 and 800x300: one, several and a very long toast, and the amber bars in the flow: the sidebar's controls stay reachable
  (nothing covers them), the stack is bounded;
- switches: focusing the last one of a page, and a click on a low one, never scroll `main` (the whole screen);
- the close button: only in the app window (?app), posts {mode: "hidden"} to /api/ui/window, absent in a browser tab and in the widget.
Screenshots go to /tmp/kagent-settings-layout-shots/ (removed at the end of a clean run). Run from the repo root with KAGENT_DIST set to a build of web/."""
import tempfile
import asyncio, json, os, re, shutil, sys
import picker_web_lib as lib
from picker_web_lib import Env, calls, dd_open, dd_set, report
from models_web_lib import open_provider

SHOTS = tempfile.gettempdir() + "/kagent-settings-layout-shots"
SIZES = [(2560, 1440), (1920, 1080), (1200, 820), (800, 600), (360, 640)]
SECTIONS = re.findall(r'^\s{4}id: "([a-z-]+)"', open("web/src/settings/registry.ts").read(), re.M)
LONG = "Warning: " + "withalongunbrokenwordthatkeepsgoing" * 5 + " and more text that has to wrap onto many lines of the bar " * 5

# What a page must satisfy: nothing sideways in the page or in its body, controls inside the column, the body can scroll and has room.
PAGE = """(() => {
  const root = document.documentElement, vw = innerWidth, vh = innerHeight;
  const body = document.querySelector('.settings-detail .ui-section-scroll, .settings-detail .page');
  const bad = [];
  if (root.scrollWidth > vw + 1) bad.push('page scrolls sideways ' + root.scrollWidth + '>' + vw);
  if (!body) return JSON.stringify(['no page body']);
  if (body.scrollWidth > body.clientWidth + 1) bad.push('body scrolls sideways ' + body.scrollWidth + '>' + body.clientWidth);
  const cs = getComputedStyle(body);
  if (body.scrollHeight > body.clientHeight + 1 && !/auto|scroll/.test(cs.overflowY)) bad.push('body taller than the window and not scrollable');
  if (body.clientHeight < Math.min(120, vh * 0.25)) bad.push('body has no room: ' + body.clientHeight + ' of ' + vh);
  const box = body.getBoundingClientRect();
  const hidden = (e) => { for (let n = e; n && n !== body; n = n.parentElement) { const c = getComputedStyle(n); if (c.display === 'none' || c.visibility === 'hidden') return true; if (/auto|scroll/.test(c.overflowX) && n !== body && n.scrollWidth > n.clientWidth + 1) return 'scrolls'; } return false; };
  for (const e of body.querySelectorAll('button, input:not([type=hidden]), select, textarea, a[href], [role=switch]')) {
    const r = e.getBoundingClientRect();
    if (!r.width || !r.height || hidden(e)) continue;
    if (r.left < box.left - 1 || r.right > box.right + 1) bad.push('control outside the column: ' + (e.getAttribute('aria-label') || e.textContent.trim().slice(0, 30) || e.className) + ' ' + Math.round(r.left) + '..' + Math.round(r.right) + ' of ' + Math.round(box.left) + '..' + Math.round(box.right));
  }
  return JSON.stringify(bad.slice(0, 4));
})()"""

# Whether a control is the one at its own centre (nothing covers it); a control the sidebar scrolls out of view is scrolled to first.
REACH = """((sel) => { const e = document.querySelector(sel); if (!e) return 'absent'; e.scrollIntoView({block: 'nearest'}); const r = e.getBoundingClientRect();
  const t = document.elementFromPoint(Math.min(Math.max(r.x + r.width / 2, 0), innerWidth - 1), Math.min(Math.max(r.y + r.height / 2, 0), innerHeight - 1));
  return t && (e === t || e.contains(t)) ? 'ok' : 'covered by ' + (t && (t.className && t.className.baseVal === undefined ? t.className : t.tagName)); })"""


RETRIES = {"n": 0}


# A switch's checkbox is hidden with `position: absolute`: in a parent that is not positioned it belongs to `main`, and focusing it
# scrolls the whole screen (the header goes, the bottom is empty). Focus the last switch of the page and see where `main` stands.
FOCUS_LAST = """(() => { const m = document.querySelector('main'); m.scrollTop = 0;
  const all = [...document.querySelectorAll('.settings-detail .ui-toggle input:not(:disabled), .settings-detail .pv-switch input:not(:disabled)')];
  if (!all.length) return 0;
  all[all.length - 1].focus(); const at = m.scrollTop; m.scrollTop = 0; document.activeElement.blur(); return at; })()"""


async def open_(env, theme, **kw):
    """Env.open, again when the mock closed a kept-alive connection (Chrome then shows ERR_EMPTY_RESPONSE)."""
    for attempt in range(6):
        try:
            return await env.open(theme, **kw)
        except RuntimeError:
            RETRIES["n"] += 1
            if attempt == 5:
                raise
            await asyncio.sleep(0.7)


def clear_shots():
    shutil.rmtree(SHOTS, ignore_errors=True)


async def goto(page, section):
    await page.js(f"history.pushState(null, '', '/settings/{section}'); window.dispatchEvent(new PopStateEvent('popstate'))")
    await page.until(f"document.querySelector('.settings')?.dataset.section === '{section}' && !!document.querySelector('.settings-detail .ui-section-scroll, .settings-detail .page')", f"section {section}")
    await page.settle(0.25)


async def sweep(env, results, theme):
    page = env.page
    for w, h in SIZES:
        await env.size(w, h)
        await open_(env, theme, hash="&view=settings&section=general")
        await page.settle(0.3)
        failures, shifted = {look: [] for look in lib.THEMES}, []
        for section in SECTIONS:
            await goto(page, section)
            for look, found in (await lib.by_theme(page, PAGE)).items():
                bad = json.loads(found)
                if bad:
                    failures[look].append(f"{section}: {'; '.join(bad)}")
                    await page.shot(f"{section}-{w}x{h}-{look}")
            # Where the focus scrolls does not depend on the theme: once.
            at = await page.js(FOCUS_LAST)
            if at:
                shifted.append(f"{section}: main scrolled by {at}")
        for look, lines in failures.items():
            for f in lines:
                print("  ", look, f"{w}x{h}", f)
            results[f"{w}x{h} {look}: every one of the {len(SECTIONS)} settings pages fits"] = not lines
        for f in shifted:
            print("  ", f"{w}x{h}", f)
        results[f"{w}x{h}: focusing the last switch of a page never scrolls the whole screen"] = not shifted


async def swap(env, results, theme):
    page = env.page
    await env.size(1200, 820)
    await open_(env, theme, hash="&view=voice")
    await page.js("[...document.querySelectorAll('.sb-nav-item')].find(b => b.textContent.trim() === 'Settings').click()")
    await page.until("!!document.querySelector('.sb-back')", "Back in the sidebar")
    results[f"{theme}: Settings put Back and the menu in the sidebar"] = await page.js("!!document.querySelector('aside#sidebar .sb-back') && !!document.querySelector('aside#sidebar nav.settings-nav .settings-nav-item')")
    results[f"{theme}: the list of sessions and the views are gone while Settings are open"] = await page.js("!document.querySelector('aside#sidebar .sb-list') && !document.querySelector('aside#sidebar .sb-nav')")
    results[f"{theme}: there is one sidebar, the page has no menu column of its own"] = await page.js("document.querySelectorAll('aside.sidebar').length === 1 && document.querySelectorAll('nav.settings-nav').length === 1 && !document.querySelector('.settings > nav, .settings-detail ~ nav')")
    await page.js("[...document.querySelectorAll('.settings-nav-item')].find(b => b.textContent.trim() === 'Voice').click()")
    await page.until("document.querySelector('.settings')?.dataset.section === 'voice'", "the page of the menu item")
    results[f"{theme}: a menu item opens its page and is the current one"] = await page.js("document.querySelector('.settings-nav-item.active').textContent.trim() === 'Voice'")
    await page.js("document.querySelector('.sb-back').click()")
    await page.until("!document.querySelector('.sb-back')", "Back")
    view = await page.js("location.hash + ' ' + location.pathname")
    results[f"{theme}: Back returns the normal sidebar and the view the owner was on (Voice)"] = "voice" in view and await page.js("!!document.querySelector('aside#sidebar .sb-list') && !document.querySelector('nav.settings-nav')")
    await page.js("[...document.querySelectorAll('.sb-nav-item')].find(b => b.textContent.trim() === 'Settings').click()")
    await page.until("!!document.querySelector('.sb-back')", "Settings again")
    await page.key("Escape", "Escape", 27)
    await page.until("!document.querySelector('.sb-back')", "Escape")
    results[f"{theme}: Escape does the same as Back"] = "voice" in await page.js("location.hash + ' ' + location.pathname")
    # A direct address opens the section, and a reload keeps the place; Back goes to the chat when there was nothing before.
    await open_(env, theme, hash="&view=settings&section=skills")
    await page.until("document.querySelector('.settings')?.dataset.section === 'skills'", "the direct link")
    results[f"{theme}: a direct link opens its section with the menu in the sidebar"] = await page.js("document.querySelector('.settings-nav-item.active').textContent.trim() === 'Skills' && !!document.querySelector('.sb-back')")
    await page.js("document.querySelector('.sb-back').click()")
    await page.until("!document.querySelector('.sb-back')", "Back from a link")
    results[f"{theme}: Back from a direct link opens the chat"] = await page.js("!!document.querySelector('.sb-list') && !document.querySelector('.settings')")
    # A collapsed sidebar is opened to the menu while Settings is shown.
    await open_(env, theme, hash="&view=chat", init="try { localStorage.setItem('kagent.sidebar', JSON.stringify({view:'projects',collapsed:true,closed:[]})); } catch (e) {}")
    await page.js("[...document.querySelectorAll('.sb-nav-item')].find(b => b.getAttribute('aria-label') === 'Settings').click()")
    await page.until("!!document.querySelector('.sb-back')", "the menu in a collapsed sidebar")
    results[f"{theme}: a collapsed sidebar shows the menu while Settings are open"] = await page.js("!document.querySelector('aside#sidebar').classList.contains('rail') && !!document.querySelector('aside#sidebar nav.settings-nav')")
    # The narrow window: the rail stays, the drawer carries the menu and Back, the page has its select.
    await env.size(360, 640)
    await open_(env, theme, hash="&view=settings&section=models")
    await page.until("!!document.querySelector('.settings-jump')", "the select")
    await page.js("document.querySelector('#sidebar-toggle').click()")
    await page.until("!!document.querySelector('#sidebar-drawer .sb-back')", "the drawer with Back")
    results[f"{theme}: 360 px: the drawer shows the menu with Back"] = await page.js("!!document.querySelector('#sidebar-drawer nav.settings-nav .settings-nav-item')")
    await page.js("document.querySelector('#sidebar-drawer .settings-nav-item:not(.active)').click()")
    await asyncio.sleep(0.3)
    await page.js("document.querySelector('#sidebar-drawer .sb-back').click()")
    await page.until("!document.querySelector('.settings')", "Back from the drawer")
    results[f"{theme}: 360 px: Back in the drawer leaves Settings"] = await page.js("!!document.querySelector('.sb-list, aside#sidebar.rail') && !document.querySelector('.settings')")
    from settings_menu_web import search_menu, tree_menu
    await tree_menu(env, results, theme, open_, SECTIONS)
    await search_menu(env, results, theme, open_)


async def swap_layout(env, results, theme):
    """The places of the menu: inside the sidebar, and in a narrow window the rail with the page's own select."""
    page = env.page
    await env.size(1200, 820)
    await open_(env, theme, hash="&view=settings&section=models")
    await page.until("!!document.querySelector('.sb-back')", "the menu in the sidebar")
    results[f"{theme}: the menu is inside the sidebar's width"] = await page.js("(() => { const a = document.querySelector('aside#sidebar').getBoundingClientRect(), n = document.querySelector('nav.settings-nav').getBoundingClientRect(); return n.left >= a.left && n.right <= a.right + 1 && a.width <= 260; })()")
    await env.size(360, 640)
    await page.until("!!document.querySelector('.settings-jump') && document.querySelector('aside#sidebar').classList.contains('rail')", "the narrow window")
    await page.settle(0.3)
    results[f"{theme}: 360 px: the rail stays and the page has its section select"] = await page.js("document.querySelector('aside#sidebar').classList.contains('rail') && getComputedStyle(document.querySelector('.settings-jump')).display !== 'none'")


async def warnings(env, results, theme):
    page = env.page
    for w, h in ((360, 640), (500, 400), (800, 300)):
        t = f"{w}x{h} {theme}"
        for name, count in (("one", 1), ("three", 3)):
            await env.size(w, h)
            await open_(env, theme, hash="&view=chat", sessions={"s1": {}})
            await env.size(w, h)
            for i in range(count):
                await page.js(f"window.__emit({json.dumps({'type': 'notice', 'level': 'error', 'kind': 'error', 'text': LONG, 'key': f'k{i}'})})")
            await page.settle(0.4)
            reach = {k: await page.js(f"({REACH})({json.dumps(sel)})") for k, sel in (("toggle", "#sidebar-toggle"), ("new session", ".sb-top button"))}
            reach["a toast's close"] = await page.js(f"({REACH})('.toast-close')")
            ok = all(v == "ok" for v in reach.values())
            if not ok:
                print("  ", t, name, reach)
                await page.shot(f"warn-{name}-{w}x{h}-{theme}")
            results[f"{t}: {name} long warning(s): the sidebar's toggle and New session and the toast's close stay reachable"] = ok
            box = await page.js("(() => { const r = document.querySelector('.toasts').getBoundingClientRect(); return [r.height, innerHeight, r.left]; })()")
            results[f"{t}: {name} long warning(s): the stack is at most 45 % of the window high and leaves the rail free"] = box[0] <= box[1] * 0.45 + 2 and (box[2] >= 48 or w >= 900)
            results[f"{t}: {name} long warning(s): the page does not scroll sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth + 1")


async def bars(env, results, theme):
    """The amber bars in the flow: a very long text is bounded and scrolls inside itself."""
    page = env.page
    for w, h in ((360, 640), (500, 400), (800, 300)):
        await env.size(w, h)
        await open_(env, theme, hash="&view=settings&section=mcp")
        await env.size(w, h)
        await page.until("!!document.querySelector('.mcp-warning')", "the MCP warning")
        await page.js(f"document.querySelector('.mcp-warning').textContent = {json.dumps(LONG * 6)}")
        await page.settle(0.2)
        r = await page.js("(() => { const e = document.querySelector('.mcp-warning'); return [e.getBoundingClientRect().height, innerHeight, e.scrollHeight > e.clientHeight, document.documentElement.scrollWidth - innerWidth]; })()")
        results[f"{w}x{h} {theme}: a long warning bar in a settings page is at most 30 % of the window and scrolls inside itself"] = r[0] <= r[1] * 0.3 + 2 and r[2] and r[3] <= 1
        scroll = await page.js("(() => { const b = document.querySelector('.settings-detail .ui-section-scroll'); return b.clientHeight; })()")
        results[f"{w}x{h} {theme}: the page body keeps room next to a long warning ({scroll}px)"] = scroll >= min(120, h * 0.25)


async def close_layout(env, results, theme):
    """The place of the close button."""
    page = env.page
    await env.size(1200, 820)
    await open_(env, theme, query="?app", hash="&view=chat")
    await page.until("!!document.querySelector('.winbar-close')", "the close button")
    results[f"{theme}: ?app: the close button is at the top right of the page"] = await page.js("(() => { const b = document.querySelector('.winbar-close'); if (!b) return false; const r = b.getBoundingClientRect(); return r.right > innerWidth - 40 && r.top < 40; })()")
    results[f"{theme}: ?app: the button is reachable (nothing covers it)"] = await page.js(f"({REACH})('.winbar-close')") == "ok"


async def close_button(env, results, theme):
    page = env.page
    await env.size(1200, 820)
    await open_(env, theme, query="?app", hash="&view=chat")
    try:
        await page.until("!!document.querySelector('.winbar-close')", "the close button")
    except RuntimeError as e:
        print("  ", e)
    results[f"{theme}: ?app: the tooltip says what it does"] = await page.js("document.querySelector('.winbar-close').title === 'Close the window; KAgent keeps running in the tray'")
    lib.CALLS.clear()
    await page.click(".winbar-close")
    await asyncio.sleep(0.3)
    results[f"{theme}: ?app: it posts mode hidden to /api/ui/window, the call Hide to tray makes"] = 'POST /api/ui/window {"mode": "hidden"}' in calls()
    await open_(env, theme, hash="&view=chat")
    results[f"{theme}: a plain browser tab has no close button"] = await page.js("!document.querySelector('.winbar, .winbar-close')")
    await env.size(340, 460)
    await open_(env, theme, query="?app&compact", hash="")
    results[f"{theme}: the widget has no close button"] = await page.js("!document.querySelector('.winbar-close')")


def window_calls(method, path, body):
    if path in ("/api/ui/window", "/api/ui/frame", "/api/ui/ready") and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body)}")
        return 200, {"ok": True}
    return None


lib.ROUTES.append(window_calls)


def footprint_calls(method, path, body):
    # Records a save of the footprint card and lets the mock answer it as it does every other PUT.
    if path == "/api/settings" and method == "PUT" and "footprint" in (body or {}):
        lib.CALLS.append(f"PUT footprint {json.dumps(body['footprint'])}")
    return None


lib.ROUTES.append(footprint_calls)

SET_NUM = """((label, value) => { const i = document.querySelector(`input[aria-label="${label}"]`); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, value); i.dispatchEvent(new Event('input', {bubbles: true})); })"""


async def footprint_card(env, results, theme):
    """The card of ui-settings.md 14b: the same ranges as the daemon, Save off while one is wrong, one patch with the changed keys."""
    page = env.page
    await env.size(360, 640)
    await open_(env, theme, hash="&view=settings&section=desktop")
    await page.until("!!document.querySelector('input[aria-label=\"Logs may take (MB)\"]')", "the footprint card")
    save = "[...document.querySelectorAll('.ui-card')].find(c => c.querySelector('h3')?.textContent === 'Footprint and window').querySelector('button.primary')"
    results[f"{theme}: footprint card: Save is off until something changes"] = await page.js(f"{save}.disabled")
    await page.js(f"{SET_NUM}('Logs may take (MB)', '4')")
    await page.settle(0.2)
    results[f"{theme}: footprint card: a value out of range keeps Save off and says why"] = await page.js(f"{save}.disabled && document.body.innerText.includes('must be between 5 and 2000')")
    value = "80"
    await page.js(f"{SET_NUM}('Logs may take (MB)', '{value}')")
    await page.settle(0.2)
    results[f"{theme}: footprint card: a valid value turns Save on"] = await page.js(f"!{save}.disabled")
    lib.CALLS.clear()
    await page.js(f"{save}.click()")
    await page.settle(0.5)
    results[f"{theme}: footprint card: Save sends the changed key only"] = f'PUT footprint {{"logsMaxMb": {value}}}' in lib.CALLS
    lib.CALLS.clear()
    await page.js("document.querySelector('input[aria-label=\"Keep a hidden window warm\"]').click()")
    await page.settle(0.5)
    results[f"{theme}: footprint card: a switch saves at once"] = 'PUT footprint {"windowKeepWarm": true}' in lib.CALLS


HOST = {"setting": "browser", "installed": False, "using": "browser", "fellBack": False, "notKnown": "Not known yet: how it looks on your screen.",
        "build": "cargo build --release --manifest-path window/Cargo.toml && scripts/desktop-integrate.sh"}


def host_calls(method, path, body):
    if path == "/api/ui/window-host" and method == "GET":
        return 200, dict(HOST)
    if path == "/api/ui/window-host/apply" and method == "POST":
        lib.CALLS.append("POST /api/ui/window-host/apply")
        return 200, {"ok": True, "reopened": True, "status": dict(HOST)}
    return None


lib.ROUTES.append(host_calls)


async def window_card(env, results, theme):
    """shell.md 10.14: the choice, the sentence and the exact command when the program is not installed, what is not known, Switch now."""
    page = env.page
    await env.size(900, 700)
    await open_(env, theme, hash="&view=settings&section=desktop")
    await page.until("!!document.querySelector('[data-testid=window-not-installed]')", "the window card")
    card = "[...document.querySelectorAll('.ui-card')].find(c => c.querySelector('h3')?.textContent === 'Window')"
    trigger = f"{card}.querySelector('button.dd-trigger')"
    results[f"{theme}: window card: the choice shown is the default, Brave"] = await page.js(f"{trigger}.textContent.trim() === 'Brave (as today)'")
    await dd_open(page, 'button[aria-label="Window host"]')
    await page.until("document.querySelectorAll('.dd-list [role=option]').length === 2", "the two choices")
    results[f"{theme}: window card: the choices are Brave (as today) and KAgent's own window"] = await page.js("[...document.querySelectorAll('.dd-list [role=option]')].map(o => o.textContent.trim()).join('|') === \"Brave (as today)|KAgent's own window\"")
    await page.js("[...document.querySelectorAll('.dd-list [role=option]')].find(o => o.dataset.value === 'browser').click()")
    await page.until("!document.querySelector('.dd-list')", "the list closed")
    results[f"{theme}: window card: not installed says so with the exact command"] = await page.js(f"(t => t.includes('is not installed') && t.includes('{HOST['build']}'))({card}.querySelector('[data-testid=window-not-installed]').textContent)")
    results[f"{theme}: window card: says what is not known yet"] = await page.js(f"{card}.textContent.includes('Not known yet')")
    results[f"{theme}: window card: no way-back warning while it is not in force"] = await page.js("!document.querySelector('[data-testid=window-fell-back]')")
    lib.CALLS.clear()
    await dd_set(page, 'button[aria-label="Window host"]', "tauri")
    await page.settle(0.5)
    results[f"{theme}: window card: choosing KAgent's own window saves windowHost"] = 'PUT footprint {"windowHost": "tauri"}' in lib.CALLS
    lib.CALLS.clear()
    await page.js(f"[...{card}.querySelectorAll('button')].find(b => b.textContent === 'Switch now').click()")
    await page.settle(0.5)
    results[f"{theme}: window card: Switch now asks the daemon and says what happened"] = "POST /api/ui/window-host/apply" in lib.CALLS and await page.js(f"{card}.textContent.includes('opened again')")
    HOST["fellBack"] = True
    await open_(env, theme, hash="&view=settings&section=desktop")
    await page.until("!!document.querySelector('[data-testid=window-fell-back]')", "the way-back warning")
    results[f"{theme}: window card: opened again, the choice shown is the saved one"] = await page.js(f"{trigger}.textContent.trim() === \"KAgent's own window\"")
    results[f"{theme}: window card: the way back is said, and the choice is kept"] = await page.js("document.querySelector('[data-testid=window-fell-back]').textContent.includes('stopped twice')")
    HOST["fellBack"] = False


async def crash_stays(env, results, theme):
    """A settings page that crashes (an answer with a field missing) leaves the others working: the error goes when another page is opened."""
    page = env.page
    await env.size(1200, 820)
    folder = "/home/me/code/broken"
    await open_(env, theme, hash="&view=settings&section=general", projects=[{"name": "broken", "path": folder}], rule_views={folder: {"folder": folder, "rule": None, "providers": []}})
    seen = len(page.errors)
    await page.js("history.pushState(null, '', '/settings/project-rules'); window.dispatchEvent(new PopStateEvent('popstate'))")
    await page.until("!!document.querySelector('.card.crash')", "the crash card")
    await goto(page, "general")
    results[f"{theme}: a crashed settings page does not break the next one"] = await page.js("!document.querySelector('.card.crash')")
    del page.errors[seen:]  # the crash made on purpose


async def aligned(env, results, theme):
    """A card's title stands on the left edge of its content, and the magnifier of the search stands in its field."""
    page = env.page
    await env.size(1200, 820)
    await open_(env, theme, hash="&view=settings&section=general")
    await page.until("!!document.querySelector('.ui-card-head h3')", "a card title")
    results[f"{theme}: a card's title is in line with the card's content"] = await page.js("[...document.querySelectorAll('.ui-card')].filter(c => c.querySelector(':scope > .ui-card-head h3')).every(c => { const s = getComputedStyle(c); return Math.abs(c.querySelector('.ui-card-head h3').getBoundingClientRect().left - c.getBoundingClientRect().left - parseFloat(s.paddingLeft) - parseFloat(s.borderLeftWidth)) < 1; })")
    await open_(env, theme, hash="&view=chat")
    await page.until("!!document.querySelector('.sb-search input')", "the search field")
    results[f"{theme}: the magnifier is in the middle of the search field"] = await page.js("(() => { const m = (s) => { const r = document.querySelector(s).getBoundingClientRect(); return r.top + r.height / 2; }; return Math.abs(m('.sb-search svg') - m('.sb-search input')) <= 1; })()")


def switch_calls(method, path, body):
    if path == "/api/providers/anthropic" and method == "PUT":
        lib.CALLS.append(f"PUT {path} {json.dumps(body)}")
        return 200, {}
    return None


lib.ROUTES.append(switch_calls)


async def low_switch(env, results, theme):
    """One real click on the last switch of a provider with 45 models: the screen stays where it is."""
    page = env.page
    await env.size(1913, 1181)
    many = [lib.model("anthropic", "Anthropic", f"model-{i:02d}") for i in range(45)]
    await open_(env, theme, hash="&view=settings&section=models", models=many)
    await open_provider(page, "Anthropic")
    await page.until("document.querySelectorAll('.pv-model').length >= 45", "the 45 models")
    await asyncio.sleep(0.4)
    body = "document.querySelector('.settings-detail [data-scroll-root=page]')"
    last = "[...document.querySelectorAll('.pv-model .ui-toggle')].pop()"
    await page.js(f"(() => {{ const b = {body}; b.scrollTop += {last}.getBoundingClientRect().top - b.getBoundingClientRect().top - b.clientHeight / 2; }})()")
    head = f"{body}.previousElementSibling.getBoundingClientRect().top"
    before = await page.js(head)
    x, y = await page.js(f"(() => {{ const r = {last}.querySelector('.ui-toggle-track').getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; }})()")
    lib.CALLS.clear()
    await page.mouse("mousePressed", x, y)
    await page.mouse("mouseReleased", x, y)
    await asyncio.sleep(0.5)
    await page.shot(f"low-switch-{theme}")
    results[f"{theme}: the click on the low switch reached it"] = any(c.startswith("PUT /api/providers/anthropic") for c in lib.CALLS)
    results[f"{theme}: a click on a low switch leaves the screen where it was (main.scrollTop 0)"] = await page.js("document.querySelector('main').scrollTop") == 0
    results[f"{theme}: a click on a low switch leaves the page header where it was"] = await page.js(head) == before


async def main():
    results = {}
    only = [p for p in os.environ.get("KAGENT_LAYOUT_PARTS", "").split(",") if p]
    async with Env("kagent-slayout", SHOTS, settle=True) as env:
        # What does not depend on the theme or the size runs once, dark (factory.md section 11.6); what measures a place or a size runs in both.
        # (`sweep` opens the pages in the dark theme and measures each in both, lib.by_theme.)
        once, layout = (swap, close_button, footprint_card, window_card, crash_stays, sweep), (swap_layout, close_layout, warnings, bars, aligned, low_switch)
        for theme in ("dark", "light"):
            for part in (once + layout if theme == "dark" else layout):
                # KAGENT_LAYOUT_PARTS=warnings,bars runs some parts only (to show a check fails on an older build).
                if only and part.__name__ not in only:
                    continue
                await part(env, results, theme)
        # The browser's own error page (after a closed kept-alive connection) refuses localStorage: not the app's error.
        errors = [e for e in env.page.errors if not (RETRIES["n"] and "Access is denied for this document" in e)]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    code = report(results)
    if code == 0:
        clear_shots()
    return code


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
