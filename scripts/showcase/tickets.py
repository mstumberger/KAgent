"""Showcase scenes of the area Tickets and the desk: a ticket's plan and its Go, the build that follows, the session review and the
self queue."""
import json
import picker_web_lib as lib
from showcase import borrow, scene

shots, _ = borrow("take-screenshots.py")
review, _ = borrow("test-review-web.py")
queue, QUEUE_ROUTES = borrow("test-self-queue-web.py")


def building():
    """The ticket of the guide after Go: the desk builds it in its own run."""
    t = json.loads(json.dumps(shots.TICKETS, default=list))
    t["ticket_desk"]["WE-7"].update(phase="building", buildRun="run_a1", canGo=False, canPlan=False)
    t["tickets"][0]["state"] = "in_progress"
    t["runs"] = json.loads(json.dumps(shots.RUNS["runs"], default=list))
    t["runs"][0].update(project=shots.WEB, title="Fix the contact form", ticket="WE-7")
    t["workflows"] = shots.RUNS["workflows"]
    return t


async def open_ticket(page):
    await page.until("!!document.querySelector('.tk-item[data-key=WE-7]')", "the ticket row")
    await page.js("document.querySelector('.tk-item[data-key=WE-7]').click()")
    await page.until("!!document.querySelector('.tk-plan')", "the plan")


def review_cfg():
    c = review.cfg()
    c["review"]["findings"][1]["evidence"] = [{"message": 9, "quote": "No, the second disk. I said that already."}]
    c["review"]["findings"][1]["ticket"] = {"title": "Ask which disk before a cleanup", "doneWhen": ["a cleanup names the disk it works on before it starts"]}
    c["review"]["last"]["sessions"][2]["reason"] = "not sent: the project allows only local providers"
    return c


async def to_review(page):
    await page.until("!!document.querySelector('.rv-head')", "the review mode")


def coder_sessions(method, path, body):
    """The page also lists the coding agents' own sessions: none here."""
    if path == "/api/coders/sessions" and method == "GET":
        return 200, {"sessions": [], "cut": False, "skipped": []}
    return None


def queue_on():
    queue.STATE["view"] = queue.view(enabled=True, held=None, building={"key": "KA-21", "run": "run_ab12cd34"})


async def to_queue(page):
    await page.until(f"!!({queue.CARD}) && !!document.querySelector('.sq-facts')", "the Self queue card")
    await page.js(f"({queue.CARD}).scrollIntoView({{block: 'start'}})")


SCENES = [
    scene("ticket-plan-go-1", "Ask for changes", hash="&view=tickets", ready=".tickets", after=open_ticket, sidebar=False, **shots.TICKETS),
    scene("ticket-plan-go-2", "Fix the contact form", hash="&view=tickets", ready=".tickets", after=open_ticket, sidebar=False, **building()),
    scene("session-review-1", "Ask which disk before a cleanup", hash="&view=tickets", init=review.INIT, after=to_review, sidebar=False, **review_cfg()),
    scene("self-queue-1", "Self queue", hash="&view=settings&section=coders", before=queue_on, after=to_queue, handlers=QUEUE_ROUTES + [coder_sessions],
          settings={"selfQueue": {"enabled": True, "day": "saturday", "at": "08:00", "plansPerWeekend": 10, "buildsPerDay": 3}}),
]
