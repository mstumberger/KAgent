"""The questions, breaks and evidence checks of the time tracker suite (K2, K3; moved from test-tracker-web.py)."""
import asyncio, json
import picker_web_lib as lib
from picker_web_lib import calls, ticket
from tracker_web_lib import BREAKS, CHIP, EVIDENCE, HASH, NOW, button, emit, open_page


TICKETS = [ticket("KA-31", "The time tracker", "in_progress", priority="high"), ticket("KA-2", "Review the usage card", "todo")]
PROJECTS = [{"id": "inbox", "path": None, "name": "Inbox", "prefix": "IN", "count": 0}, {"id": "kagent-1", "path": "/home/me/code/kagent", "name": "kagent", "prefix": "KA", "count": 2}]
Q = {"id": "q1-5", "ticket": "KA-31", "text": "You seem to be on KA-31 now. Switch the timer?"}


def question_event():
    body = lambda a: {"id": Q["id"], "answer": a}
    return {"type": "notice", "level": "info", "text": Q["text"], "key": "tracker:switch", "kind": "info", "ms": 600000,
            "actions": [{"label": "Switch", "path": "/api/tracker/answer", "body": body("switch")}, {"label": "Stay", "path": "/api/tracker/answer", "body": body("stay")},
                        {"label": "Not work", "path": "/api/tracker/answer", "body": body("notwork")}]}


async def k2_checks(env, results, theme):
    page = env.page
    t = f"{theme}/1200x820 K2"
    await open_page(env, theme, 1200, 820, settings={"enabled": True}, currentTicket={"key": "KA-30", "since": NOW})
    await page.until(f"!!document.querySelector('{CHIP}')", "the chip")
    results[f"{t}: the chip shows the current ticket"] = await page.js("document.querySelector('.tracker-ticket')?.textContent === 'KA-30'") and "on KA-30" in await page.js(f"document.querySelector('{CHIP} button').getAttribute('aria-label')")
    for label, answer in (("Switch", "switch"), ("Stay", "stay"), ("Not work", "notwork")):
        await emit(page, question_event())
        await page.until("!!document.querySelector('.toast')", "the question")
        if label == "Switch":
            buttons = await page.js("[...document.querySelectorAll('.toast .toast-action')].map(b => b.textContent.trim())")
            results[f"{t}: the question is a notice with the buttons Switch, Stay and Not work"] = buttons == ["Switch", "Stay", "Not work"] and Q["text"] in await page.js("document.querySelector('.toast').innerText")
            await page.shot(f"question-{theme}")
        await page.js(f"[...document.querySelectorAll('.toast .toast-action')].find(b => b.textContent.trim() === {json.dumps(label)}).click()")
        await page.until("!document.querySelector('.toast')", f"the toast closed after {label}")
        results[f"{t}: {label} posts the answer {answer} for the question and closes the toast"] = f'POST /api/tracker/answer {{"answer": "{answer}", "id": "q1-5"}}' in calls()
    await emit(page, question_event())
    await asyncio.sleep(7)
    results[f"{t}: the question stays longer than an info toast (no answer is no change)"] = await page.js("!!document.querySelector('.toast')")
    # Settings: the current ticket and the switching question.
    await open_page(env, theme, 1200, 820, hash=BREAKS, settings={"enabled": True}, currentTicket={"key": "KA-30", "since": NOW})
    await page.until("!!document.querySelector('[data-testid=current-ticket]')", "the card")
    results[f"{t}: the page shows the current ticket"] = await page.js("document.querySelector('[data-testid=current-ticket]').textContent") == "KA-30"
    await page.js("(() => { const i = document.querySelector('input[aria-label=\"Set the current ticket\"]'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'cyb-77'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await page.js(f"{button('Set')}.click()")
    await page.until("document.querySelector('[data-testid=current-ticket]').textContent === 'CYB-77'", "the ticket set")
    results[f"{t}: Set puts the ticket and the page shows it"] = 'PUT /api/tracker/current {"ticket": "cyb-77"}' in calls()
    await page.js(f"{button('Clear')}.click()")
    await page.until("document.querySelector('[data-testid=current-ticket]').textContent === 'none'", "cleared")
    results[f"{t}: Clear puts null"] = 'PUT /api/tracker/current {"ticket": null}' in calls()
    await page.js("(() => { const i = document.querySelector('input[aria-label=\"Set the current ticket\"]'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'nonsense'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await page.js(f"{button('Set')}.click()")
    await page.until("document.body.innerText.includes('a ticket key looks like')", "the refusal")
    results[f"{t}: a bad key is refused with the daemon's words"] = True
    results[f"{t}: Speak the question is off and disabled while Notification only is on"] = await page.js("(() => { const i = document.querySelector('input[aria-label=\"Speak the question\"]'); return !i.checked && i.disabled; })()")
    await page.js("document.querySelector('input[aria-label=\"Notification only\"]').click()")
    await asyncio.sleep(0.3)
    results[f"{t}: Notification only is saved, and then the question can be spoken"] = any('"switch": {"notificationOnly": false}' in c for c in calls()) and await page.js("!document.querySelector('input[aria-label=\"Speak the question\"]').disabled")
    await page.js("document.querySelector('input[aria-label=\"Speak the question\"]').click()")
    await asyncio.sleep(0.3)
    results[f"{t}: Speak the question is saved"] = any('"switch": {"spoken": true}' in c for c in calls())
    await page.shot(f"switching-{theme}")
    # Today: the ticket and why.
    await open_page(env, theme, 1200, 820, hash=HASH, settings={"enabled": True}, currentTicket={"key": "KA-30", "since": NOW})
    await page.until("!!document.querySelector('.trk-block')", "today")
    results[f"{t}: Today shows each block's ticket and why"] = await page.js("document.querySelector('.trk-ticket').textContent") == "KA-31" and "branch" in await page.js("document.querySelector('.trk-ticket').title")
    # The ticket's detail pane.
    await open_page(env, theme, 1200, 820, hash="&view=tickets", settings={"enabled": True}, cfg=dict(tickets=TICKETS, ticket_projects=PROJECTS, dirs=set(), projects=[], sessions={"s1": {"title": "Chat"}}))
    await page.until("!!document.querySelector('.tk-item')", "the tickets")
    await page.js("document.querySelector('.tk-item[data-key=\"KA-31\"]').click()")
    await page.until("!!document.querySelector('[data-testid=time-today]')", "the time line")
    results[f"{t}: a ticket's detail pane shows Time today"] = "1 h 05 min" in await page.js("document.querySelector('[data-testid=time-today]').innerText")
    await page.shot(f"ticket-{theme}")
    await open_page(env, theme, 1200, 820, hash="&view=tickets", cfg=dict(tickets=TICKETS, ticket_projects=PROJECTS, dirs=set(), projects=[], sessions={"s1": {"title": "Chat"}}))
    await page.until("!!document.querySelector('.tk-item')", "the tickets, tracker off")
    await page.js("document.querySelector('.tk-item[data-key=\"KA-31\"]').click()")
    await page.until("!!document.querySelector('.tk-detail')", "the pane")
    results[f"{t}: with the tracker off the pane has no time line and asks nothing"] = not await page.js("!!document.querySelector('[data-testid=time-today]')") and not any("/api/tracker/ticket" in c for c in calls())


def reminder_event():
    body = lambda a: {"rule": "stretch", "answer": a}
    return {"type": "notice", "level": "info", "text": "You have been at it for 50 minutes. Time to stretch.", "key": "tracker:break:stretch", "kind": "info", "ms": 120000,
            "actions": [{"label": "Done", "path": "/api/tracker/reminder", "body": body("done")}, {"label": "Snooze 10 min", "path": "/api/tracker/reminder", "body": body("snooze")},
                        {"label": "Not now", "path": "/api/tracker/reminder", "body": body("notnow")}]}


async def breaks_checks(env, results, theme):
    page = env.page
    t = f"{theme}/1200x820 breaks"
    await open_page(env, theme, 1200, 820, settings={"enabled": True})
    await page.until(f"!!document.querySelector('{CHIP}')", "the chip")
    for label, answer in (("Done", "done"), ("Snooze 10 min", "snooze"), ("Not now", "notnow")):
        await emit(page, reminder_event())
        await page.until("!!document.querySelector('.toast')", "the reminder")
        if label == "Done":
            results[f"{t}: a break reminder is a notice with Done, Snooze 10 min and Not now"] = await page.js("[...document.querySelectorAll('.toast .toast-action')].map(b => b.textContent.trim())") == ["Done", "Snooze 10 min", "Not now"]
            await page.shot(f"reminder-{theme}")
        await page.js(f"[...document.querySelectorAll('.toast .toast-action')].find(b => b.textContent.trim() === {json.dumps(label)}).click()")
        await page.until("!document.querySelector('.toast')", f"closed after {label}")
        results[f"{t}: {label} posts the answer {answer} for the rule"] = f'POST /api/tracker/reminder {{"answer": "{answer}", "rule": "stretch"}}' in calls()
    await open_page(env, theme, 1200, 820, hash=BREAKS, settings={"enabled": True})
    await page.until("!!document.querySelector('input[aria-label=\"Stretch reminder\"]')", "the breaks card")
    results[f"{t}: the breaks card shows the defaults: stretch 50, eyes 20, lunch from 12:00"] = await page.js("(() => { const q = (l) => document.querySelector(`[aria-label=\"${l}\"]`); return q('Stretch reminder').checked && q('Eyes reminder').checked && q('Lunch reminder').checked && q('Lunch from').value === '12:00' && !q('Speak the reminders').checked; })()")
    await page.js("document.querySelector('input[aria-label=\"Stretch reminder\"]').click()")
    await asyncio.sleep(0.3)
    results[f"{t}: switching stretch off saves it with its minutes"] = any('"stretch": {"min": 50, "on": false}' in c for c in calls())
    await page.js("document.querySelector('input[aria-label=\"Speak the reminders\"]').click()")
    await asyncio.sleep(0.3)
    results[f"{t}: speaking them is an opt-in that is saved"] = any('"spoken": true' in c and '"breaks"' in c for c in calls())
    await page.shot(f"breaks-{theme}")


async def evidence_checks(env, results, theme):
    page = env.page
    t = f"{theme}/1200x820 evidence"
    await open_page(env, theme, 1200, 820, hash=EVIDENCE, settings={"enabled": True, "evidence": {"git": True, "shell": True, "gh": True}})
    await page.until("!!document.querySelector('[data-testid=evidence-git]')", "the evidence card")
    text = lambda n: page.js(f"document.querySelector('[data-testid=evidence-state-{n}]').textContent")
    results[f"{t}: there is one switch per source, eight in all, all off unless the owner turned them on"] = await page.js("document.querySelectorAll('[data-testid^=evidence-state-]').length") == 8 and await text("microphone") == "Off"
    results[f"{t}: a source that is on says how many it found"] = "3 found" in await text("git") and "12 found" in await text("shell")
    results[f"{t}: a source that cannot be read says why and is not shown as zero"] = (await text("gh")).startswith("Not available: gh is not installed") and "0 found" not in await text("gh")
    results[f"{t}: a source that is off says Off"] = await text("ide") == "Off"
    await page.js("document.querySelector('input[aria-label=\"Evidence: Browser history\"]').click()")
    await asyncio.sleep(0.4)
    results[f"{t}: switching a source on saves only that switch"] = any('"evidence": {"browser": true}' in c for c in calls())
    results[f"{t}: and its state follows: not available with the reason"] = (await text("browser")).startswith("Not available: no Brave")
    await page.js(f"{button('Collect today')}.click()")
    await asyncio.sleep(0.4)
    results[f"{t}: Collect today posts a run and shows what was kept"] = "POST /api/time/evidence/collect" in calls() and "1 item(s) kept for 2026-11-30" in await page.js("document.querySelector('[data-testid=evidence-total]').textContent")
    await lib.in_themes(page, results, f"{t}: the card does not scroll sideways", "document.documentElement.scrollWidth <= innerWidth + 1")
    await page.js("document.querySelector('[data-testid=evidence-git]').scrollIntoView({block: 'center'})")
    await page.shot(f"evidence-{theme}")
