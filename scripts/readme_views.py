"""The README's pictures of the views that had none (`take-screenshots.py --views`): Alerts, the ticket board, Time, System with its
Health and Disk tabs, Network and Settings -> Security checks. Not part of the showcase (its folder holds only the scenes of Settings -> What's new): the same stand-ins, taken at
1200x820 into docs/images/. Everything shown is invented (the owner is Alex, the projects are website and api-server)."""
import json
from picker_web_lib import ticket
from showcase import machine, other, scene

MAX_BYTES = 300 * 1024
WEB, API = "/home/alex/projects/website", "/home/alex/projects/api-server"
AT = "2026-12-22T{:02d}:{:02d}:00Z"


# ---- the Alerts view: three open alerts of the watcher
def alert(i, rule, severity, title, cause, evidence, proposal, count=1, hour=9):
    return {"id": f"alr_{i}", "ts": AT.format(hour, 0), "lastSeen": AT.format(hour, 10 * i), "rule": rule, "severity": severity, "title": title, "cause": cause,
            "evidence": [{"kind": "text", "text": evidence}], "proposal": proposal, "status": "open", "count": count, "dedupeKey": str(i), "asks": severity == "high"}


ALERTS = [
    alert(1, "persist-unit", "high", "Systemd unit new: sync-helper.service", "A user unit appeared that was not in the baseline. A program that wants to stay after a restart does this.",
          "~/.config/systemd/user/sync-helper.service\nExecStart=/home/alex/.cache/sync-helper --quiet", "Look at what the unit starts before you accept it into the baseline."),
    alert(2, "disk-space", "review", "Disk / is 93% full", "Docker images take 41 GB and the journal 9.8 GB.", "/dev/nvme0n1p2  468G  435G   33G  93% /",
          "Remove the unused images, then limit the journal to 2 GB.", count=3),
    alert(3, "oom-kill", "review", "Out of memory: a browser tab was killed", "The kernel ended a process because memory and swap were full.",
          "Out of memory: Killed process 48211 (chrome) total-vm:9.1GB", "See what held the memory at that time."),
]


def alerts(method, path, body):
    if path.startswith("/api/alerts") and method == "GET":
        return 200, ALERTS
    return None


async def to_alerts(page):
    await page.until("document.querySelectorAll('.alert-card').length === 3", "the alerts")


# ---- the ticket board: two projects and the inbox
PROJECTS = [{"id": "inbox", "path": None, "name": "Inbox", "prefix": "IN", "count": 1}, {"id": "website-1", "path": WEB, "name": "website", "prefix": "WE", "count": 5},
            {"id": "api-server-1", "path": API, "name": "api-server", "prefix": "AP", "count": 4}]
TICKETS = [
    ticket("WE-7", "Fix the contact form", "in_review", project=WEB, priority="medium", labels=["form"], assignee="owner", kind="project", doneWhen=["it works as the title says"]),
    ticket("WE-8", "Dark theme for the pricing page", "in_progress", project=WEB, priority="high", labels=["ui"], assignee="owner", kind="project", doneWhen=["it works as the title says"]),
    ticket("WE-9", "Smaller pictures on the front page", "todo", project=WEB, labels=["speed"], kind="project", doneWhen=["it works as the title says"]),
    ticket("WE-10", "A page for the privacy note", "backlog", project=WEB, priority="low", kind="project", doneWhen=["it works as the title says"]),
    ticket("WE-5", "Move the site to the new server", "done", project=WEB, kind="project", doneWhen=["it works as the title says"]),
    ticket("AP-3", "Rate limit the login", "in_progress", project=API, priority="urgent", labels=["security"], kind="project", doneWhen=["it works as the title says"]),
    ticket("AP-4", "Add the health route", "todo", project=API, priority="medium", labels=["ops"], kind="project", doneWhen=["it works as the title says"]),
    ticket("AP-6", "Rotate the signing key", "todo", project=API, priority="high", labels=["security"], kind="project", doneWhen=["it works as the title says"]),
    ticket("AP-2", "Log requests as JSON", "done", project=API, labels=["ops"], kind="project", doneWhen=["it works as the title says"]),
    ticket("IN-1", "Renew the certificate", "todo", project=None, priority="urgent", kind="note", doneWhen=["it works as the title says"]),
]
BOARD = dict(tickets=TICKETS, ticket_projects=PROJECTS, projects=[{"path": WEB, "name": "website", "agentsMd": True}, {"path": API, "name": "api-server", "agentsMd": False}],
             dirs={WEB, API}, sessions={"s1": {"title": "Fix the contact form", "updatedAt": AT.format(9, 0), "project": WEB}})


async def to_board(page):
    await page.click_text_when(".tk-switch", "button", "Board", "the Board button")
    await page.until("document.querySelectorAll('.tk-column').length === 6", "the board")


# ---- the Time view: the suite's day, with this file's names
def renamed(method, path, body):
    for r in other.TIME_ROUTES:
        out = r(method, path, body)
        if out:
            status, value = out[0], out[1]
            if isinstance(value, (dict, list)):
                value = json.loads(json.dumps(value).replace("KA-31", "WE-7").replace('"kagent"', '"website"').replace("/home/me", "/home/alex"))
            return (status, value) + tuple(out[2:])
    return None


async def to_finding(page):
    await machine.open_tab("health", ".hc-card")(page)
    await page.js("[...document.querySelectorAll('.hc-card')].find(c => c.innerText.includes('crashes'))?.scrollIntoView({block: 'start'})")


SCENES = [
    scene("alerts", "Systemd unit new: sync-helper.service", hash="&view=alerts", after=to_alerts, handlers=[alerts], alerts=3,
          sessions={"s1": {"title": "Free the disk", "updatedAt": AT.format(9, 0)}}),
    scene("tickets-board", "Rate limit the login", hash="&view=tickets", ready=".tickets", after=to_board, sidebar=False, size=(1400, 820), **BOARD),
    scene("time", "Planned worklog", hash="&view=time", before=other.day, after=other.to_day, handlers=[other.jira_day, renamed],
          settings={"tracker": {"enabled": True}}, sidebar=False),
    scene("system-health", "Package cache", hash="&view=system", after=to_finding, handlers=machine.FOOTPRINT_ROUTES, sidebar=False,
          health=machine.mine(machine.health.REPORT)),
    scene("system-disk", "Videos", hash="&view=system", after=machine.scan_home, handlers=machine.FOOTPRINT_ROUTES, sidebar=False, disk=machine.mine(machine.health.DISK),
          disk_polls=0, dupes={}, health=machine.mine(machine.health.REPORT)),
    scene("network", "Mining traffic from smart-tv", hash="&view=network", before=machine.guard, after=machine.to_guard, handlers=machine.NET_ROUTES, sidebar=False),
    scene("security-checks", "A key or secrets file is tracked in git", hash="&view=settings&section=security-checks", after=machine.to_findings, handlers=[machine.security]),
]
