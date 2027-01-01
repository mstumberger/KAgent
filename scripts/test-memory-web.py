#!/usr/bin/env python3
# gate-needs: python 3.12
"""Projects Part 7: Settings -> Memory as a tree (ui-settings.md section 25) in headless Chrome against a mocked API.

The folder tree with counts and "Needs review (n)" pinned on top, a click on a folder, a click on a memory, the search and the type filter
together with the tree, a `[[name]]` link that shows its memory (and one that names nothing stays text), opening an agent's memory marks it
reviewed, Forget and Delete. Dark and light at 1200x820. Screenshots go to /tmp/kagent-memory-shots/. Run from the repo root after
`pnpm build` in web/ (KAGENT_DIST=<worktree>/web/dist)."""
import tempfile
import asyncio, json, re, sys
import picker_web_lib as lib
from picker_web_lib import ROUTES, Env, calls, report

ACME = "/home/me/code/acme"
STATE = {}


def mem(name, type_, source="user", reviewed=True, project=None, content="", description=None, **extra):
    m = {"name": name, "description": description if description is not None else f"about {name}", "type": type_, "path": f"/home/me/.config/kagent/memory/{name}.md", "bytes": 40,
         "createdAt": "2026-12-01", "updatedAt": "2026-12-0" + str(1 + len(name) % 8), "source": source, "reviewed": reviewed, "content": content or f"text of {name}"}
    if project:
        m["project"] = project
    m.update(extra)
    return m


def fresh():
    STATE["core"] = [mem("user", "user", content="the owner"), mem("machine", "machine", content="the box")]
    STATE["memories"] = [
        mem("anna", "user", content="Anna is my sister"),
        mem("tabs-not-spaces", "feedback", source="agent", reviewed=False, content="use tabs"),
        mem("nas-address", "machine", content="the nas is at 10.0.0.2"),
        mem("build-notes", "reference", content="see [[tabs-not-spaces]] and [[nothing-here]] and <b>not markup</b>"),
        mem("acme-build", "project", project=ACME, content="make release"),
        mem("acme-deploy", "project", source="agent", reviewed=False, project=ACME, content="deploy with care"),
    ]


def memory_route(method, path, body):
    if path == "/api/memory" and method == "GET":
        n = sum(1 for m in STATE["memories"] if m["source"] != "user" and not m["reviewed"])
        return 200, {"enabled": True, "core": STATE["core"], "memories": STATE["memories"], "stats": {"files": 2 + len(STATE["memories"]), "bytes": 100, "unreviewed": n}}
    if path == "/api/memory/embedding" and method == "GET":
        return 200, {"model": "", "known": True, "candidates": [], "index": {"total": 0, "indexed": 0, "stale": 0}}
    m = re.fullmatch(r"/api/memory/([^/]+)(/forget)?", path)
    if m:
        name = m.group(1)
        mm = next((x for x in STATE["memories"] if x["name"] == name), None)
        if not mm:
            return 404, {"error": {"code": "not_found", "message": "no such memory"}}
        if method == "PUT":
            lib.CALLS.append(f"PUT {path} {json.dumps(body)}")
            mm.update(body)
            return 200, mm
        if method == "POST" and m.group(2):
            lib.CALLS.append(f"POST {path}")
            mm["validUntil"] = "2026-12-14"
            return 200, mm
        if method == "DELETE":
            lib.CALLS.append(f"DELETE {path}")
            STATE["memories"].remove(mm)
            return 204, b""
    return None


HASH = "&view=settings&section=memory"
JS_FOLDERS = "[...document.querySelectorAll('.mem-folder')].map(f => f.dataset.folder + ':' + f.querySelector('[data-testid^=mem-count]').textContent)"
JS_ROWS = "[...document.querySelectorAll('.mem-leaf[data-memory]')].map(r => r.dataset.memory)"
btn = lambda label, scope="document": f"[...{scope}.querySelectorAll('button')].find(b => b.textContent.trim() === {json.dumps(label)})"


async def fill(page, sel, value):
    await page.js(f"""(() => {{ const e = document.querySelector({json.dumps(sel)}); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(e, {json.dumps(value)}); e.dispatchEvent(new Event('input', {{bubbles: true}})); }})()""")
    await asyncio.sleep(0.2)


async def folder(page, key):
    await page.js(f"document.querySelector('.mem-folder[data-folder=\"{key}\"] .mem-folder-row').click()")
    await asyncio.sleep(0.2)


async def main():
    results = {}
    async with Env("kagent-memory", tempfile.gettempdir() + "/kagent-memory-shots") as env:
        page = env.page
        ROUTES.append(memory_route)
        await env.size(1200, 820)
        for theme in ("dark", "light"):
            t = theme
            fresh()
            await env.open(theme, hash=HASH, ready=".ui-row")
            await page.until("!!document.querySelector('[data-testid=memory-tree]') && document.querySelectorAll('.mem-folder').length > 3", "the tree")
            folders = await page.js(JS_FOLDERS)
            results[f"{t}: Needs review (2) is pinned on top, then All memories (6)"] = folders[:2] == ["review:2", "all:6"] and "Needs review" in await page.js("document.querySelector('.mem-folder-row').textContent")
            results[f"{t}: the folders follow with counts: core, people, feedback, machine, reference, projects/acme"] = folders[2:] == ["core:2", "people:1", "feedback:1", "machine:1", "reference:1", "projects/acme:2"]
            results[f"{t}: under All every memory (and the core files) sits in its folder; nothing is picked and the detail asks to pick one"] = sorted(await page.js(JS_ROWS)) == sorted([m["name"] for m in STATE["memories"]] + ["user", "machine"]) and await page.js("!document.querySelector('.mem-detail')")
            await page.shot(f"memory-tree-{theme}")
            # A folder
            await folder(page, "projects/acme")
            results[f"{t}: a click on a folder lists only its memories"] = sorted(await page.js(JS_ROWS)) == ["acme-build", "acme-deploy"] and await page.js("document.querySelector('.mem-folder-row.active').textContent.startsWith('projects/acme')")
            await folder(page, "review")
            results[f"{t}: Needs review lists the memories that wait, whatever their folder"] = sorted(await page.js(JS_ROWS)) == ["acme-deploy", "tabs-not-spaces"]
            # Open an agent's memory: marked reviewed, the count drops
            await page.js("document.querySelector('.mem-leaf[data-memory=tabs-not-spaces]').click()")
            await page.until("!!document.querySelector('.mem-detail')", "the detail")
            await asyncio.sleep(0.4)
            results[f"{t}: a click on a memory opens it on the right and marks an agent's memory reviewed"] = await page.js(TXT("'.mem-detail h3'")) == "tabs-not-spaces" and 'PUT /api/memory/tabs-not-spaces {"reviewed": true}' in calls()
            results[f"{t}: the Needs review count drops to 1 after it"] = (await page.js(JS_FOLDERS))[0] == "review:1"
            # Search and type filter with the tree
            await folder(page, "all")
            await fill(page, "[aria-label=\"Search memories\"]", "NAS")
            results[f"{t}: search narrows the tree and its counts (a word of the name, ignoring case)"] = await page.js(JS_ROWS) == ["nas-address"] and (await page.js(JS_FOLDERS))[1] == "all:1"
            await fill(page, "[aria-label=\"Search memories\"]", "")
            await lib.dd_set(page, '[aria-label="Filter"]', "Project")
            await asyncio.sleep(0.2)
            results[f"{t}: the type filter narrows the tree to that type"] = sorted(await page.js(JS_ROWS)) == ["acme-build", "acme-deploy"] and (await page.js(JS_FOLDERS))[1] == "all:2"
            await lib.dd_set(page, '[aria-label="Filter"]', "All")
            await asyncio.sleep(0.2)
            # Links
            await page.js("document.querySelector('.mem-leaf[data-memory=build-notes]').click()")
            await page.until("document.querySelector('.mem-detail h3')?.textContent === 'build-notes'", "build-notes")
            results[f"{t}: a [[name]] of a memory is a link, another [[name]] stays text, markup stays text"] = await page.js("[...document.querySelectorAll('.mem-text .mem-link')].map(b => b.dataset.link)") == ["tabs-not-spaces"] and "[[nothing-here]]" in await page.js(TXT("'.mem-text'")) and "<b>not markup</b>" in await page.js(TXT("'.mem-text'"))
            await folder(page, "machine")
            await page.js("document.querySelector('.mem-link').click()")
            await page.until("document.querySelector('.mem-detail h3')?.textContent === 'tabs-not-spaces'", "link followed")
            results[f"{t}: following a link opens that memory and puts the tree on All so it shows"] = await page.js("document.querySelector('[data-testid=memory-tree]').dataset.folder") == "all" and "tabs-not-spaces" in await page.js(JS_ROWS)
            # core
            await page.js("document.querySelector('.mem-leaf[data-memory=user]').click()")
            results[f"{t}: a core file in the tree is listed under core and goes to its editor"] = await page.js("!!document.querySelector('[data-core=user] textarea')")
            # Forget
            await page.js("document.querySelector('.mem-leaf[data-memory=anna]').click()")
            await page.until("document.querySelector('.mem-detail h3')?.textContent === 'anna'", "anna")
            await page.js(f"{btn('Forget')}.click()")
            await page.until("!!document.querySelector('.ui-confirm')", "forget confirm")
            await page.js(f"{btn('Forget', 'document.querySelector(\".ui-confirm\")')}.click()")
            await asyncio.sleep(0.5)
            results[f"{t}: Forget posts the forget route; the memory stays in the tree, marked forgotten"] = "POST /api/memory/anna/forget" in calls() and "forgotten" in await page.js("document.querySelector('.mem-leaf[data-memory=anna]').textContent")
            # Delete
            await page.js(f"{btn('Delete file')}.click()")
            await page.until("!!document.querySelector('.ui-confirm')", "delete confirm")
            await page.js(f"{btn('Delete', 'document.querySelector(\".ui-confirm\")')}.click()")
            await asyncio.sleep(0.6)
            results[f"{t}: Delete calls the route; the row and its folder (people) leave the tree"] = "DELETE /api/memory/anna" in calls() and "anna" not in await page.js(JS_ROWS) and not any(f.startswith("people:") for f in await page.js(JS_FOLDERS))
            await page.shot(f"memory-after-{theme}")
        await page.send("Page.navigate", url="about:blank")
        # Left out: the stub's missing `/context` (404).
        errors = [e for e in page.errors if not ("404 (Not Found)" in e and e.endswith("/context"))]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


TXT = lambda sel: f"document.querySelector({sel}).textContent.trim()"

sys.exit(asyncio.run(main()))
