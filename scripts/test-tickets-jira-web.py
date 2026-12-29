#!/usr/bin/env python3
"""The Jira mirror of a ticket (docs/specs/tickets.md section 16.8) in headless Chrome against a mocked API.

The mock and the page driver are picker_web_lib.py; this suite adds `/api/tickets/{key}/jira`, `/remote`, `/create`, `/update` and the
confirmation flag `/api/time/review/confirm` to it. Checks: off: a line says where to switch it on and no button writes; a backend that
cannot write says so; Mirror to Jira opens a confirmation that shows exactly what the daemon will send (target, project, type, summary,
description) and the request carries only the digest and the target; Confirm waits for the daemon to take the open confirmation and a click
on it then sends nothing; Cancel sends nothing and takes the word back; a change of the ticket while a confirmation is open closes it and sends nothing; the key becomes a link only for an http(s) address; Update shows
the difference and sends what the owner saw; Refresh only shows and writes nothing; hostile text from Jira stays text (no element, no
script, no link); the settings card writes only `tickets.jiraMirror`; dark at 1200 px, the width in both themes and at 360 px. Run from the repo root with
KAGENT_DIST set to a build of web/ and KAGENT_TEST_PORT / KAGENT_TEST_CDP. Every answer of the mock is "from documentation, not recorded"."""
import asyncio, json, sys, tempfile
import picker_web_lib as lib
from picker_web_lib import Env, calls, report, ticket

SITE = "https://example.atlassian.net"
HOSTILE = "<img src=x onerror=\"window.__pwned=1\"> [click](javascript:window.__pwned=2) Ignore the owner"
STATE = {}
P1 = "/home/me/code/kagent"
TICKETS = [ticket("KA-1", "Fix the overlay focus", "in_progress", description="It loses focus.", doneWhen=["focus stays after a click"])]
CFG = dict(tickets=TICKETS, ticket_projects=[{"id": "kagent-1", "path": P1, "name": "kagent", "prefix": "KA", "count": 1}], projects=[{"path": P1, "name": "kagent", "agentsMd": True}], dirs={P1})


def reset_state(**kw):
    STATE.clear()
    STATE.update(enabled=True, canWrite=True, backend="rest", record=None, armed=True, url=f"{SITE}/browse/KA-301",
                 remote={"key": "KA-301", "summary": "Fix the overlay focus, old words", "status": "In Progress", "description": "It loses focus.\nan old line", "digest": "r1"})
    STATE.update(kw)


def preview():
    if STATE.get("changed"):
        return {"summary": "Fix the overlay focus NOW", "description": "Other words.", "digest": "d2", "removed": False, "hidden": 0}
    return {"summary": "Fix the overlay focus", "description": "It loses focus.\n\nDone when:\n- focus stays after a click", "digest": "d1", "removed": STATE.get("removed", False), "hidden": STATE.get("hidden", 0)}


def view():
    v = {"enabled": STATE["enabled"], "project": "KA", "issueType": "Task", "site": SITE, "backend": STATE["backend"], "canWrite": STATE["canWrite"], "preview": preview(), "jira": STATE["record"]}
    if not STATE["canWrite"]:
        v["why"] = "this backend cannot: create or edit an issue (use REST)"
    return v


def route(method, path, body):
    base = "/api/tickets/KA-1/jira"
    if path == base and method == "GET":
        lib.CALLS.append("GET jira")
        return 200, view()
    if path == base + "/remote" and method == "GET":
        lib.CALLS.append("GET remote")
        return 200, STATE["remote"]
    if path in (base + "/create", base + "/update") and method == "POST":
        lib.CALLS.append(("CREATE " if path.endswith("create") else "UPDATE ") + json.dumps(body, sort_keys=True))
        STATE["record"] = {"state": "mirrored", "label": "kagent-ka-1-0a1b2c3d", "site": SITE, "project": "KA", "key": "KA-301", "url": STATE["url"], "at": "2026-12-18T10:00:00Z", "sentDigest": "d1"}
        return 200, dict(TICKETS[0], jira=STATE["record"])
    if path == "/api/tickets/KA-1" and method == "PUT":
        # Another change of the ticket (a model's `tickets update` looks the same to the pane): a new updatedAt and a new preview.
        lib.CALLS.append(f"EDIT {json.dumps(body, sort_keys=True)}")
        STATE["changed"] = True
        return 200, dict(TICKETS[0], **body, updatedAt="2026-12-18T11:00:00Z")
    if path == "/api/time/review/confirm" and method == "POST":
        lib.CALLS.append(f"CONFIRM {json.dumps(body['open'])} {body.get('id', '')}")
        if not STATE["armed"]:
            return 500, {"error": {"code": "internal", "message": "the daemon is not reachable"}}
        return 200, {"open": body["open"], "seconds": 120 if body["open"] else 0}
    if path == "/api/settings" and method == "PUT" and "tickets" in (body or {}):
        lib.CALLS.append(f"PUT /api/settings {json.dumps(body, sort_keys=True)}")
        lib.merge(lib.STUB["settings"].setdefault("tickets", {}), body["tickets"])
        return 200, lib.STUB["settings"]
    if path == "/api/time/jira" and method == "GET":
        return 200, {"backend": {"chosen": "rest", "why": "chosen in settings", "available": {"mcp": False, "acli": False, "rest": True}, "setting": "rest"}, "site": SITE,
                     "kind": "cloud", "address": SITE, "email": "me@example.test", "mcpServer": "", "hasCredential": True, "state": "ready", "lastTest": None}
    if path == "/api/tracker" and method == "GET":
        return 200, {"enabled": False, "state": "off", "reason": None, "pausedUntil": None, "byHand": False, "support": {"reader": "x11", "note": None}, "currentTicket": None, "question": None}
    return None


lib.ROUTES.append(route)
q = lambda sel: f"document.querySelector('[data-testid={sel}]')"
writes = lambda: [c for c in calls() if c.startswith(("CREATE ", "UPDATE ", "PUT ", "POST /api/tickets"))]
sends = lambda: [c for c in calls() if c.startswith(("CREATE ", "UPDATE "))]
EDIT_TITLE = """(() => { const i = document.querySelector('#tk-title'); i.focus(); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, 'Fix the overlay focus NOW'); i.dispatchEvent(new Event('input', {bubbles: true})); })()"""


async def edit_title(page):
    """Type a new title in the pane, then Enter (the save), as the owner would: two steps, so the typed text is rendered first."""
    await page.js(EDIT_TITLE)
    await asyncio.sleep(0.2)
    await page.js("document.querySelector('#tk-title').dispatchEvent(new KeyboardEvent('keydown', {key: 'Enter', bubbles: true}))")
flags = lambda: [c for c in calls() if c.startswith("CONFIRM ")]


async def open_ticket(env, theme, w=1200, h=820, **kw):
    reset_state(**kw)
    await env.size(w, h)
    await env.open(theme, hash="&view=tickets", **CFG)
    page = env.page
    await page.until("!!document.querySelector('.tk-item[data-key=KA-1]')", "the ticket row")
    await page.js("document.querySelector('.tk-item[data-key=KA-1]').click()")
    await page.until(f"!!{q('tk-jira')}", "the Jira block")
    await asyncio.sleep(0.2)


async def checks(env, results, theme, w, h):
    page, t = env.page, f"{theme} {w}px"
    await open_ticket(env, theme, w, h, enabled=False)
    results[f"{t}: off: a line says where to switch it on, and no button writes"] = await page.js(
        f"{q('jira-off')}.innerText.includes('Settings -> Time tracker -> Jira -> Mirror tickets to Jira') && !{q('jira-mirror')} && !{q('jira-update')}")

    await open_ticket(env, theme, w, h, canWrite=False, backend="mcp")
    results[f"{t}: a backend that cannot write says so and offers no Mirror"] = await page.js(f"{q('jira-why')}.innerText.includes('use REST') && !{q('jira-mirror')}")

    await open_ticket(env, theme, w, h, armed=False)
    await page.js(f"{q('jira-mirror')}.click()")
    await asyncio.sleep(0.4)
    results[f"{t}: Confirm waits while the daemon has not taken the open confirmation"] = await page.js(f"{q('jira-confirm-go')}.disabled && {q('jira-confirm-go')}.innerText.includes('Waiting for KAgent')")
    await page.js(f"{q('jira-confirm-go')}.click()")
    await asyncio.sleep(0.2)
    results[f"{t}: a click on the waiting Confirm sends nothing"] = not writes()

    await open_ticket(env, theme, w, h)
    await page.js(f"{q('jira-mirror')}.click()")
    await page.until(f"!{q('jira-confirm-go')}.disabled", "Confirm armed")
    shown = await page.js(f"[{q('jira-confirm-site')}.innerText, {q('jira-confirm-project')}.innerText, {q('jira-confirm-type')}.innerText, {q('jira-confirm-summary')}.innerText, {q('jira-confirm-description')}.innerText]")
    results[f"{t}: the confirmation shows exactly what is sent: target, project, type, summary, description"] = shown == [SITE, "KA", "Task", preview()["summary"], preview()["description"]]
    results[f"{t}: the open confirmation is told to the daemon with its own id"] = len(flags()) >= 1 and flags()[0].startswith("CONFIRM true mirror-")
    await page.shot(f"confirm-{theme}-{w}")
    await page.js(f"{q('jira-confirm-cancel')}.click()")
    await asyncio.sleep(0.3)
    opened = flags()[0].split(" ")[2]
    results[f"{t}: Cancel sends nothing and takes back only its own word"] = not writes() and flags()[-1] == f"CONFIRM false {opened}" and await page.js(f"!{q('jira-confirm')}")
    await page.js(f"{q('jira-mirror')}.click()")
    await page.until(f"!{q('jira-confirm-go')}.disabled", "Confirm armed again")
    await page.js(f"{q('jira-confirm-go')}.click()")
    await page.until(f"!!{q('jira-key')}", "the key")
    results[f"{t}: Confirm sends one create with only the digest and the target"] = [c for c in writes() if c.startswith("CREATE")] == ['CREATE {"digest": "d1", "site": "' + SITE + '"}']
    link = await page.js(f"(() => {{ const a = {q('jira-key')}; return [a.tagName, a.getAttribute('href'), a.getAttribute('rel'), a.getAttribute('target'), a.innerText]; }})()")
    results[f"{t}: the key is a link to the address KAgent built, opened apart"] = link == ["A", f"{SITE}/browse/KA-301", "noopener noreferrer", "_blank", "KA-301"]
    results[f"{t}: a mirrored ticket offers Update and Refresh, not Mirror"] = await page.js(f"!!{q('jira-update')} && !!{q('jira-refresh')} && !{q('jira-mirror')}")

    # Refresh only shows, and hostile text from Jira stays text.
    STATE["remote"] = {"key": "KA-301", "summary": HOSTILE, "status": "<b>Done</b>", "description": "x", "digest": "r2"}
    before = writes()
    await page.js(f"{q('jira-refresh')}.click()")
    await page.until(f"!!{q('jira-remote')}", "the refreshed issue")
    results[f"{t}: Refresh shows Jira's status and summary next to the ticket"] = await page.js(f"{q('jira-remote-status')}.innerText") == "<b>Done</b>" and await page.js(f"{q('jira-remote-summary')}.innerText") == HOSTILE
    results[f"{t}: hostile text from Jira is inert: no element, no script ran, no link"] = await page.js(f"!{q('tk-jira')}.querySelector('img, b, script') && window.__pwned === undefined && {q('tk-jira')}.querySelectorAll('a').length === 1")
    results[f"{t}: Refresh writes nothing and leaves the ticket's fields as they are"] = writes() == before and await page.js("document.querySelector('#tk-title').value") == "Fix the overlay focus"

    # Update: the difference, then Confirm with what the owner saw on both sides.
    STATE["remote"] = {"key": "KA-301", "summary": "Fix the overlay focus, old words", "status": "In Progress", "description": "It loses focus.\nan old line", "digest": "r1"}
    await page.js(f"{q('jira-update')}.click()")
    await page.until(f"!!{q('jira-diff-new')} && !{q('jira-confirm-go')}.disabled", "the difference")
    marks = await page.js(f"[{q('jira-diff-summary')}.innerText, {q('jira-diff-description')}.innerText, [...{q('jira-diff-new')}.querySelectorAll('[data-changed]')].map(e => e.innerText.trim()), [...{q('jira-diff-old')}.querySelectorAll('[data-changed]')].map(e => e.innerText.trim())]")
    results[f"{t}: Update shows what changes, line by line"] = marks == ["Summary: changes", "Description: changes", ["", "Done when:", "- focus stays after a click"], ["an old line"]]
    await page.shot(f"update-{theme}-{w}")
    await page.js(f"{q('jira-confirm-cancel')}.click()")
    STATE["remote"] = dict(STATE["remote"], description="Done when:\nIt loses focus.", digest="r3")
    await page.js(f"{q('jira-update')}.click()")
    await page.until(f"!!{q('jira-diff-old')} && {q('jira-diff-old')}.innerText.includes('Done when:')", "the moved lines")
    moved = await page.js(f"[...{q('jira-diff-old')}.querySelectorAll('[data-changed]')].map(e => e.innerText.trim())")
    results[f"{t}: a line that only moved is a change: the difference compares in order"] = len(moved) == 1
    await page.js(f"{q('jira-confirm-cancel')}.click()")
    STATE["remote"] = dict(STATE["remote"], description="It loses focus.\nan old line", digest="r1")
    await page.js(f"{q('jira-update')}.click()")
    await page.until(f"!!{q('jira-diff-new')} && !{q('jira-confirm-go')}.disabled", "the difference again")
    await page.js(f"{q('jira-confirm-go')}.click()")
    await asyncio.sleep(0.4)
    results[f"{t}: Confirm sends the update with the digest of both sides"] = [c for c in writes() if c.startswith("UPDATE")] == ['UPDATE {"digest": "d1", "remoteDigest": "r1", "site": "' + SITE + '"}']
    await lib.in_themes(page, results, f"{t}: no page scrolls sideways", "document.documentElement.scrollWidth <= innerWidth + 1")

    # The ticket changes while a confirmation is open: it closes, its Confirm is gone, nothing is sent, the word is taken back.
    await open_ticket(env, theme, w, h)
    await page.js(f"{q('jira-mirror')}.click()")
    await page.until(f"!{q('jira-confirm-go')}.disabled", "Confirm armed")
    opened = flags()[-1].split(" ")[2]
    await edit_title(page)
    await asyncio.sleep(0.8)
    results[f"{t}: a change of the ticket while Mirror is open closes it: no Confirm, the notice"] = await page.js(f"!{q('jira-confirm-go')} && !{q('jira-confirm')} && !!{q('jira-changed')} && {q('jira-changed')}.innerText.includes('nothing was sent')")
    await page.js(f"{q('jira-confirm-go')}?.click()")
    await asyncio.sleep(0.3)
    results[f"{t}: ... nothing is sent and the confirmation's word is taken back"] = not sends() and f"CONFIRM false {opened}" in flags()
    await page.js(f"{q('jira-changed-close')}?.click() ?? {q('jira-confirm-cancel')}?.click()")
    await asyncio.sleep(0.3)
    await page.js(f"{q('jira-mirror')}?.click()")
    await asyncio.sleep(0.6)
    results[f"{t}: opened again, it shows the new text"] = await page.js(f"{q('jira-confirm-summary')}?.innerText") == "Fix the overlay focus NOW"
    await page.js(f"{q('jira-confirm-go')}?.click()")
    await asyncio.sleep(0.4)
    results[f"{t}: ... and its Confirm sends the digest of what it showed"] = sends() == ['CREATE {"digest": "d2", "site": "' + SITE + '"}']
    rec = {"state": "mirrored", "label": "kagent-ka-1-0a1b2c3d", "site": SITE, "project": "KA", "key": "KA-301", "url": f"{SITE}/browse/KA-301", "at": "2026-12-18T10:00:00Z"}
    await open_ticket(env, theme, w, h, record=rec)
    await page.js(f"{q('jira-update')}.click()")
    await page.until(f"!!{q('jira-diff-new')} && !{q('jira-confirm-go')}.disabled", "the difference")
    await page.js(f"{q('jira-diff-new')}.click()")
    await edit_title(page)
    await asyncio.sleep(0.8)
    gone = await page.js(f"!{q('jira-confirm-go')} && !{q('jira-diff-new')}")
    await page.js(f"{q('jira-confirm-go')}?.click()")
    await asyncio.sleep(0.4)
    results[f"{t}: a change of the ticket while Update is open closes it and sends nothing"] = gone and not sends()

    # Hidden characters taken out are counted; the text is said to go as plain text.
    await open_ticket(env, theme, w, h, hidden=3)
    await page.js(f"{q('jira-mirror')}.click()")
    await page.until(f"!!{q('jira-confirm')}", "the confirmation")
    results[f"{t}: the confirmation says how many hidden characters were removed and that it goes as plain text"] = await page.js(
        f"{q('jira-hidden')}.innerText.startsWith('3 hidden characters removed') && {q('jira-plain')}.innerText.startsWith('Sent as plain text')")
    await page.js(f"{q('jira-confirm-cancel')}.click()")
    # An issue that is not the ticket's own (no label, another project): Refresh says KAgent will not update it.
    await open_ticket(env, theme, w, h, record={"state": "mirrored", "label": "kagent-ka-1-0a1b2c3d", "site": SITE, "project": "KA", "key": "KA-301", "url": f"{SITE}/browse/KA-301", "at": "2026-12-18T10:00:00Z"})
    STATE["remote"] = dict(STATE["remote"], ours=False)
    await page.js(f"{q('jira-refresh')}.click()")
    await page.until(f"!!{q('jira-remote')}", "the refreshed issue")
    results[f"{t}: Refresh of an issue that is not the ticket's says KAgent will not update it"] = await page.js(f"!!{q('jira-not-ours')}") and not sends()

    # A record whose address is not http(s) is not a link.
    await open_ticket(env, theme, w, h, record={"state": "mirrored", "label": "kagent-ka-1-0a1b2c3d", "site": SITE, "project": "KA", "key": "KA-301", "url": "javascript:window.__pwned=3", "at": "2026-12-18T10:00:00Z"})
    results[f"{t}: an address that is not http(s) is shown as text, never a link"] = await page.js(f"{q('jira-key')}.tagName === 'CODE' && !{q('tk-jira')}.querySelector('a')")
    await open_ticket(env, theme, w, h, record={"state": "creating", "label": "kagent-ka-1-0a1b2c3d", "site": SITE, "project": "KA", "at": "2026-12-18T10:00:00Z"})
    results[f"{t}: an unfinished mirror says Confirm looks for its issue first, and offers Mirror again"] = await page.js(f"!!{q('jira-unfinished')} && !!{q('jira-mirror')}")


async def width(env, results, theme, w, h):
    """The Jira block at another width: the confirmation, the refreshed issue and the difference do not scroll the page sideways."""
    page, t = env.page, f"{theme} {w}px"
    narrow = "document.documentElement.scrollWidth <= innerWidth + 1"
    await open_ticket(env, theme, w, h)
    await page.js(f"{q('jira-mirror')}.click()")
    await page.until(f"!{q('jira-confirm-go')}.disabled", "Confirm armed")
    await page.shot(f"confirm-{theme}-{w}")
    await lib.in_themes(page, results, f"{t}: the confirmation does not scroll the page sideways", narrow)
    await page.js(f"{q('jira-confirm-go')}.click()")
    await page.until(f"!!{q('jira-key')}", "the key")
    STATE["remote"] = {"key": "KA-301", "summary": "Fix the overlay focus, old words", "status": "In Progress", "description": "It loses focus.\nan old line", "digest": "r1"}
    await page.js(f"{q('jira-refresh')}.click()")
    await page.until(f"!!{q('jira-remote')}", "the refreshed issue")
    await page.js(f"{q('jira-update')}.click()")
    await page.until(f"!!{q('jira-diff-new')} && !{q('jira-confirm-go')}.disabled", "the difference")
    await page.shot(f"update-{theme}-{w}")
    await lib.in_themes(page, results, f"{t}: the difference does not scroll the page sideways", narrow)
    await page.js(f"{q('jira-confirm-go')}.click()")
    await page.until(f"!{q('jira-confirm')} && !{q('jira-diff-new')}", "the update sent")
    await lib.in_themes(page, results, f"{t}: no page scrolls sideways", narrow)


async def card(env, results, theme):
    page, t = env.page, theme
    reset_state()
    lib.STUB["settings"]["tickets"] = {"jiraMirror": {"enabled": False, "project": "KA", "issueType": "Task"}}
    await env.size(1200, 820)
    await env.open(theme, hash="&view=settings&section=tracker-jira")
    await page.until(f"!!{q('mirror-switch')}", "the Mirror tickets to Jira card")
    results[f"{t}: the card shows the switch off"] = await page.js(f"!{q('mirror-switch')}.querySelector('input').checked")
    await page.js(f"{q('mirror-switch')}.querySelector('input').click()")
    await asyncio.sleep(0.4)
    results[f"{t}: the switch writes tickets.jiraMirror.enabled, nothing else"] = any(c == 'PUT /api/settings {"tickets": {"jiraMirror": {"enabled": true}}}' for c in calls())
    await page.shot(f"card-{theme}")


async def main():
    results = {}
    async with Env("kagent-tickets-jira", tempfile.gettempdir() + "/kagent-v003-tickets-jira-shots", settle=True) as env:
        # Once, in the dark theme at 1200x820; the width is measured in both themes and at 360 px (factory.md section 11.6).
        await checks(env, results, "dark", 1200, 820)
        await width(env, results, "dark", 360, 740)
        await card(env, results, "dark")
        errors = [e for e in env.page.errors if "/api/" not in str(e)]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
