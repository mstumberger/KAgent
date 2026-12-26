#!/usr/bin/env python3
"""The Time view (docs/specs/time-tracker.md section 12.5) in headless Chrome against a mocked API.

The mock and the page driver are picker_web_lib.py; this suite adds the `/api/time/day`, `/api/time/month` and `/api/time/jira/*` routes to it
(its `ROUTES` hook). Checks: the Time tab in the sidebar; the Day (recorded blocks with ticket and evidence, totals and the shortfall, planned rows
edited and saved with the version and with fields the page does not know, Plan this block, a bad ticket stops the save, a logged row is read only, a
stale file shows the conflict); what Jira has (not connected, refused, an error, rows and total); the Month (per day, Jira hours, a click opens the day);
empty, loading and error states; no request that could write to Jira; dark and light at 1200x820 and the page at 700x500 (no sideways scroll).
Run from the repo root with KAGENT_DIST set to a build of web/ and KAGENT_TEST_PORT / KAGENT_TEST_CDP."""
import tempfile
import asyncio, json, sys, time
import picker_web_lib as lib
from picker_web_lib import Env, calls, report

HASH = "&view=time"
import calendar, datetime
DAY = datetime.date.today().isoformat()
YEAR, MON = int(DAY[:4]), int(DAY[5:7])
NDAYS = calendar.monthrange(YEAR, MON)[1]
WORKDAYS = sum(1 for d in range(1, NDAYS + 1) if datetime.date(YEAR, MON, d).weekday() < 5)
PREV = (datetime.date.today() - datetime.timedelta(days=1)).day
TODAY = datetime.date.today().day
NOW = int(time.mktime(time.strptime(DAY + " 09:00", "%Y-%m-%d %H:%M")))
STATE = {}


def reset_state():
    STATE.clear()
    STATE.update(
        version="v1", folder=True, conflict=False, day_error=None,
        rows=[
            {"start": "09:00", "end": "09:45", "issue": "KA-31", "comment": "wired the routes", "estimated": False, "evidence": "git", "color": "blue"},
            {"start": "10:00", "end": "11:30", "issue": "KA-2", "comment": "review", "estimated": True, "evidence": "", "worklogId": "10001"},
        ],
        jira="notConfigured",
    )


def block(start, end, kind="work", ticket="KA-31", source="branch", items=()):
    return {"start": start, "end": end, "seconds": end - start, "roundedSeconds": round((end - start) / 900) * 900, "kind": kind, "project": "kagent" if kind == "work" else "", "folder": "", "branch": "", "ticket": ticket if kind == "work" else None, "source": source if kind == "work" else None, "notWork": False, "activities": [], "items": list(items)}


def day_body(date):
    rows = STATE["rows"] if date == DAY else []
    planned = sum((int(r["end"][:2]) * 60 + int(r["end"][3:]) - int(r["start"][:2]) * 60 - int(r["start"][3:])) * 60 for r in rows)
    blocks = [block(NOW + 60, NOW + 60 + 2400, items=[{"id": 1, "source": "git", "kind": "commit", "start": NOW + 600, "end": NOW + 600, "title": "Fix the parser", "detail": "abc12345", "folder": ""}]), block(NOW + 4000, NOW + 4600, kind="outside")] if date == DAY else []
    return {"date": date, "folder": {"set": STATE["folder"], "path": "/home/me/worklog"}, "version": STATE["version"], "exists": True, "rows": rows, "blocks": blocks, "unplaced": [],
            "recordedSeconds": 2400 if date == DAY else 0, "plannedSeconds": planned, "loggedInFileSeconds": 5400 if date == DAY else 0, "targetSeconds": 28800, "slotMin": 15, "workDay": True, "trackerOn": True}


def month_body(month):
    days = []
    for d in range(1, NDAYS + 1):
        date = f"{month}-{d:02d}"
        wd = time.strptime(date, "%Y-%m-%d").tm_wday < 5
        days.append({"date": date, "recordedSeconds": 2400 if date == DAY else 0, "plannedSeconds": 8100 if date == DAY else 0, "loggedInFileSeconds": 5400 if date == DAY else 0, "rows": 2 if date == DAY else 0, "unloggedRows": 1 if date == DAY else 0, "workDay": wd})
    return {"month": month, "folder": {"set": True, "path": "/home/me/worklog"}, "days": days, "totals": {"recordedSeconds": 2400, "plannedSeconds": 8100, "loggedInFileSeconds": 5400, "unloggedRows": 1, "targetSeconds": WORKDAYS * 28800}, "slotMin": 15, "targetSeconds": 28800}


def worklogs(query):
    st = STATE["jira"]
    if st == "notConfigured":
        return 409, {"error": {"code": "jira_not_configured", "message": "no Jira backend is connected"}}
    if st == "refused":
        return 502, {"error": {"code": "jira_refused", "message": "the credential was refused"}}
    if st == "down":
        return 502, {"error": {"code": "jira_unavailable", "message": "cannot reach Jira: connection refused"}}
    w = [{"id": "10001", "issue": "KA-2", "title": "<b>Second</b> issue", "start": NOW + 3600, "seconds": 5400, "comment": "review <script>alert(1)</script>"}]
    return 200, {"backend": "rest", ("month" if "month=" in query else "date"): "x", "worklogs": w}


def jira_view():
    has = STATE.get("cred", False)
    chosen = "rest" if has and STATE.get("address") else None
    return {"backend": {"chosen": chosen, "why": "the first available, in the order MCP, acli, REST" if chosen else "none is available (no MCP server is named for Jira; acli is not installed; REST: no address)", "available": {"mcp": False, "acli": False, "rest": bool(chosen)}, "setting": "auto"},
            "kind": "cloud", "address": STATE.get("address", ""), "email": "", "mcpServer": "", "hasCredential": has, "state": "ready" if chosen else "notConfigured", "lastTest": STATE.get("last")}


def route(method, path, body):
    q = lib.QUERY["v"]
    if path == "/api/time/day" and method == "GET":
        date = dict(p.split("=") for p in q.split("&"))["date"]
        if STATE["day_error"]:
            return 500, {"error": {"code": "internal", "message": STATE["day_error"]}}
        return 200, day_body(date)
    if path == "/api/time/day" and method == "PUT":
        lib.CALLS.append(f"PUT {path} {json.dumps(body, sort_keys=True)}")
        if STATE["conflict"]:
            return 409, {"error": {"code": "conflict", "message": "the file changed on disk; reload the day"}}
        STATE["rows"], STATE["version"] = body["rows"], "v2"
        return 200, day_body(body["date"])
    if path == "/api/time/month" and method == "GET":
        return 200, month_body(dict(p.split("=") for p in q.split("&"))["month"])
    if path == "/api/time/jira/worklogs" and method == "GET":
        return worklogs(q)
    if path == "/api/time/jira/search" and method == "GET":
        return 200, {"issues": [{"key": "KA-31", "title": "The tracker", "status": "In Progress"}]}
    if path == "/api/tracker/today" and method == "GET":
        return 200, {"date": DAY, "workSeconds": 0, "blocks": []}
    if path == "/api/time/jira" and method == "GET":
        return 200, jira_view()
    if path == "/api/time/jira/credential" and method == "PUT":
        STATE["cred"] = True
        lib.CALLS.append("PUT /api/time/jira/credential <token:%d chars>" % len(body["token"]))
        STATE["token_seen"] = body["token"]
        return 200, jira_view()
    if path == "/api/time/jira/credential" and method == "DELETE":
        STATE["cred"] = False
        lib.CALLS.append("DELETE /api/time/jira/credential")
        return 200, jira_view()
    if path == "/api/time/jira/test" and method == "POST":
        lib.CALLS.append("POST /api/time/jira/test")
        ok = STATE["cred"]
        STATE["last"] = {"ok": ok, "state": "ready" if ok else "refused", "message": "connected as Me Tester" if ok else "the credential was refused", "at": NOW}
        return 200, STATE["last"]
    if path == "/api/settings" and method == "PUT" and "tracker" in (body or {}):
        lib.CALLS.append(f"PUT /api/settings {json.dumps(body, sort_keys=True)}")
        lib.merge(lib.STUB["settings"].setdefault("tracker", {}), body["tracker"])
        STATE["address"] = (lib.STUB["settings"]["tracker"].get("jira") or {}).get("address", "")
        return 200, lib.STUB["settings"]
    if path == "/api/tracker" and method == "GET":
        return 200, {"enabled": True, "state": "recording", "reason": None, "pausedUntil": None, "byHand": False, "support": {"reader": "x11", "note": None}, "currentTicket": None, "question": None}
    return None


lib.ROUTES.append(route)
R = lambda js: js.replace("{DAY}", DAY).replace("{NDAYS}", str(NDAYS))
setv = lambda sel, v: f"(() => {{ const i = document.querySelector({json.dumps(sel)}); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, {json.dumps(v)}); i.dispatchEvent(new Event('input', {{bubbles: true}})); }})()"
q = lambda sel: f"document.querySelector('[data-testid={sel}]')"


async def open_time(env, theme, w=1200, h=820, jira="notConfigured", **kw):
    reset_state()
    STATE["jira"] = jira
    STATE.update(kw)
    lib.STUB["settings"]["tracker"] = {"enabled": True}
    await env.size(w, h)
    await env.open(theme, hash=HASH)
    await env.page.until("!!document.querySelector('[data-testid=time-day]') || !!document.querySelector('[data-testid=time-error]')", "the Time view")


async def day_checks(env, results, theme):
    page, t = env.page, f"{theme}/1200x820 day"
    await open_time(env, theme)
    results[f"{t}: the Time tab is in the sidebar and opens the view"] = await page.js("[...document.querySelectorAll('.sb-nav-item')].some(b => b.textContent.trim() === 'Time' && b.classList.contains('active'))")
    results[f"{t}: the address is /time"] = await page.js("location.pathname === '/time'")
    results[f"{t}: the recorded blocks show times, the ticket and why, and the other tools' items"] = await page.js("(() => { const b = document.querySelectorAll('[data-testid=time-block]'); return b.length === 2 && b[0].innerText.includes('KA-31 (branch)') && b[0].innerText.includes('1 from other tools') && b[0].innerText.includes('40 min') && b[1].innerText.includes('Outside work'); })()")
    results[f"{t}: totals say recorded, planned (2 h 15 min) and the shortfall, not padded"] = await page.js("(() => { const x = document.querySelector('[data-testid=time-totals]').innerText; return x.includes('40 min') && x.includes('2 h 15 min') && x.includes('5 h 45 min short of the target (never padded)'); })()")
    results[f"{t}: planned rows show ticket, times and comment; the logged row is read only"] = await page.js("(() => { const r = document.querySelectorAll('[data-testid=time-row]'); return r.length === 2 && r[0].querySelector('[data-testid=row-comment]').value === 'wired the routes' && !r[1].querySelector('input') && r[1].innerText.includes('in Jira #10001'); })()")
    results[f"{t}: Jira is not connected and the view says so"] = "No Jira backend is connected" in await page.js("document.querySelector('[data-testid=jira-state]').innerText")
    results[f"{t}: Save is off until something is edited"] = await page.js(f"{q('time-save')}.disabled")
    await page.js(setv("[data-testid=row-comment]", "wired the routes and the view"))
    await asyncio.sleep(0.2)
    results[f"{t}: an edit enables Save"] = not await page.js(f"{q('time-save')}.disabled")
    await page.shot(f"day-{theme}")
    await page.js(f"{q('time-save')}.click()")
    await asyncio.sleep(0.5)
    put = [c for c in calls() if c.startswith("PUT /api/time/day")]
    body = json.loads(put[-1].split(" ", 2)[2]) if put else {}
    results[f"{t}: Save sends the date, the version and every row with the fields the page does not know"] = body.get("date") == DAY and body.get("version") == "v1" and body["rows"][0].get("color") == "blue" and body["rows"][1].get("worklogId") == "10001" and body["rows"][0]["comment"] == "wired the routes and the view"
    results[f"{t}: after the save the new version is held and Save is off again"] = await page.js(f"{q('time-save')}.disabled")
    await page.js(f"{q('time-plan-block')}.click()")
    await asyncio.sleep(0.2)
    results[f"{t}: Plan this block adds a row rounded to 15 minutes on the block's ticket"] = await page.js("(() => { const r = document.querySelectorAll('[data-testid=time-row]'); const last = r[r.length - 1]; return r.length === 3 && last.querySelector('[data-testid=row-issue]').value === 'KA-31' && last.querySelector('[data-testid=row-length]').innerText === '45 min'; })()")
    await page.js(setv("[data-testid=time-row]:nth-child(3) [data-testid=row-issue]", "not a key"))
    await asyncio.sleep(0.2)
    results[f"{t}: a bad ticket is named and Save is off"] = await page.js(f"{q('time-problem')}.innerText.includes('Row 3: the ticket is a key') && {q('time-save')}.disabled")
    await page.js("document.querySelector('[data-testid=time-row]:nth-child(3) [data-testid=row-delete]').click()")
    await asyncio.sleep(0.2)
    results[f"{t}: Delete removes the row"] = await page.js("document.querySelectorAll('[data-testid=time-row]').length === 2")
    await page.js(f"{q('time-add-row')}.click()")
    await page.js(setv("[data-testid=time-row]:nth-child(3) [data-testid=row-end]", "09:50"))
    await page.js(setv("[data-testid=time-row]:nth-child(3) [data-testid=row-start]", "09:30"))
    await page.js(setv("[data-testid=time-row]:nth-child(3) [data-testid=row-issue]", "ka-5"))
    await asyncio.sleep(0.2)
    results[f"{t}: rows that overlap are named, not refused"] = await page.js(f"{q('time-overlap')}.innerText.includes('overlap')")
    await page.js(f"{q('time-prev')}.click()")
    await asyncio.sleep(0.5)
    results[f"{t}: the previous day is empty: nothing recorded, no planned rows"] = await page.js(f"{q('time-no-blocks')}.innerText.includes('Nothing was recorded') && {q('time-no-rows')}.innerText.includes('No planned rows')")
    results[f"{t}: the title is that day"] = await page.js(f"{q('time-title')}.innerText.includes('{PREV}')")


async def jira_checks(env, results, theme):
    page, t = env.page, f"{theme}/1200x820 jira"
    await open_time(env, theme, jira="ok")
    await page.until("!!document.querySelector('[data-testid=jira-day]')", "what Jira has")
    results[f"{t}: what Jira has shows beside the plan, read only, as text"] = await page.js("(() => { const d = document.querySelector('[data-testid=jira-day]'); return d.innerText.includes('KA-2') && d.innerText.includes('1 h 30 min') && d.innerText.includes('review <script>') && !d.querySelector('script, input, button, b'); })()")
    results[f"{t}: the total says in Jira and planned"] = await page.js(f"{q('jira-total')}.innerText.includes('In Jira 1 h 30 min (via rest)')")
    await page.js(setv("[data-testid=row-issue]", "KA"))
    await asyncio.sleep(0.6)
    results[f"{t}: with a backend the ticket field offers the owner's issues"] = "GET /api/time/jira/search" in " ".join(lib.CALLS) or await page.js("!!document.querySelector('datalist')")
    await page.shot(f"jira-ok-{theme}")
    for state, word in (("refused", "The credential was refused"), ("down", "cannot reach Jira")):
        await open_time(env, theme, jira=state)
        await page.until("!!document.querySelector('[data-testid=jira-state]')", state)
        results[f"{t}: {state} says so, in words, and the day still shows"] = word in await page.js("document.querySelector('[data-testid=jira-state]').innerText") and await page.js("document.querySelectorAll('[data-testid=time-row]').length === 2")
    results[f"{t}: nothing was sent to Jira but reads"] = not [c for c in calls() if "/api/time/jira" in c and not c.startswith("GET") ] and not [c for c in calls() if c.startswith(("POST", "PUT", "DELETE")) and "jira" in c]


async def state_checks(env, results, theme):
    page, t = env.page, f"{theme}/1200x820 states"
    await open_time(env, theme, folder=False)
    results[f"{t}: with no folder the view says where to set it and offers no Save"] = await page.js(f"{q('time-no-folder')}.innerText.includes('No work log folder') && !{q('time-save')}")
    await open_time(env, theme, conflict=True)
    await page.js(setv("[data-testid=row-comment]", "x"))
    await page.js(f"{q('time-save')}.click()")
    await asyncio.sleep(0.5)
    results[f"{t}: a file that changed on disk shows the conflict with Reload and Save off"] = await page.js(f"{q('time-conflict')}.innerText.includes('changed on disk') && {q('time-save')}.disabled")
    STATE["conflict"] = False
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Reload the day').click()")
    await asyncio.sleep(0.5)
    results[f"{t}: Reload brings the file's rows back"] = await page.js("document.querySelector('[data-testid=row-comment]').value === 'wired the routes' && !document.querySelector('[data-testid=time-conflict]')")
    await open_time(env, theme, day_error="the day file is broken")
    results[f"{t}: an error is shown in words"] = await page.js(f"{q('time-error')}.innerText.includes('the day file is broken')")


async def month_checks(env, results, theme):
    page, t = env.page, f"{theme}/1200x820 month"
    await open_time(env, theme, jira="ok")
    await page.js(f"{q('time-mode-month')}.click()")
    await page.until("!!document.querySelector('[data-testid=month-table]')", "the month")
    await page.until("!document.querySelector('[data-testid=month-jira-state]').innerText.includes('Asking Jira')", "the answer of Jira (the Jira hours come in their own request, after the table)")
    results[f"{t}: the month has a row per day with recorded, planned and unlogged rows"] = await page.js(R("(() => { const r = document.querySelectorAll('[data-testid=month-day]'); const d = document.querySelector('[data-testid=month-day][data-date=\"{DAY}\"]'); return r.length === {NDAYS} && d.innerText.includes('40 min') && d.innerText.includes('2 h 15 min'); })()"))
    results[f"{t}: Jira hours sit in their own column and the totals row adds them"] = await page.js("document.querySelector('[data-testid=month-totals]').innerText.includes('1 h 30 min') && document.querySelector('[data-testid=month-jira-state]').innerText.includes('Jira hours from rest')")
    results[f"{t}: the target for the work days is stated"] = await page.js(f"{q('month-target')}.innerText.includes('{WORKDAYS * 8} h 00 min')")
    await page.shot(f"month-{theme}")
    await page.js(R("document.querySelector('[data-testid=month-day][data-date=\"{DAY}\"]').click()"))
    await page.until("!!document.querySelector('[data-testid=time-day]')", "the day")
    results[f"{t}: a click on a day opens that day"] = await page.js(f"{q('time-title')}.innerText.includes('{TODAY}') && document.querySelectorAll('[data-testid=time-row]').length === 2")
    await open_time(env, theme, jira="notConfigured")
    await page.js(f"{q('time-mode-month')}.click()")
    await page.until("!!document.querySelector('[data-testid=month-table]')", "the month")
    await page.until("!document.querySelector('[data-testid=month-jira-state]').innerText.includes('Asking Jira')", "the answer of Jira (the Jira hours come in their own request, after the table)")
    results[f"{t}: without a backend the Jira column is empty and says why"] = await page.js("document.querySelector('[data-testid=month-jira-state]').innerText.includes('No Jira backend is connected') && document.querySelector('[data-testid=month-jira]').innerText === '-'")


async def card_checks(env, results, theme):
    page, t = env.page, f"{theme}/1200x820 jira card"
    reset_state()
    STATE.update(cred=False, address="", last=None)
    lib.STUB["settings"]["tracker"] = {"enabled": True}
    await env.size(1200, 820)
    await env.open(theme, hash="&view=settings&section=time-tracker")
    await page.until("!!document.querySelector('[data-testid=jira-card-state]')", "the Jira card")
    await asyncio.sleep(0.4)
    results[f"{t}: the card says no backend is connected and why"] = await page.js("document.querySelector('[data-testid=jira-card-state]').innerText.includes('No backend is connected') && document.querySelector('[data-testid=jira-card-why]').innerText.includes('none is available')")
    results[f"{t}: Test is off while no backend is connected, Clear is off with no credential"] = await page.js(f"{q('jira-test')}.disabled && {q('jira-clear-credential')}.disabled")
    await page.js("document.querySelector('[data-testid=jira-card-state]').scrollIntoView({block: 'start'})")
    await page.shot(f"jira-card-{theme}")
    await page.js(setv("input[aria-label='Jira address']", "https://example.atlassian.net"))
    await page.js(setv("input[aria-label='Jira email']", "me@example.test"))
    await asyncio.sleep(0.2)
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Save Jira settings').click()")
    await asyncio.sleep(0.5)
    saved = [c for c in calls() if c.startswith("PUT /api/settings") and "jira" in c]
    results[f"{t}: Save writes the jira group under tracker and no credential"] = bool(saved) and '"address": "https://example.atlassian.net"' in saved[-1] and "token" not in saved[-1].lower()
    await page.js(setv("input[aria-label='Jira credential']", "tok-FAKE-SECRET-1"))
    await page.js(f"{q('jira-set-credential')}.click()")
    await asyncio.sleep(0.6)
    results[f"{t}: Set credential sends it once, clears the field, and the page never shows it"] = (STATE.get("token_seen") == "tok-FAKE-SECRET-1" and await page.js("document.querySelector(\"input[aria-label='Jira credential']\").value === ''") and "tok-FAKE-SECRET-1" not in await page.js("document.documentElement.outerHTML") and not any("tok-FAKE" in c for c in calls()))
    results[f"{t}: then a credential is stored, Clear and Test are on, and the card says ready"] = await page.js(f"!{q('jira-clear-credential')}.disabled && !{q('jira-test')}.disabled && document.querySelector('[data-testid=jira-card-state]').innerText.includes('Ready (backend: rest)')")
    await page.js(f"{q('jira-test')}.click()")
    await asyncio.sleep(0.5)
    results[f"{t}: Test asks who am I and shows the answer"] = "POST /api/time/jira/test" in calls() and "connected as Me Tester" in await page.js(f"{q('jira-test-result')}.innerText")
    await page.js(f"{q('jira-clear-credential')}.click()")
    await asyncio.sleep(0.5)
    results[f"{t}: Clear removes it"] = "DELETE /api/time/jira/credential" in calls() and await page.js(f"{q('jira-clear-credential')}.disabled")
    await page.js(setv("input[aria-label='Work log folder']", "relative/dir"))
    await asyncio.sleep(0.2)
    results[f"{t}: a relative work log folder cannot be saved"] = await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Save folder').disabled")
    await page.js(setv("input[aria-label='Work log folder']", "/home/me/worklog"))
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Save folder').click()")
    await asyncio.sleep(0.4)
    results[f"{t}: the folder is saved under tracker.worklog"] = any('"worklog": {"folder": "/home/me/worklog"}' in c for c in calls())
    results[f"{t}: the cards do not scroll sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth + 1")


async def narrow(env, results, theme):
    page = env.page
    await open_time(env, theme, w=700, h=500, jira="ok")
    await page.until("!!document.querySelector('[data-testid=jira-day]')", "narrow")
    results[f"700x500 {theme}: the day does not scroll sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth + 1")
    await page.shot(f"narrow-{theme}")
    await page.js(f"{q('time-mode-month')}.click()")
    await page.until("!!document.querySelector('[data-testid=month-table]')", "narrow month")
    results[f"700x500 {theme}: the month does not scroll sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth + 1")


async def main():
    results = {}
    async with Env("kagent-time", tempfile.gettempdir() + "/kagent-v003-time-web-shots") as env:
        for theme in ("dark", "light"):
            await day_checks(env, results, theme)
            await jira_checks(env, results, theme)
            await state_checks(env, results, theme)
            await month_checks(env, results, theme)
            await card_checks(env, results, theme)
            await narrow(env, results, theme)
        errors = [e for e in env.page.errors if "/api/time/" not in str(e)]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
