"""Tickets and the desk: plan then go, the session review and the self queue, with the fake `claude` as the coding agent."""
import asyncio, json, os, subprocess

from whats_new_live.chat import chat_page
from whats_new_live.harness import check


def kagent_project(s):
    """A git project named KAgent in the registry: the one the review and the self queue work in."""
    repo = os.path.join(s.work, "KAgent")
    if not os.path.isdir(repo):
        os.makedirs(repo)
        git = ["git", "-c", "user.name=t", "-c", "user.email=t@localhost", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"]
        subprocess.run(git + ["init", "-q", "-b", "main"], cwd=repo, check=True)
        open(os.path.join(repo, "README.md"), "w").write("KAgent stand-in\n")
        subprocess.run(git + ["add", "README.md"], cwd=repo, check=True)
        subprocess.run(git + ["commit", "-q", "-m", "init"], cwd=repo, check=True)
        s.api("POST", "/api/projects", {"path": repo})
    return repo


async def ticket_plan_go(s):
    repo = s.project()
    open(s.claude + ".gate", "w").close()
    await s.open("/tickets", ready="main")
    await s.click("New ticket", "button")
    await s.page.js("[...document.querySelectorAll('label')].find(l => l.textContent.includes('Work in a project')).querySelector('input').click()")
    await s.sees("done when")
    await s.fill("input[type=text]:not([placeholder])", "Add a parser test")
    # The dropdown ignores a click with no pointer (`detail` 0): the walk sends one with a count.
    await s.page.js("[...document.querySelectorAll('.dd-trigger')].find(b => b.textContent.includes('Inbox')).dispatchEvent(new MouseEvent('click', {bubbles: true, detail: 1}))")
    await s.click(os.path.basename(repo), "[role=option]")
    await s.fill("textarea", "cargo test parser passes")
    await s.click("Create", "button")
    key = await s.wait(lambda: next((t["key"] for t in s.api("GET", "/api/tickets")["tickets"] if t["title"] == "Add a parser test"), None), "the ticket to be made")
    await s.wait(lambda: s.api("GET", f"/api/tickets/{key}/desk")["phase"] == "planned", "the plan of the coding agent", 40)
    await s.open(f"/tickets/{key}", ready="main")
    await s.sees("add tests/parser.rs", "go", "ask for changes", "drop", seconds=20)
    runs = lambda: [r for r in s.api("GET", "/api/runs").get("runs") or [] if key in json.dumps(r)]
    check(not runs(), "no build before the go")
    await s.click("Go", "button")
    await s.wait(lambda: s.api("GET", f"/api/tickets/{key}/desk")["phase"] != "planned", "the build to start", 30)
    await s.wait(runs, "a run of the build", 30)
    await s.open("/runs", ready="main")
    await s.sees(key, seconds=20)
    return "a ticket made in the form is planned by the fake coder, the plan stands with Go, Ask for changes and Drop, only Go starts a run"


async def session_review(s):
    kagent_project(s)
    open(s.claude + ".gate", "w").close()
    sid = await chat_page(s, "which disk")
    s.model.say("which disk is full", "The home disk is full.")
    s.model.say("I said", "Understood, the other disk.")
    await s.send("which disk is full?")
    await s.sees("the home disk is full")
    await s.send("no, I said the other disk")
    await s.sees("understood, the other disk")
    await s.open("/tickets", ready="main")
    await s.click("Review", "button")
    await s.click("Review today's sessions", "button")
    await s.sees("which disk", "accept", "drop", "#", seconds=60)
    await s.sees("i said")
    before = len(s.api("GET", "/api/tickets")["tickets"])
    await s.click("Accept", "button")
    await s.wait(lambda: len(s.api("GET", "/api/tickets")["tickets"]) == before + 1, "one ticket made by Accept")
    return "the review lists a finding with the owner's quoted words from today's session, Accept makes the ticket"


async def self_queue(s):
    kagent_project(s)
    open(s.claude + ".gate", "w").close()
    t = s.api("POST", "/api/tickets", {"title": "Make the sweep quieter", "description": "quieter sweep", "project": kagent_project(s), "kind": "self", "doneWhen": ["cargo test sweep passes"]})
    key = (t.get("data") or t)["key"]
    await s.settings("ticket-plans")
    await s.sees("self queue", "off until you turn it on")
    await s.page.js("[...document.querySelectorAll('h2,h3,h4')].find(h => h.textContent.trim() === 'Self queue').scrollIntoView()")
    box = "(() => { const h = [...document.querySelectorAll('h2,h3,h4')].find(h => h.textContent.trim() === 'Self queue'); let c = h.parentElement; while (!c.querySelector('input[type=checkbox]')) c = c.parentElement; return c; })()"
    await s.page.js(f"{box}.querySelector('input[type=checkbox]').click()")
    await asyncio.sleep(0.5)
    await s.page.js(f"(() => {{ const b = [...{box}.querySelectorAll('button')].find(b => b.textContent.trim() === 'Save' && !b.disabled); if (b) b.click(); }})()")
    await s.wait(lambda: s.api("GET", "/api/self-queue").get("enabled"), "the queue to be on")
    view = s.api("GET", "/api/self-queue")
    check(view.get("nextRun"), f"a next run is named: {view}")
    await s.settings("ticket-plans")
    await s.sees("next run")
    s.api("POST", "/api/tasks/task_self_queue/run")
    await s.wait(lambda: s.api("GET", f"/api/tickets/{key}/desk")["phase"] == "planned", "the queue to plan the accepted self ticket", 60)
    check(not s.api("GET", "/api/runs").get("runs") or all(key not in json.dumps(r) for r in s.api("GET", "/api/runs")["runs"]), "nothing is built without a go")
    s.api("PUT", "/api/settings", {"selfQueue": {"enabled": False}})
    return "switched on in its card it names the next run; run now plans KAgent's own ticket and builds nothing (the weekly clock itself is not waited for)"


WALKS = {"ticket-plan-go": ticket_plan_go, "session-review": session_review, "self-queue": self_queue}
