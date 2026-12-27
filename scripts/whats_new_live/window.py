"""Window and look, and the worker signals of a ticket."""
import asyncio, json, os, threading

from whats_new_live.harness import NotLive, check
from whats_new_live.workers import run_id, workers


async def whats_new(s):
    await s.open("/")
    await s.page.js("localStorage.setItem('kagent.whatsNew.seen', 'v0.0.2')")
    await s.open("/")
    await s.sees("is installed", "see what's new", seconds=15)
    await s.click("See what's new", "button")
    await s.sees("what's new", "installed", "v0.0.3")
    badge = await s.page.js("document.querySelector('.wn-version')?.textContent.includes('Installed')")
    check(badge, "the newest version at the top carries the badge Installed")
    shown = await s.page.js("document.querySelectorAll('.wn-version').length")
    check(shown >= 1, "a version is listed")
    return "a new version shows one notice that opens the page; the newest version at the top carries Installed"


async def window_wayland(s):
    await s.settings("desktop")
    await s.sees("window", "switch now")
    raise NotLive("needs a Plasma Wayland session, the Tauri window and its tray", "the Window card of Settings -> Desktop and apps offers the choice and Switch now")


async def window_widget_toasts(s):
    def bad_review(body):
        text = json.dumps(body["messages"])
        return ("text", "no verdict at all") if "You are a subagent" in text and "axes" in text else None

    s.model.hooks.insert(0, bad_review)
    try:
        await s.open("/")
        s.api("POST", "/api/runs", {"workflow": "review-only", "project": s.project(), "goal": "review nothing"})
        await s.sees("review nothing", "failed", seconds=40)
    finally:
        s.model.hooks.remove(bad_review)
    await asyncio.sleep(9)
    await s.sees("review nothing", "failed", seconds=1, what="the error's toast still there after 9 seconds")
    await s.shot("window-toast")
    close = "[...document.querySelectorAll('[class*=toast] button')].find(b => /close|dismiss/i.test(b.getAttribute('aria-label') || ''))"
    await s.page.js(f"{close}.click()")
    await s.page.until("!document.body.innerText.includes('review nothing')", "the toast to be closed by its button", 8)
    await s.open("/?compact=1", ready="body")
    await s.sees("tap the orb to talk", seconds=10)
    await s.shot("window-compact")
    return "a failure's toast stays until its button closes it; the compact widget page draws (the frame and the tray icon are not in a browser)"


async def worker_signals(s):
    hold, repo = threading.Event(), s.project()

    def hook(body):
        messages = body["messages"]
        if "You are a subagent" not in json.dumps(messages):
            return None
        if sum(m.get("role") == "tool" for m in messages) < 5:
            return ("tool", "read_file", {"path": os.path.join(repo, "README.md")})
        hold.wait(60)
        return ("text", "Result: read it\nVerified: read\nNot verified: nothing\nOpen questions: none")

    ticket = s.api("POST", "/api/tickets", {"title": "Look at the readme", "description": "look", "project": repo, "kind": "note"})
    key = (ticket.get("data") or ticket)["key"]
    s.model.hooks[:0] = [hook]
    try:
        rid = run_id(s.api("POST", "/api/runs", {"workflow": "implement-review", "project": repo, "goal": "look at the readme", "ticket": key}))
        # The signal stands on the ticket of the run's task.
        key = await s.wait(lambda: s.api("GET", f"/api/runs/{rid}")["tasks"][0].get("kaTicket"), "the ticket of the task", 20)
        await s.wait(lambda: any(x["key"] == key for x in s.api("GET", "/api/tickets/signals").get("workerSignals") or []), "a worker signal", 40)
        await s.open("/tickets", ready="main")
        await s.sees("went off", key, "worker", "the same call of read_file 5 times in a row", seconds=30)
        await s.shot("worker-signals-mark")
        await s.click(key, "[aria-label='Went off'] button")
        await s.sees("look at the readme", "description")
    finally:
        hold.set()
        s.model.hooks.remove(hook)
        s.api("POST", f"/api/runs/{rid}/stop", {})
    return "a worker that repeats one call five times is marked under Went off with the ticket's key and what happened, and the key opens the ticket"


WALKS = {"whats-new": whats_new, "window-wayland": window_wayland, "window-widget-toasts": window_widget_toasts, "worker-signals": worker_signals}
