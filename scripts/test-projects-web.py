#!/usr/bin/env python3
"""Projects Part 2: the Projects view of the side menu (sidebar.md section 12.1) in headless Chrome against a mocked API.

Added projects (also one with no session), Other folders, This machine, Archived; the row's marks, New session here, its menu
(Tickets, Open in editor, Hide), "Show n more" and Hide with its PATCH. Dark and light at 1200x820. Screenshots go to
/tmp/kagent-projects-shots/. Run from the repo root after `cargo build` and `npm run build` in web/."""
import tempfile
import asyncio, json, sys
from datetime import datetime, timedelta, timezone
import picker_web_lib as lib
from picker_web_lib import FAKE_LIVE, Env, calls, report, reset

NOW = datetime.now(timezone.utc)
ago = lambda **kw: (NOW - timedelta(**kw)).strftime("%Y-%m-%dT%H:%M:%SZ")
KA, OT, EX, EMPTY, HID = "/home/me/code/KAgent", "/home/me/code/other", "/home/me/code/extra", "/home/me/code/empty", "/home/me/code/hid"
SESSIONS = {
    "s1": {"title": "Free the disk", "updatedAt": ago(minutes=1), "project": KA},
    "s2": {"title": "Unit tests for the loop", "updatedAt": ago(minutes=2), "project": KA, "agents": 1},
    "s3": {"title": "Fix the Wi-Fi driver", "updatedAt": ago(minutes=3), "project": KA, "pinned": True},
    "s4": {"title": "Why is the fan loud", "updatedAt": ago(days=2)},
    "s5": {"title": "Docs pass", "updatedAt": ago(days=3), "project": OT},
    "s6": {"title": "Extra chat", "updatedAt": ago(days=4), "project": EX},
    "s7": {"title": "Hidden project chat", "updatedAt": ago(days=5), "project": HID},
    "s8": {"title": "Old archived", "updatedAt": ago(days=6), "project": KA, "archived": True},
}
for i in range(9, 15):
    SESSIONS[f"s{i}"] = {"title": f"KAgent work {i}", "updatedAt": ago(minutes=10 + i), "project": KA}
entry = lambda path, name, added, hidden=False: {"path": path, "name": name, "addedAt": added, "hidden": hidden, "coderProfile": "", "note": ""}
ADDED = lambda: [entry(KA, "KAgent", ago(days=30)), entry(OT, "other", ago(days=30)), entry(EMPTY, "Empty", ago(days=1)), entry(HID, "Secret", ago(days=30), True)]
QUESTION = {"requestId": "q1", "sessionId": "s1", "tool": "ask_owner", "kind": "question", "input": {}, "summary": "which one?", "reason": "", "risk": "low", "privileged": False, "canRemember": False}
CFG = lambda: dict(sessions=json.loads(json.dumps(SESSIONS)), dirs=[KA, OT, EX, EMPTY, HID], running=["s2"], approvals=[QUESTION], added=ADDED(),
                   projects=[{"path": KA, "name": "KAgent", "agentsMd": True}, {"path": OT, "name": "other", "agentsMd": False}, {"path": EMPTY, "name": "Empty", "agentsMd": False}])

LABELS = "[...document.querySelectorAll('.sb-list .sb-head .sb-section-name')].map(e => e.textContent)"
ROWS = "[...document.querySelectorAll('.sb-list .sb-item .sb-title')].map(e => e.textContent)"
group = lambda name: f"[...document.querySelectorAll('.sb-group')].find(g => g.querySelector('.sb-head .sb-section-name') && g.querySelector('.sb-head .sb-section-name').textContent === {json.dumps(name)})"


async def main():
    results = {}
    async with Env("kagent-projects", tempfile.gettempdir() + "/kagent-projects-shots") as env:
        page = env.page
        init = {"id": None, "n": 0}

        async def open_page(theme):
            reset(**CFG())
            await page.send("Page.navigate", url="about:blank")
            if init["id"]:
                await page.send("Page.removeScriptToEvaluateOnNewDocument", identifier=init["id"])
            init["n"] += 1
            added = await page.send("Page.addScriptToEvaluateOnNewDocument", source=f"try {{ if (sessionStorage.getItem('pj') !== '{init['n']}') {{ sessionStorage.setItem('pj', '{init['n']}'); localStorage.setItem('kagent.theme','{theme}'); localStorage.removeItem('kagent.sidebar'); }} }} catch (e) {{}} {FAKE_LIVE}")
            init["id"] = added["identifier"]
            await page.send("Page.navigate", url=f"http://127.0.0.1:{lib.PORT}/#ticket=abc123")
            await page.until("!!document.querySelector('.sb-list') && !document.body.innerText.includes('No token')", f"the page ({theme})")
            await page.until(f"{LABELS}.includes('Empty')", "the added projects")

        async def menu_items():
            return await page.js("[...document.querySelectorAll('.menu [role=menuitem]')].map(e => e.textContent.trim())")

        async def open_project_menu(name):
            await page.js(f"{group(name)}.querySelector('.sb-project-more').click()")
            await page.until("!!document.querySelector('.menu')", f"the menu of {name}")

        async def pick(label):
            await page.js(f"[...document.querySelectorAll('.menu [role=menuitem]')].find(e => e.textContent.trim() === {json.dumps(label)}).click()")
            await asyncio.sleep(0.3)

        await env.size(1200, 820)
        for theme in ("dark", "light"):
            t = f"{theme}"
            await open_page(theme)
            await page.shot(f"projects-{theme}")
            results[f"{t}: the order is Pinned, the added projects by newest activity (also one with no session), Other folders, This machine, Archived"] = await page.js(LABELS) == ["Pinned", "KAgent", "Empty", "other", "extra", "hid", "This machine", "Archived"]
            results[f"{t}: a project with no session is a row with a count of 0"] = await page.js(f"{group('Empty')}.querySelector('.sb-section-count').textContent === '(0)' && {group('Empty')}.querySelectorAll('.sb-item').length === 0")
            results[f"{t}: a hidden project is not listed, and its sessions are under Other folders"] = await page.js(f"!{LABELS}.includes('Secret')") and await page.js(f"{group('hid')}.querySelector('.sb-title').textContent === 'Hidden project chat'")
            results[f"{t}: the label Other folders stands above the first folder that is not added, once"] = await page.js("[...document.querySelectorAll('.sb-other')].map(e => e.textContent).join() === 'Other folders'") and await page.js(f"{group('extra')}.firstElementChild.classList.contains('sb-other')")
            results[f"{t}: the count is the open sessions of the project (pinned and archived ones are not in it)"] = await page.js(f"{group('KAgent')}.querySelector('.sb-section-count').textContent === '(8)'")
            results[f"{t}: a project with a running session shows the running mark and one with a question shows the question mark"] = await page.js(f"!!{group('KAgent')}.querySelector('.sb-head .sb-run') && !!{group('KAgent')}.querySelector('.sb-head .sb-ask[aria-label=\"waiting for you\"]') && !{group('other')}.querySelector('.sb-head .sb-run') && !{group('other')}.querySelector('.sb-head .sb-ask')")
            results[f"{t}: the first 5 sessions of a project show, newest first, then Show 3 more"] = await page.js(f"[...{group('KAgent')}.querySelectorAll('.sb-title')].map(e => e.textContent).join('|')") == "Free the disk|Unit tests for the loop|KAgent work 9|KAgent work 10|KAgent work 11" and await page.js(f"{group('KAgent')}.querySelector('.sb-more-rows').textContent") == "Show 3 more"
            results[f"{t}: other folders and the machine show every session (no cut)"] = await page.js(f"{group('extra')}.querySelector('.sb-more-rows')") is None
            await page.js(f"{group('KAgent')}.querySelector('.sb-more-rows').click()")
            results[f"{t}: Show 3 more reveals the rest, Show fewer folds them again"] = await page.js(f"{group('KAgent')}.querySelectorAll('.sb-item').length") == 8 and await page.js(f"{group('KAgent')}.querySelector('.sb-more-rows').textContent") == "Show fewer"
            await page.js(f"{group('KAgent')}.querySelector('.sb-more-rows').click()")
            results[f"{t}: Show fewer is back to 5 rows"] = await page.js(f"{group('KAgent')}.querySelectorAll('.sb-item').length") == 5
            # New session here
            await page.js(f"{group('Empty')}.querySelector('.sb-add[aria-label=\"New session here\"]').click()")
            await asyncio.sleep(0.5)
            posts = [c for c in calls() if c.startswith("POST /api/sessions ")]
            results[f"{t}: New session here starts a session whose project is that folder"] = len(posts) == 1 and json.loads(posts[0].split(" ", 2)[2]).get("project") == EMPTY
            await page.until(f"{LABELS}.includes('Empty')", "the list again")
            results[f"{t}: the new session is listed under the project"] = await page.js(f"{group('Empty')}.querySelector('.sb-section-count').textContent") == "(1)"
            # the menu
            await open_project_menu("KAgent")
            results[f"{t}: the project menu has Tickets, Open in editor and Hide only (no Memory, no Project settings)"] = await menu_items() == ["Tickets", "Open in editor", "Hide"]
            await page.shot(f"menu-{theme}")
            await pick("Open in editor")
            results[f"{t}: Open in editor opens the folder through the open_in_editor tool"] = any(c.startswith("POST /api/ui/tools/open_in_editor/call") and json.loads(c.split(" ", 2)[2]) == {"input": {"path": KA}} for c in calls())
            await open_project_menu("KAgent")
            await pick("Tickets")
            await page.until("location.pathname.startsWith('/tickets')", "the Tickets view")
            await asyncio.sleep(0.5)
            results[f"{t}: Tickets opens the Tickets view with that project selected"] = await page.js("(() => { const s = document.querySelector('[aria-label=\"Project\"]'); return !!s && (s.value === %s || s.textContent.includes('KAgent')); })()" % json.dumps(KA))
            await page.shot(f"tickets-{theme}")
            # Hide
            await open_project_menu("Empty")
            await pick("Hide")
            await page.until(f"!{LABELS}.includes('Empty')", "the row gone")
            patches = [c for c in calls() if c.startswith("PATCH /api/projects/")]
            results[f"{t}: Hide sends the PATCH and the project leaves the list"] = patches == ['PATCH /api/projects/Empty {"hidden": true}']
            results[f"{t}: the hidden project's session goes to Other folders (nothing vanishes)"] = await page.js(f"{group('empty')}.querySelector('.sb-title').textContent.length > 0")
        await page.send("Page.navigate", url="about:blank")
        # The mock has no `GET /api/sessions/:id/context` (the same stub gap as the sidebar suite): that 404 is the only error left out.
        errors = [e for e in page.errors if not ("404 (Not Found)" in e and e.endswith("/context"))]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
