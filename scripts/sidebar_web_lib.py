"""Shared data, selectors and page helpers of the sidebar suites (moved from test-sidebar-web.py).
The helpers that were closures of main() over `page` and `init` are made by helpers(page, init): the bodies are as they were."""
import asyncio, json
from datetime import datetime, timedelta, timezone
import picker_web_lib as lib
from picker_web_lib import FAKE_LIVE, daemon, reset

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
KIND = "(c => c.id === 'sidebar-toggle' ? 'toggle' : c.classList.contains('nav-buttons') ? 'nav' : c.classList.contains('voice-chip') ? 'voice' : c.textContent.trim())"
BAR = f"[...document.querySelector('aside#sidebar .sb-bar').children].map({KIND})"
STATUS = f"[...document.querySelector('aside#sidebar .sb-status').children].map({KIND})"
DESCRIBE = "(() => { const a = document.activeElement; return a.id === 'sidebar-toggle' ? 'toggle' : a.closest('.voice-chip') ? 'voice:' + (a.textContent.trim() || a.getAttribute('aria-label')) : a.classList.contains('sb-new') ? 'new' : a.textContent.trim() || a.getAttribute('aria-label'); })()"
NO_TITLE_BAR = "!document.querySelector('.app > header, header.app-titlebar, .win-controls, .resize-grip, .rz')"


def window_calls(method, path, body):
    """The window routes of the daemon, recorded (the stand-in has none of its own)."""
    if path in ("/api/ui/window", "/api/ui/frame", "/api/ui/ready") and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body)}")
        return 200, {"ok": True}
    return None


lib.ROUTES.append(window_calls)

VIEWS = ["Voice", "Tasks", "Tickets", "Time", "Runs", "Flows", "Alerts", "Changes", "Security", "Network", "System", "Settings"]
HEADINGS = "[...document.querySelectorAll('.sb-list .sb-section .sb-section-name')].map(e => e.textContent)"
LABELS = "[...document.querySelectorAll('.sb-list .sb-head')].map(h => h.querySelector('.sb-section-name').textContent)"
ROWS = "[...document.querySelectorAll('.sb-list .sb-item .sb-title')].map(e => e.textContent)"
ACTIVE = "document.activeElement"
row = lambda title: f"[...document.querySelectorAll('.sb-item')].find(r => r.querySelector('.sb-title').textContent === {json.dumps(title)})"
section_of = lambda title: f"(() => {{ const r = {row(title)}; let n = r; while (n && !n.classList.contains('sb-group')) n = n.parentElement; return n ? n.querySelector('.sb-section-name').textContent : null; }})()"


def helpers(page, init):
    """open_page, menu_items, open_menu, pick and type_text, bound to the page and to the dict that keeps the init script."""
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
    return open_page, menu_items, open_menu, pick, type_text
