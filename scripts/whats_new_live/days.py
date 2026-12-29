"""Time, calendar and markets: the Time view against a fake `acli`; recording windows needs a desktop session."""
import asyncio, datetime, json, os

from whats_new_live.harness import NotLive, check


def fake_acli(s):
    day = datetime.date.today().isoformat()
    issue = '{"key":"CYB-1","fields":{"summary":"Walk issue","status":{"name":"In Progress"}}}'
    worklog = '{"worklogs":[{"id":"1","author":{"accountId":"walk-me"},"started":"%sT09:00:00.000+0100","timeSpentSeconds":3600,"comment":"walk work"}]}' % day
    s.script(os.path.join(s.fakebin, "acli"), f"""case "$*" in
*"auth status"*) echo '{{"accountId":"walk-me","displayName":"Walk"}}';;
*"workitem search"*) echo '[{issue}]';;
*"worklog list"*) echo '{worklog}';;
*"workitem view"*) echo '{issue}';;
*) echo '[]';;
esac""")


async def time_calendar_markets(s):
    fake_acli(s)
    folder = os.path.join(s.home, "home", "worklog")
    await s.settings("time-tracker")
    await s.sees("what is recorded, and where", "off until you switch it on")
    await s.page.js("document.querySelector('input[aria-label=\"Record my time\"]').click()")
    await s.wait(lambda: s.api("GET", "/api/state")["settings"]["tracker"]["enabled"], "the tracker to be on")
    await s.settings("tracker-jira")
    await s.fill('input[aria-label="Work log folder"]', folder)
    await s.click("Save folder", "button")
    await s.open("/time", ready="main")
    await s.sees("recorded", "planned worklog", "in jira", "cyb-1", "walk work", seconds=30)
    await s.click("Add a row", "button")
    await s.fill('input[aria-label="Row 1 ticket"]', "CYB-1")
    await s.fill('input[aria-label="Row 1 comment"]', "planned walk work")
    await s.click("Save", "[data-testid=time-save]")
    await s.wait(lambda: any("planned walk work" in open(os.path.join(r, f)).read() for r, _, fs in os.walk(folder) for f in fs), "the row in the work log file")
    await s.shot("time-day")
    await s.click("Month", "button")
    await s.sees("jira hours from acli", "1 h 00 min", "total", seconds=30)
    await s.settings("calendar")
    await s.sees("google calendar", "not connected", "morning report")
    await s.settings("markets")
    await s.sees("market watch", "off until you switch it on")
    raise NotLive("recording the focused window needs a desktop session; Google Calendar and live prices need real accounts and the network", "the tracker is switched on, a planned row is saved to the work log file, the day and month show Jira's hours from a fake acli, the Calendar and Markets pages draw")


WALKS = {"time-calendar-markets": time_calendar_markets}
