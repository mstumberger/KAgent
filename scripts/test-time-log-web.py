#!/usr/bin/env python3
"""The day review and logging to Jira by the owner's click (docs/specs/time-tracker.md section 13) in headless Chrome against a mocked API.

The mock and the page driver are picker_web_lib.py; this suite adds `/api/time/day`, `/api/time/day/{date}/log` and the Jira reads to it.
Checks: with logging off there is no review and no button that writes; with it on, each row's state (proposed, logged, changed since logged,
not in Jira); Log, Update and Delete take only the rows they fit; the confirmation lists exactly what is sent (issue, date, start, length,
comment) and the Jira target, and the request carries exactly that; Cancel sends nothing; the results per row (logged, failed and not
tried); the day cap needs the extra tick and the request names the day's total in Jira as shown; Confirm waits for the daemon to take the
open confirmation (`/api/time/review/confirm`) and says so when it does not; the flag is cleared when the confirmation closes; unsaved edits stop the buttons; a logged row opens for an edit; the review notice's button opens
the day and posts nothing; the Logging to Jira card; dark and light. Run from the repo root with KAGENT_DIST set to a build of web/ and
KAGENT_TEST_PORT / KAGENT_TEST_CDP. Every answer of the mock is "from documentation, not recorded"."""
import asyncio, datetime, json, sys, tempfile, time
import picker_web_lib as lib
from picker_web_lib import Env, calls, report

DAY = datetime.date.today().isoformat()
OTHER = (datetime.date.today() - datetime.timedelta(days=3)).isoformat()
SITE = "https://example.atlassian.net"
STATE = {}


def at(date, hm):
    return int(time.mktime(time.strptime(f"{date} {hm}", "%Y-%m-%d %H:%M")))


def reset_state(**kw):
    STATE.clear()
    STATE.update(logging=True, version="v1", cap=57600, fail=False, armed=True, rows=[
        {"start": "09:00", "end": "09:45", "issue": "KA-31", "comment": "wired the routes", "estimated": False, "evidence": "git"},
        {"start": "10:00", "end": "11:30", "issue": "KA-2", "comment": "review", "estimated": True, "evidence": "", "worklogId": "10001"},
        {"start": "13:00", "end": "14:00", "issue": "KA-5", "comment": "planning", "estimated": True, "evidence": "", "worklogId": "10002"},
        {"start": "15:00", "end": "15:15", "issue": "KA-7", "comment": "notes", "estimated": True, "evidence": "", "worklogId": "999"},
    ], jira=[
        {"id": "10001", "issue": "KA-2", "title": "Second", "start": at(DAY, "10:00"), "seconds": 5400, "comment": "review"},
        {"id": "10002", "issue": "KA-5", "title": "Fifth", "start": at(DAY, "13:00"), "seconds": 3600, "comment": "planning, the old words"},
    ], next=20001)
    if kw.pop("free", False):
        STATE["rows"][3].pop("worklogId")
    STATE.update(kw)


def secs(r):
    return (int(r["end"][:2]) * 60 + int(r["end"][3:]) - int(r["start"][:2]) * 60 - int(r["start"][3:])) * 60


def day_body(date):
    rows = STATE["rows"] if date == DAY else []
    return {"date": date, "folder": {"set": True, "path": "/home/me/worklog"}, "version": STATE["version"], "exists": True, "rows": rows, "blocks": [], "unplaced": [],
            "recordedSeconds": 0, "plannedSeconds": sum(secs(r) for r in rows), "loggedInFileSeconds": 0, "targetSeconds": 28800, "slotMin": 15, "workDay": True,
            "trackerOn": True, "logging": STATE["logging"], "dayCapSeconds": STATE["cap"]}


def log(date, body):
    lib.CALLS.append("LOG " + json.dumps({"date": date, **body}, sort_keys=True))
    results, stop = [], False
    for k, r in enumerate(body["rows"]):
        i = r["index"]
        if stop:
            results.append({"index": i, "state": "notTried"})
            continue
        if STATE["fail"]:
            results.append({"index": i, "state": "failed", "message": "cannot reach Jira: timeout"})
            stop = True
            continue
        row = STATE["rows"][i]
        if body["action"] == "log":
            row["worklogId"] = str(STATE["next"])
            STATE["jira"].append({"id": row["worklogId"], "issue": row["issue"], "title": "", "start": at(date, row["start"]), "seconds": secs(row), "comment": row["comment"]})
            STATE["next"] += 1
            results.append({"index": i, "state": "logged", "worklogId": row["worklogId"]})
        elif body["action"] == "update":
            for w in STATE["jira"]:
                if w["id"] == row["worklogId"]:
                    w.update(start=at(date, row["start"]), seconds=secs(row), comment=row["comment"])
            results.append({"index": i, "state": "updated", "worklogId": row["worklogId"]})
        else:
            STATE["jira"] = [w for w in STATE["jira"] if w["id"] != row.get("worklogId")]
            row.pop("worklogId", None)
            results.append({"index": i, "state": "deleted"})
    STATE["version"] = "v%d" % (int(STATE["version"][1:]) + 1)
    return 200, {"results": results, "day": day_body(date)}


def route(method, path, body):
    q = lib.QUERY["v"]
    if path == "/api/time/day" and method == "GET":
        return 200, day_body(dict(p.split("=") for p in q.split("&"))["date"])
    if path == "/api/time/day" and method == "PUT":
        lib.CALLS.append("PUT /api/time/day")
        STATE["rows"], STATE["version"] = body["rows"], "v9"
        return 200, day_body(body["date"])
    if path.startswith("/api/time/day/") and path.endswith("/log") and method == "POST":
        return log(path.split("/")[4], body)
    if path == "/api/time/review/confirm" and method == "POST":
        lib.CALLS.append(f"CONFIRM {json.dumps(body['open'])}")
        STATE.setdefault("confirm_ids", []).append((body.get("id"), body["open"]))
        if not STATE["armed"]:
            return 500, {"error": {"code": "internal", "message": "the daemon is not reachable"}}
        return 200, {"open": body["open"], "seconds": 120 if body["open"] else 0}
    if path == "/api/time/jira/worklogs" and method == "GET":
        return 200, {"backend": "rest", "date": DAY, "worklogs": STATE["jira"] if f"date={DAY}" in q else []}
    if path == "/api/time/jira/search" and method == "GET":
        return 200, {"issues": []}
    if path == "/api/time/jira" and method == "GET":
        return 200, {"backend": {"chosen": "rest", "why": "chosen in settings", "available": {"mcp": False, "acli": False, "rest": True}, "setting": "rest"}, "site": SITE,
                     "kind": "cloud", "address": SITE, "email": "me@example.test", "mcpServer": "", "hasCredential": True, "state": "ready", "lastTest": None}
    if path == "/api/tracker/today" and method == "GET":
        return 200, {"date": DAY, "workSeconds": 0, "blocks": []}
    if path == "/api/tracker" and method == "GET":
        return 200, {"enabled": True, "state": "recording", "reason": None, "pausedUntil": None, "byHand": False, "support": {"reader": "x11", "note": None}, "currentTicket": None, "question": None}
    if path == "/api/settings" and method == "PUT" and "tracker" in (body or {}):
        lib.CALLS.append(f"PUT /api/settings {json.dumps(body, sort_keys=True)}")
        lib.merge(lib.STUB["settings"].setdefault("tracker", {}), body["tracker"])
        return 200, lib.STUB["settings"]
    return None


lib.ROUTES.append(route)
q = lambda sel: f"document.querySelector('[data-testid={sel}]')"
setv = lambda sel, v: f"(() => {{ const i = document.querySelector({json.dumps(sel)}); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, {json.dumps(v)}); i.dispatchEvent(new Event('input', {{bubbles: true}})); }})()"
logs = lambda: [json.loads(c[4:]) for c in calls() if c.startswith("LOG ")]
flags = lambda: [c for c in calls() if c.startswith("CONFIRM ")]
STATES = "[...document.querySelectorAll('[data-testid=review-state]')].map(e => e.innerText)"


async def open_time(env, theme, **kw):
    reset_state(**kw)
    lib.STUB["settings"]["tracker"] = {"enabled": True, "jira": {"logging": STATE["logging"]}}
    await env.size(1200, 820)
    await env.open(theme, hash="&view=time")
    await env.page.until("!!document.querySelector('[data-testid=time-day]')", "the Time view")
    await asyncio.sleep(0.4)


async def tick(page, *rows):
    for i in rows:
        await page.js(f"document.querySelectorAll('[data-testid=review-tick]')[{i}].click()")
    await asyncio.sleep(0.15)


async def checks(env, results, theme):
    page, t = env.page, theme
    await open_time(env, theme, logging=False)
    results[f"{t}: logging off: no review, no button that writes, a line says where to switch it on"] = await page.js(
        f"!{q('time-review')} && !document.querySelector('[data-testid^=review-]') && !document.querySelector('[data-testid=row-edit]') && {q('time-logging-off')}.innerText.includes('Logging to Jira is off')")

    await open_time(env, theme)
    await page.until("document.querySelectorAll('[data-testid=review-row]').length === 4", "the review")
    states = await page.js(STATES)
    results[f"{t}: each row says where it stands against Jira"] = states[0] == "proposed" and states[1] == "logged #10001" and states[2] == "changed since logged #10002" and states[3] == "not in Jira #999"
    results[f"{t}: with nothing ticked the three buttons are off"] = await page.js("['log','update','delete'].every(a => document.querySelector(`[data-testid=review-${a}]`).disabled)")
    await page.shot(f"review-{theme}")
    await tick(page, 0, 1)
    results[f"{t}: Log takes only the proposed row of the ticked ones, Delete only the logged one"] = await page.js(f"{q('review-log')}.innerText === 'Log to Jira (1)' && {q('review-delete')}.innerText === 'Delete from Jira (1)' && {q('review-update')}.disabled")
    await page.js(f"{q('review-log')}.click()")
    await asyncio.sleep(0.2)
    rows = await page.js("[...document.querySelectorAll('[data-testid=confirm-row]')].map(r => [...r.children].map(c => c.innerText))")
    results[f"{t}: the confirmation lists exactly what is sent: issue, date, start, length, comment"] = rows == [["KA-31", DAY, "09:00", "45 min", "wired the routes"]]
    results[f"{t}: the confirmation names the Jira target"] = await page.js(f"{q('confirm-site')}.innerText") == SITE
    await page.shot(f"confirm-{theme}")
    await page.js(f"{q('confirm-cancel')}.click()")
    await asyncio.sleep(0.2)
    results[f"{t}: Cancel closes it and sends nothing"] = not logs() and await page.js(f"!{q('review-confirm')}")
    results[f"{t}: the open confirmation is told to the daemon and cleared when it closes"] = flags()[:1] == ["CONFIRM true"] and flags()[-1] == "CONFIRM false"
    ids = STATE.get("confirm_ids", [])
    results[f"{t}: the close takes back only its own word (the same id as the open)"] = len(ids) >= 2 and bool(ids[0][0]) and ids[-1] == (ids[0][0], False)
    # Another action while the confirmation is open is another confirmation: a new word with a new id, the first one taken back.
    STATE["confirm_ids"] = []
    await page.js(f"{q('review-log')}.click()")
    await asyncio.sleep(0.3)
    await page.js(f"{q('review-delete')}.click()")
    await asyncio.sleep(0.3)
    ids = STATE["confirm_ids"]
    opens = [i for i, o in ids if o]
    results[f"{t}: switching the action while open says a new word with a new id and takes the first back"] = len(set(opens)) == 2 and (opens[0], False) in ids
    await page.js(f"{q('confirm-cancel')}.click()")
    await asyncio.sleep(0.2)
    await page.js(f"{q('review-log')}.click()")
    await asyncio.sleep(0.1)
    await page.js(f"{q('confirm-go')}.click()")
    await asyncio.sleep(0.6)
    sent = logs()
    results[f"{t}: Confirm sends one request with the version, the target and exactly the confirmed row"] = sent == [{"date": DAY, "action": "log", "version": "v1", "site": SITE, "overCap": False,
                                                                                                                  "seenTotalSeconds": 5400 + 3600 + 2700, "rows": [{"index": 0, "issue": "KA-31", "start": "09:00", "end": "09:45", "comment": "wired the routes"}]}]
    states = await page.js(STATES)
    results[f"{t}: the row is logged with its id and the result is shown"] = states[0].startswith("logged #20001") and "(logged)" in states[0] and await page.js(f"!{q('review-confirm')}")

    # Update the changed row, then delete a logged one: the confirmation of a delete names the worklog.
    await tick(page, 2)
    await page.js(f"{q('review-update')}.click()")
    await asyncio.sleep(0.1)
    await page.js(f"{q('confirm-go')}.click()")
    await asyncio.sleep(0.6)
    up = logs()[-1]
    results[f"{t}: Update sends the logged row with its worklog id"] = up["action"] == "update" and up["rows"] == [{"index": 2, "issue": "KA-5", "start": "13:00", "end": "14:00", "comment": "planning", "worklogId": "10002"}]
    results[f"{t}: after the update the row is logged again"] = (await page.js(STATES))[2].startswith("logged #10002")
    await tick(page, 1)
    await page.js(f"{q('review-delete')}.click()")
    await asyncio.sleep(0.1)
    results[f"{t}: the confirmation of a delete names the worklog"] = "#10001" in await page.js("document.querySelector('[data-testid=review-confirm]').innerText")
    await page.js(f"{q('confirm-go')}.click()")
    await asyncio.sleep(0.6)
    results[f"{t}: a deleted worklog makes the row a proposal again"] = logs()[-1]["action"] == "delete" and (await page.js(STATES))[1].startswith("proposed")

    # A failure: the first row fails and the next is not tried; both say so.
    await open_time(env, theme, fail=True, free=True)
    await page.until("document.querySelectorAll('[data-testid=review-row]').length === 4", "the review")
    await tick(page, 0, 3)
    await page.js(f"{q('review-log')}.click()")
    await asyncio.sleep(0.1)
    await page.js(f"{q('confirm-go')}.click()")
    await asyncio.sleep(0.6)
    states = await page.js(STATES)
    results[f"{t}: a failed row shows the words and the rest says not tried"] = "failed: cannot reach Jira: timeout" in states[0] and "not tried" in states[3]

    # The cap: the confirmation needs the extra tick, and the request says so.
    await open_time(env, theme, cap=3600)
    await page.until("document.querySelectorAll('[data-testid=review-row]').length === 4", "the review")
    await tick(page, 0)
    await page.js(f"{q('review-log')}.click()")
    await asyncio.sleep(0.2)
    results[f"{t}: over the day's cap Confirm waits for the tick"] = await page.js(f"!!{q('confirm-over')} && {q('confirm-go')}.disabled")
    await page.js(f"{q('confirm-over')}.querySelector('input').click()")
    await asyncio.sleep(0.1)
    await page.js(f"{q('confirm-go')}.click()")
    await asyncio.sleep(0.5)
    results[f"{t}: the ticked confirmation is sent with overCap and the day's total as shown (Jira's worklogs plus the row)"] = logs()[-1]["overCap"] is True and logs()[-1]["seenTotalSeconds"] == 11700

    # The daemon did not take the open confirmation: Confirm stays off and says it waits.
    await open_time(env, theme, armed=False)
    await page.until("document.querySelectorAll('[data-testid=review-row]').length === 4", "the review")
    await tick(page, 0)
    await page.js(f"{q('review-log')}.click()")
    await asyncio.sleep(0.4)
    results[f"{t}: Confirm waits while the daemon has not taken the open confirmation"] = await page.js(f"{q('confirm-go')}.disabled && {q('confirm-go')}.innerText.includes('Waiting for KAgent')")
    await page.js(f"{q('confirm-go')}.click()")
    await asyncio.sleep(0.3)
    results[f"{t}: a click on the waiting Confirm sends nothing"] = not logs()

    # Unsaved edits stop the buttons; a logged row opens for an edit of its times and comment, not its ticket.
    await open_time(env, theme)
    await page.until("document.querySelectorAll('[data-testid=review-row]').length === 4", "the review")
    await page.js(f"{q('row-edit')}.click()")
    await asyncio.sleep(0.15)
    results[f"{t}: Edit opens a logged row's times and comment, its ticket stays"] = await page.js("(() => { const r = document.querySelectorAll('[data-testid=time-row]')[1]; return !!r.querySelector('[data-testid=row-comment]') && !!r.querySelector('[data-testid=row-start]') && !r.querySelector('[data-testid=row-issue]'); })()")
    await page.js(setv("[data-testid=time-row]:nth-child(2) [data-testid=row-comment]", "review, said better"))
    await tick(page, 0)
    results[f"{t}: unsaved edits stop the buttons and say save first"] = await page.js(f"{q('review-log')}.disabled && {q('review-save-first')}.innerText.includes('Save first')")
    results[f"{t}: no page scrolls sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth + 1")


async def notice(env, results, theme):
    page, t = env.page, theme
    reset_state()
    lib.STUB["settings"]["tracker"] = {"enabled": True, "jira": {"logging": True}}
    await env.size(1200, 820)
    await env.open(theme)
    before = len(calls())
    await page.js("window.__emit({type: 'notice', level: 'info', kind: 'info', text: 'Shall we go through today\\'s hours?', key: 'tracker:review', actions: [{label: 'Review the day', path: '/time', body: {open: '%s'}}], ms: 1800000})" % OTHER)
    await page.until("[...document.querySelectorAll('button')].some(b => b.textContent === 'Review the day')", "the notice")
    await page.shot(f"notice-{theme}")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Review the day').click()")
    await page.until("!!document.querySelector('[data-testid=time-day]')", "the day")
    await asyncio.sleep(0.4)
    day = int(OTHER[8:])
    results[f"{t}: the notice's button opens the Time view on that day"] = await page.js(f"document.querySelector('[data-testid=time-title]').innerText.includes('{day}')")
    results[f"{t}: and posts nothing, and logs nothing"] = not [c for c in calls()[before:] if c.startswith(("LOG", "POST"))]


async def card(env, results, theme):
    page, t = env.page, theme
    reset_state()
    lib.STUB["settings"]["tracker"] = {"enabled": True, "jira": {"logging": False, "dayCapMin": 960}, "worklog": {"reviewAt": "16:00"}}
    await env.size(1200, 820)
    await env.open(theme, hash="&view=settings&section=time-tracker")
    await page.until(f"!!{q('logging-switch')}", "the Logging to Jira card")
    results[f"{t}: the card shows the switch off"] = await page.js(f"!{q('logging-switch')}.querySelector('input').checked")
    await page.js(f"{q('logging-switch')}.querySelector('input').click()")
    await asyncio.sleep(0.4)
    results[f"{t}: the switch writes tracker.jira.logging, nothing else"] = any(c == 'PUT /api/settings {"tracker": {"jira": {"logging": true}}}' for c in calls())


async def main():
    results = {}
    async with Env("kagent-time-log", tempfile.gettempdir() + "/kagent-v003-time-log-web-shots") as env:
        for theme in ("dark", "light"):
            await checks(env, results, theme)
            await notice(env, results, theme)
            await card(env, results, theme)
        errors = [e for e in env.page.errors if "/api/" not in str(e)]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
