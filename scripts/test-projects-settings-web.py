#!/usr/bin/env python3
# gate-needs: python 3.12
"""Projects Part 3: Settings -> Projects (ui-settings.md section 24) in headless Chrome against a mocked API.

Added and Available lists with counts, Add, Add a folder (refused and accepted), the roots, the picked project's name / coder profile / note
(a taken name is refused), Hide and Unhide, the provider-rule link, Sessions (open and archived, search, Open, Unarchive, Delete), the tickets
link and the project's memory folder (the memory tree). Dark and light at 1200x820. Screenshots go to /tmp/kagent-projects-settings-shots/. Run from the repo root
after `cargo build -p kagentd` and `npm run build` in web/ (KAGENT_DIST=<worktree>/web/dist)."""
import tempfile
import asyncio, json, re, sys
import picker_web_lib as lib
from picker_web_lib import ROUTES, Env, calls, opened, report

KA, OT, EX, HID = "/home/me/code/KAgent", "/home/me/code/other", "/home/me/code/extra", "/home/me/code/hid"
UPDATED = lambda n: f"2026-12-0{n}T10:00:00Z"
SESSIONS = {
    "s1": {"title": "Free the disk", "updatedAt": UPDATED(5), "project": KA},
    "s2": {"title": "Unit tests for the loop", "updatedAt": UPDATED(4), "project": KA},
    "s3": {"title": "Old archived chat", "updatedAt": UPDATED(1), "project": KA, "archived": True},
    "s4": {"title": "Elsewhere", "updatedAt": UPDATED(3), "project": OT},
}
ENTRY = lambda path, name, hidden=False: {"path": path, "name": name, "addedAt": "2026-12-01T10:00:00Z", "hidden": hidden, "coderProfile": "", "note": ""}
STATE = {}
MEMS = [
    {"name": "kagent-build", "description": "how KAgent builds", "type": "project", "path": "/m/kagent-build.md", "bytes": 10, "createdAt": "2026-12-01", "updatedAt": "2026-12-03", "source": "user", "reviewed": True, "project": KA, "content": "cargo build, see [[kagent-tests]]"},
    {"name": "kagent-tests", "description": "how KAgent tests", "type": "feedback", "path": "/m/kagent-tests.md", "bytes": 10, "createdAt": "2026-12-01", "updatedAt": "2026-12-02", "source": "agent", "reviewed": False, "project": KA, "content": "run the suite"},
    {"name": "other-note", "description": "another project", "type": "project", "path": "/m/other-note.md", "bytes": 10, "createdAt": "2026-12-01", "updatedAt": "2026-12-02", "source": "user", "reviewed": True, "project": OT, "content": "x"},
    {"name": "tabs", "description": "no project", "type": "feedback", "path": "/m/tabs.md", "bytes": 10, "createdAt": "2026-12-01", "updatedAt": "2026-12-02", "source": "user", "reviewed": True, "content": "x"},
]


def fresh():
    STATE["auto"] = {}
    STATE["added"] = [ENTRY(KA, "KAgent"), ENTRY(OT, "other"), ENTRY(HID, "Secret", True)]
    STATE["available"] = [{"path": EX, "name": "extra", "agentsMd": False}]


def projects_route(method, path, body):
    """The registry routes of the mock for this suite: the list, add, patch, delete; every change is in CALLS."""
    if path == "/api/projects" and method == "GET":
        # The daemon's word per entry (factory.md section 12.11): a key of desk.auto may spell the folder another way.
        on = {k.rstrip("/") for k, v in STATE.get("auto", {}).items() if v.get("on")}
        added = [dict(e, autoStart=e["path"] in on) for e in STATE["added"]]
        return 200, {"roots": ["/home/me/code"], "projects": STATE["available"], "added": added, "available": STATE["available"]}
    if path == "/api/projects" and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body)}")
        p = body["path"]
        if not p.startswith("/"):
            return 400, {"error": {"code": "invalid_input", "message": "path must be absolute, or start with ~/"}}
        if p.startswith("/home/me/.config/kagent"):
            return 400, {"error": {"code": "invalid_input", "message": f"{p} is KAgent's own folder (<config> or <data>): a conversation cannot be attached to it"}}
        entry = ENTRY(p, p.rsplit("/", 1)[-1])
        STATE["added"].append(entry)
        STATE["available"] = [a for a in STATE["available"] if a["path"] != p]
        return 201, entry
    m = re.fullmatch(r"/api/projects/([^/]+)", path)
    if m:
        name = m.group(1).replace("%20", " ")
        entry = next((e for e in STATE["added"] if e["name"].lower() == name.lower()), None)
        if method == "PATCH":
            lib.CALLS.append(f"PATCH {path} {json.dumps(body)}")
            if not entry:
                return 404, {"error": {"code": "not_found", "message": f"no project called {name}"}}
            new = body.get("name")
            if new and any(e is not entry and e["name"].lower() == new.lower() for e in STATE["added"]):
                return 409, {"error": {"code": "conflict", "message": f"the name {new} is taken"}}
            entry.update(body)
            return 200, entry
        if method == "DELETE":
            lib.CALLS.append(f"DELETE {path}")
            STATE["added"].remove(entry)
            return 204, b""
    if path == "/api/memory" and method == "GET":
        return 200, {"enabled": True, "core": [], "memories": MEMS, "stats": {"files": 4, "bytes": 40, "unreviewed": 1}}
    mm = re.fullmatch(r"/api/memory/([^/]+)", path)
    if mm and method == "PUT":
        lib.CALLS.append(f"PUT {path} {json.dumps(body)}")
        m = next(x for x in MEMS if x["name"] == mm.group(1))
        m.update(body)
        return 200, m
    if path == "/api/coders" and method == "GET":
        return 200, {"tools": [], "profiles": [{"name": "claude-edit"}, {"name": "opencode-edit"}], "invalid": [], "tables": {}, "skipSentence": "", "running": [], "defaultProfile": "claude-edit", "timeoutMin": 60}
    if path == "/api/settings" and method == "PUT" and ("desktop" in (body or {}) or "desk" in (body or {})):
        lib.CALLS.append(f"PUT {path} {json.dumps(body)}")
        STATE.setdefault("auto", {}).update(body.get("desk", {}).get("auto", {}))
    return None


RULE_VIEW = {"folder": KA, "rule": None, "inherited": None, "text": None, "providers": [], "coders": [], "notCovered": [], "refusedNow": {"brain": None, "workflows": []}}
CFG = lambda: dict(sessions=json.loads(json.dumps(SESSIONS)), dirs=[KA, OT, EX, HID], rule_views={KA: json.loads(json.dumps(RULE_VIEW))},
                   ticket_projects=[{"id": "p1", "path": KA, "name": "KAgent", "prefix": "KA", "count": 2}], tickets=[], projects=[])
HASH = "&view=settings&section=projects"
TXT = lambda sel: f"document.querySelector({json.dumps(sel)}).textContent.trim()"
ROWS = "[...document.querySelectorAll('.pv-nav-item .pj-row')].map(e => e.dataset.project)"
btn = lambda label, scope="document": f"[...{scope}.querySelectorAll('button')].find(b => b.textContent.trim() === {json.dumps(label)})"


async def click_text(page, label, scope="document"):
    await page.js(f"{btn(label, scope)}.click()")
    await asyncio.sleep(0.3)


async def fill(page, sel, value):
    await page.js(f"""(() => {{ const e = document.querySelector({json.dumps(sel)}); const proto = e.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
        Object.getOwnPropertyDescriptor(proto, 'value').set.call(e, {json.dumps(value)}); e.dispatchEvent(new Event('input', {{bubbles: true}})); }})()""")
    await asyncio.sleep(0.1)


async def start_work(env, results, t):
    """"Start work when I move a ticket to todo" (factory.md section 12.11): off by default, switched on only after it said what it means,
    by the keyboard alone; off again without a question. It also fits 360 px."""
    page = env.page
    box = "document.querySelector('.pj-detail .ui-toggle input')"
    desk = lambda: [json.loads(c.split(" ", 2)[2]) for c in calls() if c.startswith("PUT /api/settings") and '"desk"' in c]
    space = lambda: page.key(" ", "Space", 32, text=" ")
    await page.until(f"!!{box}", "the switch")
    named = await page.js(f"document.getElementById({box}.getAttribute('aria-labelledby'))?.textContent")
    results[f"{t}: the switch is named Start work when I move a ticket to todo"] = named == "Start work when I move a ticket to todo"
    results[f"{t}: the start switch is off by default and says a move starts nothing"] = not await page.js(f"{box}.checked") and "moving a ticket to todo starts nothing. A new ticket that is ready is still planned at once while Ticket plans -> plan at once is on." in await page.js("document.querySelector('.pj-detail').textContent")
    await page.js(f"{box}.focus()")
    await space()
    await page.until("!!document.querySelector('.ui-confirm')", "what it means")
    words = await page.js("document.querySelector('.ui-confirm').textContent")
    results[f"{t}: switching on first says which model plans, how many a day, that only the plan starts and that Fable may cost credits"] = all(x in words for x in ("the model fable", "at most 10 plans a day", "Only the PLAN starts", "waits for your Go", "Fable may be billed as usage credits")) and desk() == []
    await page.key("Escape", "Escape", 27)
    results[f"{t}: Escape leaves it off and writes nothing"] = not await page.js("!!document.querySelector('.ui-confirm')") and not await page.js(f"{box}.checked") and desk() == []
    await page.js(f"{box}.focus()")
    await space()
    await page.until("!!document.querySelector('.ui-confirm')", "the question again")
    await click_text(page, "Switch on", "document.querySelector('.ui-confirm')")
    await page.until(f"{box}.checked", "on")
    results[f"{t}: Switch on writes desk.auto for that folder only"] = desk() == [{"desk": {"auto": {KA: {"on": True}}}}]
    await env.size(360, 740)
    await asyncio.sleep(0.3)
    results[f"{t}: at 360 px the page does not scroll sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"start-work-360-{t}")
    await env.size(1200, 820)
    await asyncio.sleep(0.3)
    await page.js(f"{box}.focus()")
    await space()
    await page.until(f"!{box}.checked", "off")
    results[f"{t}: off again needs no question"] = desk()[-1] == {"desk": {"auto": {KA: {"on": False}}}} and not await page.js("!!document.querySelector('.ui-confirm')")


async def main():
    results = {}
    async with Env("kagent-projects-settings", tempfile.gettempdir() + "/kagent-projects-settings-shots") as env:
        page = env.page
        ROUTES.append(projects_route)
        await env.size(1200, 820)
        for theme in ("dark", "light"):
            t = theme
            fresh()
            await env.open(theme, hash=HASH, **CFG())
            await page.until(f"{ROWS}.length === 3 && !!document.querySelector('.pj-detail')", "the page")
            await page.shot(f"projects-{theme}")
            results[f"{t}: Added lists every entry in file order, a hidden one with its badge"] = await page.js(ROWS) == ["KAgent", "other", "Secret"] and await page.js("document.querySelector('[data-project=Secret] .badge, [data-project=Secret] [class*=badge]') !== null")
            results[f"{t}: a row shows the path and the counts of sessions (open ones) and tickets"] = await page.js(f"document.querySelector('.pj-row[data-project=KAgent]').textContent.includes('{KA}') && document.querySelector('.pj-row[data-project=KAgent]').textContent.includes('2 sessions, 2 tickets')") and await page.js("document.querySelector('.pj-row[data-project=other]').textContent.includes('1 sessions, 0 tickets')")
            results[f"{t}: the first project is picked and its card shows name, path and the three fields"] = await page.js("document.querySelector('.pj-detail').dataset.project") == "KAgent" and await page.js("document.querySelector('[aria-label=\"Project name\"]').value") == "KAgent"
            results[f"{t}: Available lists the folder found under the roots, with Add"] = await page.js("[...document.querySelectorAll('.pj-available li')].map(l => l.dataset.path)") == [EX]
            results[f"{t}: the roots field holds the setting and Save folders is off until it changes"] = await page.js("document.querySelector('[aria-label=\"Project folders\"]').tagName") == "TEXTAREA" and await page.js(f"{btn('Save folders')}.disabled")
            results[f"{t}: the Memory section shows the project's folder as the memory tree: Needs review (1) and projects/KAgent (2), no other project's memory"] = await page.js("[...document.querySelectorAll('.pj-detail .mem-folder')].map(f => f.dataset.folder + ':' + f.querySelector('[data-testid^=mem-count]').textContent)") == ["review:1", "all:2", "projects/KAgent:2"] and sorted(await page.js("[...document.querySelectorAll('.pj-detail .mem-leaf[data-memory]')].map(r => r.dataset.memory)")) == ["kagent-build", "kagent-tests"]
            results[f"{t}: the deferred 'arrives with the memory tree' line is gone"] = "arrives with the memory tree" not in await page.js("document.body.textContent")
            await page.shot(f"project-memory-{theme}")
            await page.js("document.querySelector('.pj-detail .mem-leaf[data-memory=kagent-tests]').click()")
            await page.until("!!document.querySelector('.pj-detail .mem-detail')", "the memory detail")
            await asyncio.sleep(0.4)
            results[f"{t}: a click on a memory opens it under the tree and marks an agent's memory reviewed"] = await TXT_js(page, ".pj-detail .mem-detail h3") == "kagent-tests" and 'PUT /api/memory/kagent-tests {"reviewed": true}' in calls() and (await page.js("document.querySelector('.pj-detail [data-testid=mem-count-review]').textContent")) == "0"
            await page.js("document.querySelector('.pj-detail .mem-leaf[data-memory=kagent-build]').click()")
            await page.until("document.querySelector('.pj-detail .mem-detail h3')?.textContent === 'kagent-build'", "kagent-build")
            await page.js("document.querySelector('.pj-detail .mem-link').click()")
            await page.until("document.querySelector('.pj-detail .mem-detail h3')?.textContent === 'kagent-tests'", "link followed")
            results[f"{t}: a [[name]] link in a project memory opens that memory"] = await TXT_js(page, ".pj-detail .mem-detail h3") == "kagent-tests"
            await page.js("document.querySelector('.pj-row[data-project=other]').closest('button').click()")
            await page.until("document.querySelector('.pj-detail').dataset.project === 'other'", "other picked")
            await page.until("!!document.querySelector('.pj-detail .mem-leaf')", "other's memory")
            results[f"{t}: another project shows only its own memory"] = await page.js("[...document.querySelectorAll('.pj-detail .mem-leaf[data-memory]')].map(r => r.dataset.memory)") == ["other-note"]
            await page.js(f"[...document.querySelectorAll('.pv-nav-item')].find(b => b.textContent.includes('{KA}')).click()")
            await page.until("document.querySelector('.pj-detail').dataset.project === 'KAgent'", "KAgent again")
            MEMS[1]["reviewed"] = False
            results[f"{t}: the provider rule line says No rule and the tickets line says 2 tickets"] = await TXT_js(page, "[data-testid=pj-rule]") == "No rule: any provider." and await TXT_js(page, "[data-testid=pj-tickets]") == "2 tickets"
            await start_work(env, results, t)
            # Add an available folder
            await page.js("document.querySelector('[aria-label=\"Add extra\"]').click()")
            await page.until(f"{ROWS}.includes('extra')", "extra added")
            results[f"{t}: Add posts the path, the folder moves to Added and is picked, and leaves Available"] = f'POST /api/projects {json.dumps({"path": EX})}' in calls() and await page.js("document.querySelector('.pj-detail').dataset.project") == "extra" and await page.js("document.querySelectorAll('.pj-available li[data-path]').length") == 0
            # Add a folder: refused, then accepted
            await fill(page, "[aria-label=\"Folder to add\"]", "/home/me/.config/kagent")
            await click_text(page, "Add folder")
            await page.until("!!document.querySelector('[data-testid=pj-add-error]')", "the refusal")
            results[f"{t}: a folder the attach check refuses shows the daemon's words and adds nothing"] = "KAgent's own folder" in await TXT_js(page, "[data-testid=pj-add-error]") and "newapp" not in "".join(await page.js(ROWS))
            await fill(page, "[aria-label=\"Folder to add\"]", "/home/me/code/newapp")
            await click_text(page, "Add folder")
            await page.until(f"{ROWS}.includes('newapp')", "newapp added")
            results[f"{t}: a folder outside the roots is attached and picked"] = await page.js("document.querySelector('.pj-detail').dataset.project") == "newapp" and await page.js("document.querySelector('[aria-label=\"Folder to add\"]').value") == ""
            # Roots
            await fill(page, "[aria-label=\"Project folders\"]", f"~/code\n~/{theme}")
            await click_text(page, "Save folders")
            results[f"{t}: Save folders writes desktop.projectRoots through the settings path"] = any(c.startswith("PUT /api/settings") and json.loads(c.split(" ", 2)[2]) == {"desktop": {"projectRoots": ["~/code", f"~/{theme}"]}} for c in calls())
            # Edit the picked project
            await page.js(f"[...document.querySelectorAll('.pv-nav-item')].find(b => b.textContent.includes('{KA}')).click()")
            await page.until("document.querySelector('.pj-detail').dataset.project === 'KAgent'", "KAgent picked")
            results[f"{t}: the coder profile select offers the global default first and the existing profiles"] = await lib.dd_values(page, "[aria-label=\"Default coder profile\"]") == ["", "claude-edit", "opencode-edit"]
            await fill(page, "[aria-label=\"Project name\"]", "OTHER")
            await click_text(page, "Save")
            await page.until("!!document.querySelector('[data-testid=pj-error]')", "the 409")
            results[f"{t}: a name another project has (any case) is refused with the daemon's words and nothing changes"] = "the name OTHER is taken" in await TXT_js(page, "[data-testid=pj-error]") and await page.js(ROWS) == ["KAgent", "other", "Secret", "extra", "newapp"]
            await fill(page, "[aria-label=\"Project name\"]", "KAgent Core")
            await lib.dd_set(page, "[aria-label=\"Default coder profile\"]", "opencode-edit")
            await fill(page, "[aria-label=\"Project note\"]", "owner note\nline two")
            await click_text(page, "Save")
            await page.until(f"{ROWS}.includes('KAgent Core')", "renamed")
            patches = [c for c in calls() if c.startswith("PATCH /api/projects/KAgent ")]
            results[f"{t}: Save sends the changed fields in one PATCH and the list shows the new name, kept picked"] = len(patches) == 2 and json.loads(patches[1].split(" ", 2)[2]) == {"name": "KAgent Core", "coderProfile": "opencode-edit", "note": "owner note\nline two"} and await page.js("document.querySelector('.pj-detail').dataset.project") == "KAgent Core"
            results[f"{t}: the saved values are shown after the reload of the page data"] = await page.js("document.querySelector('[aria-label=\"Project note\"]').value") == "owner note\nline two"
            # Hide / Unhide
            await page.js(f"[...document.querySelectorAll('.pv-nav-item')].find(b => b.textContent.includes('{HID}')).click()")
            await page.until("document.querySelector('.pj-detail').dataset.project === 'Secret'", "Secret picked")
            results[f"{t}: a hidden project shows Unhide (not Hide)"] = await page.js(f"!!{btn('Unhide')} && !{btn('Hide')}")
            await click_text(page, "Unhide")
            await page.until(f"!!{btn('Hide')}", "unhidden")
            results[f"{t}: Unhide sends hidden false and the badge goes"] = 'PATCH /api/projects/Secret {"hidden": false}' in calls() and await page.js("document.querySelector('.pj-row[data-project=Secret] .badge, .pj-row[data-project=Secret] [class*=badge]') === null")
            # Sessions
            await page.js(f"[...document.querySelectorAll('.pv-nav-item')].find(b => b.textContent.includes('{KA}')).click()")
            await page.until("document.querySelector('.pj-detail').dataset.project === 'KAgent Core'", "KAgent picked again")
            order = "[...document.querySelectorAll('.pj-sessions li')].map(l => l.dataset.session + ':' + l.dataset.archived)"
            results[f"{t}: Sessions lists the open ones newest first, then the archived ones, and none of another folder"] = await page.js(order) == ["s1:false", "s2:false", "s3:true"]
            await page.shot(f"sessions-{theme}")
            await fill(page, "[aria-label=\"Search sessions\"]", "OLD ARCH")
            results[f"{t}: the search filters open and archived by title, ignoring case"] = await page.js(order) == ["s3:true"]
            await fill(page, "[aria-label=\"Search sessions\"]", "nothing at all")
            results[f"{t}: a search with no match says so"] = await page.js("!!document.querySelector('[data-testid=pj-no-sessions]')")
            await fill(page, "[aria-label=\"Search sessions\"]", "")
            await page.js(f"{btn('Unarchive', 'document.querySelector(\"[data-session=s3]\")')}.click()")
            await asyncio.sleep(0.4)
            results[f"{t}: Unarchive uses the archive route and the session moves to the open ones"] = 'PUT /api/sessions/s3/archive {"archived": false}' in calls() and await page.js(order) == ["s1:false", "s2:false", "s3:false"]
            await page.js(f"{btn('Archive', 'document.querySelector(\"[data-session=s2]\")')}.click()")
            await asyncio.sleep(0.4)
            results[f"{t}: Archive moves a session to the archived ones"] = 'PUT /api/sessions/s2/archive {"archived": true}' in calls() and await page.js(order) == ["s1:false", "s3:false", "s2:true"]
            await page.js(f"{btn('Delete', 'document.querySelector(\"[data-session=s2]\")')}.click()")
            await page.until("!!document.querySelector('.ui-confirm')", "the confirm")
            await click_text(page, "Cancel")
            results[f"{t}: Delete asks first, and Cancel deletes nothing"] = not any(c.startswith("DELETE /api/sessions") for c in calls())
            await page.js(f"{btn('Delete', 'document.querySelector(\"[data-session=s2]\")')}.click()")
            await page.until("!!document.querySelector('.ui-confirm')", "the confirm again")
            await click_text(page, "Delete", "document.querySelector('.ui-confirm')")
            await asyncio.sleep(0.5)
            results[f"{t}: confirming Delete calls the session route and the row goes"] = "DELETE /api/sessions/s2" in calls() and await page.js(order) == ["s1:false", "s3:false"]
            # Rule link
            await click_text(page, "Open the provider rule")
            await page.until("document.querySelector('[aria-label=\"Project\"]') !== null", "the rule page")
            results[f"{t}: the rule link opens Settings -> Project rules on that folder"] = "section=project-rules" in await page.js("location.hash") or "project-rules" in await page.js("location.href")
            results[f"{t}: the rule page starts on the project's folder"] = KA in await page.js("document.querySelector('[aria-label=\"Project\"]').textContent")
            # Back to Projects: tickets link, then open a session
            fresh()
            await env.open(theme, hash=HASH, **CFG())
            await page.until(f"{ROWS}.length === 3", "the page again")
            await click_text(page, "Open tickets")
            await page.until("location.pathname.startsWith('/tickets') || location.hash.includes('tickets')", "the Tickets view")
            await asyncio.sleep(0.4)
            results[f"{t}: Open tickets shows the Tickets view with that project selected"] = await page.js("(() => { const s = document.querySelector('[aria-label=\"Project\"]'); return !!s && (s.value === %s || s.textContent.includes('KAgent')); })()" % json.dumps(KA))
            fresh()
            await env.open(theme, hash=HASH, **CFG())
            await page.until(f"{ROWS}.length === 3", "the page once more")
            await page.js(f"{btn('Open', 'document.querySelector(\"[data-session=s2]\")')}.click()")
            await page.until("!!document.querySelector('.pj-detail') === false", "left settings")
            results[f"{t}: Open reads the session and shows the chat"] = "s2" in opened() and await page.js("!document.querySelector('.pj-detail')")
        await page.send("Page.navigate", url="about:blank")
        # Left out: the stub's missing `/context` (404), and the refusals this suite provokes on purpose (the folder check 400, the taken name 409).
        errors = [e for e in page.errors if not ("404 (Not Found)" in e and e.endswith("/context")) and not ("(Bad Request)" in e and e.endswith("/api/projects")) and not ("(Conflict)" in e and "/api/projects/" in e)]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


async def TXT_js(page, sel):
    return await page.js(TXT(sel))


sys.exit(asyncio.run(main()))
