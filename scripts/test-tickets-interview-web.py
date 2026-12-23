#!/usr/bin/env python3
"""The interview in the Tickets view and in chat (factory.md section 8.4 and 8.1) in headless Chrome against the mock of picker_web_lib.py:
New ticket asks for the kind first and shows what is missing while he types (Create off, with its reason); a ticket that is not ready says
"Needs N answers" on its row, its board card and in its pane, where he answers in place; a move into To do before that shows the questions,
not an error text; a ticket with no kind works as before and can be given one; and the chat card of a ticket question with twelve options.

The rule of "ready" is a STAND-IN in the mock (picker_web_lib.mock_missing): the suite tests what the page does with the daemon's answer.
Dark and light, 1200x820 and 360x740, the keyboard alone where it says so; screenshots go to /tmp/kagent-v003-interview-shots/.
Run from the repo root with KAGENT_DIST set to a build of web/ (`npx vite build --outDir <dir>`)."""
import tempfile
import asyncio, json, sys
from picker_web_lib import dd_set, Env, calls, report, ticket

P1, P2 = "/home/me/code/kagent", "/home/me/code/zcode"
PROJECTS = [{"id": "inbox", "path": None, "name": "Inbox", "prefix": "IN", "count": 3}, {"id": "kagent-1", "path": P1, "name": "KAgent", "prefix": "KA", "count": 6}, {"id": "zcode-1", "path": P2, "name": "ZCode", "prefix": "ZC", "count": 0}]
TICKETS = [
    ticket("KA-1", "Old ticket with no kind", "todo", labels=["ui"]),
    ticket("KA-2", "Needs its done-when", "backlog", kind="project"),
    ticket("KA-3", "Needs a move answer", "backlog", kind="project"),
    ticket("KA-4", "Another legacy one", "todo"),
    ticket("KA-5", "A ready one", "todo", kind="project", doneWhen=["it works"]),
    ticket("IN-1", "Needs a project too", "backlog", project=None, kind="project"),
    ticket("IN-2", "A legacy note of the owner", "todo", project=None),
]
CFG = dict(tickets=TICKETS, ticket_projects=PROJECTS, projects=[{"path": P1, "name": "KAgent", "agentsMd": True}, {"path": P2, "name": "ZCode", "agentsMd": False}], dirs={P1, P2},
           sessions={"s1": {"title": "Chat", "updatedAt": "2026-11-28T09:00:00Z"}})
# The desk of a ticket that is not ready only waits (the real daemon says what it says; the pane here is about the questions).
DESK = {t["key"]: {"key": t["key"], "kind": t.get("kind"), "phase": "waiting", "round": 0, "reason": "", "planRun": None, "buildRun": None, "security": False, "securityPaths": [], "plan": None, "planHash": None,
                   "stale": False, "autoPlan": True, "canPlan": False, "canGo": False, "planBlocked": None, "build": "single", "teamWorkflow": "team-ticket"} for t in TICKETS}
CFG["ticket_desk"] = DESK
HASH = "&view=tickets"
SHOTS = tempfile.gettempdir() + "/kagent-v003-interview-shots"
ROWS = "[...document.querySelectorAll('.tk-item')].map(r => r.dataset.key)"
REASON = "document.querySelector('.tk-new-reason').textContent"
NO_OVERFLOW = "(() => { const e = document.documentElement; const n = document.querySelector('.tk-new'); return e.scrollWidth <= e.clientWidth && (!n || n.scrollWidth <= n.clientWidth); })()"
SET = "Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set"


async def type_into(page, sel, text):
    """Real typing: focus the field, select what is in it, insert the text."""
    await page.js(f"(() => {{ const e = document.querySelector({json.dumps(sel)}); e.focus(); e.select(); }})()")
    await page.send("Input.insertText", text=text)
    await asyncio.sleep(0.05)


async def panel(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h} new ticket"
    await env.size(w, h)
    await env.open(theme, hash=HASH, **CFG)
    await page.until("!!document.querySelector('.tk-item')", "the rows")
    # the key c opens the panel, the first choice has the focus, nothing is chosen, Create is off and says why
    await page.js("document.activeElement.blur(); document.body.focus()")
    await page.key("c", "KeyC", 67, text="c")
    await page.until("!!document.querySelector('form.tk-new')", "the panel")
    kinds = await page.js("[...document.querySelectorAll('.tk-kind .tk-kind-name')].map(e => e.textContent)")
    results[f"{t}: the kind is asked first: a note, work in a project, this computer, KAgent itself"] = kinds == ["A note", "Work in a project", "This computer", "KAgent itself"]
    results[f"{t}: the c key focuses the first choice and nothing is chosen"] = await page.js("document.activeElement === document.querySelector('.tk-kind input')") and await page.js("!document.querySelector('.tk-kind input:checked')")
    results[f"{t}: no title field yet, Create is off and says 'Choose what it is.'"] = await page.js("!document.querySelector('#tk-new-title') && document.querySelector('.tk-new button.primary').disabled") and await page.js(REASON) == "Choose what it is."
    results[f"{t}: Create is described by the reason (aria-describedby) and the reason is a status region"] = await page.js("document.querySelector('.tk-new button.primary').getAttribute('aria-describedby') === document.querySelector('.tk-new-reason').id && document.querySelector('.tk-new-reason').getAttribute('role') === 'status'")
    await page.shot(f"panel-empty-{theme}-{w}")
    # keyboard: arrow keys move the choice (native radios); Right goes to "Work in a project"
    await page.key("ArrowRight", "ArrowRight", 39)
    await page.until("!!document.querySelector('#tk-new-title')", "the fields of the kind")
    results[f"{t}: the arrow keys choose a kind (Work in a project) and its fields appear"] = await page.js("document.querySelector('.tk-kind input:checked').value") == "project" and await page.js("!!document.querySelector('#tk-new-done') && !!document.querySelector('#tk-new-project')")
    await type_into(page, "#tk-new-title", "Make the cache smaller")
    await page.until("document.querySelector('.tk-new-reason').textContent.includes('Still missing')", "what is missing, from the daemon")
    results[f"{t}: while he types the daemon is asked and its questions are shown (project and done when)"] = (await page.js(REASON)).startswith("Still missing: which project is it for?") and "how will we know it worked?" in await page.js(REASON) and any(c.startswith('POST /api/tickets/check {"kind": "project"') for c in calls())
    results[f"{t}: Create stays off while something is missing"] = await page.js("document.querySelector('.tk-new button.primary').disabled")
    await page.js("document.querySelector('#tk-new-title').focus()")
    await page.key("Enter", "Enter", 13, text="\r")
    results[f"{t}: Enter in the title does not create while Create is off"] = not any(c.startswith("POST /api/tickets {") for c in calls())
    await page.shot(f"panel-missing-{theme}-{w}")
    results[f"{t}: no horizontal overflow with the panel open"] = await page.js(NO_OVERFLOW)
    await dd_set(page, "#tk-new-project", P1)
    await page.until("document.querySelector('.tk-new-reason').textContent.includes('how will we know') && !document.querySelector('.tk-new-reason').textContent.includes('which project')", "the project answered")
    results[f"{t}: a project answers the first question, the second stays"] = "how will we know it worked?" in await page.js(REASON) and "which project" not in await page.js(REASON)
    await type_into(page, "#tk-new-done", "the cache is under one gig")
    await page.until("!document.querySelector('.tk-new button.primary').disabled", "Create on")
    results[f"{t}: when the daemon says ready Create is on and the reason is empty"] = await page.js(REASON) == ""
    await page.shot(f"panel-ready-{theme}-{w}")
    await page.js("document.querySelector('.tk-new button.primary').focus()")
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("!document.querySelector('form.tk-new')", "the panel closed")
    want = 'POST /api/tickets {"title": "Make the cache smaller", "state": "todo", "project": "%s", "kind": "project", "doneWhen": ["the cache is under one gig"]}' % P1
    results[f"{t}: Create sends the title, state, project, kind and done when, and the panel closes"] = want in calls()
    await page.until("!!document.querySelector('.tk-item[data-key=KA-6]')", "the new row")
    results[f"{t}: the new ticket is in the list and announced"] = "KA-6 added to To do" in await page.js("document.querySelector('.tk-live').textContent")
    # a note needs only a title; the project select is there; this computer asks done when; KAgent itself preselects the KAgent project
    await page.click_when(".tk-head .primary", ".tk-head .primary")
    await page.until("!!document.querySelector('form.tk-new')", "the panel again")
    await page.click_when(".tk-kind input[value=note]", ".tk-kind input[value=note]")
    await page.until("!!document.querySelector('#tk-new-title')", "the note fields")
    results[f"{t}: a note has no done-when field"] = await page.js("!document.querySelector('#tk-new-done')")
    await type_into(page, "#tk-new-title", "Buy milk")
    await page.until("!document.querySelector('.tk-new button.primary').disabled", "Create on for a note")
    results[f"{t}: a note is ready with a title only"] = await page.js(REASON) == ""
    await page.click_when(".tk-kind input[value=self]", ".tk-kind input[value=self]")
    await page.until("document.querySelector('#tk-new-project').textContent.includes('KAgent')", "the KAgent project preset")
    results[f"{t}: KAgent itself presets the project named KAgent"] = "KAgent" in await page.js("document.querySelector('#tk-new-project').textContent")
    await page.until("document.querySelector('.tk-new-reason').textContent.includes('how will we know')", "self asks done when")
    await page.click_when(".tk-kind input[value=machine]", ".tk-kind input[value=machine]")
    await page.until("document.querySelector('.tk-new-reason').textContent.includes('how will we know') && !document.querySelector('.tk-new-reason').textContent.includes('which project')", "this computer asks done when only")
    results[f"{t}: this computer asks for done when and not for a project"] = "which project" not in await page.js(REASON)
    await page.key("Escape", "Escape", 27)
    results[f"{t}: Escape closes the panel and nothing was created for the unfinished one"] = await page.js("!document.querySelector('form.tk-new')") and sum(c.startswith("POST /api/tickets {") for c in calls()) == 1


async def needs(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h} needs answers"
    await env.size(w, h)
    await env.open(theme, hash=HASH, **CFG)
    await page.until("!!document.querySelector('.tk-item')", "the rows")
    # the list: a pill on each unready row, none on a ready or a legacy one
    await page.js("[...document.querySelectorAll('.tk-section')].find(s => s.dataset.state === 'backlog').querySelector('.tk-fold')?.getAttribute('aria-expanded') === 'false' && document.querySelector('.tk-section[data-state=backlog] .tk-fold').click()")
    pills = await page.js("[...document.querySelectorAll('.tk-item .tk-needs')].map(p => p.closest('.tk-item').dataset.key + ':' + p.textContent)")
    results[f"{t}: only the unready tickets say 'Needs N answers' in the list (the daemon's count)"] = sorted(pills) == ["IN-1:Needs 2 answers", "KA-2:Needs 1 answer", "KA-3:Needs 1 answer"]
    await page.shot(f"list-needs-{theme}-{w}")
    # the board shows it on the cards
    await page.click_text_when(".tk-switch", "button", "Board", "the Board button")
    await page.until("document.querySelectorAll('.tk-column').length === 6", "the board")
    results[f"{t}: the board cards say it too"] = await page.js("[...document.querySelectorAll('.tk-column[data-state=backlog] .tk-needs')].length") == 3
    await page.shot(f"board-needs-{theme}-{w}")
    await page.click_text_when(".tk-switch", "button", "List", "the List button")
    await page.until("document.querySelectorAll('.tk-section').length === 6", "the list again")
    await page.js("if (document.querySelector('.tk-section[data-state=backlog] .tk-fold').getAttribute('aria-expanded') === 'false') document.querySelector('.tk-section[data-state=backlog] .tk-fold').click()")
    # the pane of an unready ticket: the questions and a field; the keyboard opens it
    await page.js("document.querySelector('.tk-item[data-key=KA-2]').focus()")
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("document.querySelector('aside.tk-detail')?.dataset.key === 'KA-2'", "the pane of KA-2")
    block = await page.js("(() => { const b = document.querySelector('.tk-needs-block'); return {head: b.querySelector('.tk-needs-head').textContent, items: [...b.querySelectorAll('li')].map(l => l.dataset.item), why: !!b.querySelector('.tk-needs-why')}; })()")
    results[f"{t}: the pane has the block 'Needs 1 answer' with the daemon's question (done when) and no project question: the ticket has its project"] = block == {"head": "Needs 1 answer", "items": ["doneWhen"], "why": False}
    await page.shot(f"pane-needs-{theme}-{w}")
    results[f"{t}: no horizontal overflow with the pane open"] = await page.js("document.documentElement.scrollWidth <= document.documentElement.clientWidth")
    await type_into(page, "#tk-needs-done", "the cache is under one gig")
    await page.until("!document.querySelector('.tk-needs-block button.primary').disabled", "Answer on")
    await page.js("document.querySelector('.tk-needs-block button.primary').focus()")
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("!document.querySelector('.tk-item[data-key=KA-2] .tk-needs') || document.querySelector('.tk-item[data-key=KA-2] .tk-needs').textContent !== 'Needs 2 answers'", "the answer saved")
    results[f"{t}: answering in place sends one PUT with the done-when lines"] = 'PUT /api/tickets/KA-2 {"doneWhen": ["the cache is under one gig"]}' in calls()
    results[f"{t}: the pill and the block go away when the daemon says ready"] = await page.js("!document.querySelector('.tk-item[data-key=KA-2] .tk-needs') && !document.querySelector('.tk-needs-block')")
    # a ticket in the Inbox that needs a project: the block says why it is not answered there
    await page.click_when(".tk-item[data-key=IN-1]", ".tk-item[data-key=IN-1]")
    await page.until("document.querySelector('aside.tk-detail')?.dataset.key === 'IN-1'", "the pane of IN-1")
    results[f"{t}: a missing project is explained, not asked (a ticket stays in its project)"] = await page.js("(() => { const b = document.querySelector('.tk-needs-block'); return [...b.querySelectorAll('li')].map(l => l.dataset.item).join() === 'project,doneWhen' && b.querySelector('.tk-needs-why').textContent.includes('stays in the project it was made in'); })()")
    await page.shot(f"pane-project-{theme}-{w}")
    await page.click_when("button[aria-label=\"Close the ticket\"]", "button[aria-label=\"Close the ticket\"]")


async def moves(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h} a move before it is ready"
    await env.size(w, h)
    await env.open(theme, hash=HASH, **CFG)
    await page.until("!!document.querySelector('.tk-item')", "the rows")
    await page.js("if (document.querySelector('.tk-section[data-state=backlog] .tk-fold').getAttribute('aria-expanded') === 'false') document.querySelector('.tk-section[data-state=backlog] .tk-fold').click()")
    # the Move to menu with the keyboard: KA-3 to To do
    await page.js("document.querySelector('.tk-item[data-key=KA-3] .tk-move').focus()")
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("!!document.querySelector('[role=menu]')", "the menu")
    await page.key("ArrowDown", "ArrowDown", 40)
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("document.querySelector('aside.tk-detail')?.dataset.key === 'KA-3'", "the pane opens with the questions")
    results[f"{t}: the move is sent (the daemon decides) and refused as not ready"] = 'PUT /api/tickets/KA-3 {"state": "todo"}' in calls()
    results[f"{t}: the pane opens with the questions headed 'To move it to To do, answer:', and no error text"] = await page.js("document.querySelector('.tk-needs-head').textContent") == "To move it to To do, answer:" and await page.js("!document.querySelector('.tk-error')")
    results[f"{t}: the ticket did not move"] = await page.js("document.querySelector('.tk-item[data-key=KA-3]').dataset.state") == "backlog"
    await page.shot(f"move-refused-{theme}-{w}")
    await type_into(page, "#tk-needs-done", "it moves")
    await page.click_when(".tk-needs-block button.primary", ".tk-needs-block button.primary")
    await page.until("document.querySelector('.tk-item[data-key=KA-3]')?.dataset.state === 'todo'", "the ticket moved after the answer")
    results[f"{t}: answering sends the lines and the wanted state in one PUT and the ticket moves"] = 'PUT /api/tickets/KA-3 {"state": "todo", "doneWhen": ["it moves"]}' in calls() and not await page.js("!!document.querySelector('.tk-needs-block')")
    # the same by the state select of the pane
    await page.click_when(".tk-item[data-key=IN-1]", ".tk-item[data-key=IN-1]")
    await page.until("document.querySelector('aside.tk-detail')?.dataset.key === 'IN-1'", "the pane of IN-1")
    await dd_set(page, "#tk-state", "todo")
    await page.until("document.querySelector('.tk-needs-head')?.textContent === 'To move it to To do, answer:'", "the questions for the state select")
    results[f"{t}: the state select of the pane shows the questions too, with the project question explained"] = await page.js("!!document.querySelector('.tk-needs-why') && !document.querySelector('.tk-detail .tk-error')")
    await page.click_when("button[aria-label=\"Close the ticket\"]", "button[aria-label=\"Close the ticket\"]")
    # a ticket with no kind works as before and can be given one
    await page.click_when(".tk-item[data-key=KA-1]", ".tk-item[data-key=KA-1]")
    await page.until("document.querySelector('aside.tk-detail')?.dataset.key === 'KA-1'", "the pane of a legacy ticket")
    results[f"{t}: a ticket with no kind shows no pill and no block, and its Kind says 'No kind'"] = await page.js("!document.querySelector('.tk-item[data-key=KA-1] .tk-needs') && !document.querySelector('.tk-needs-block') && document.querySelector('#tk-kind').textContent.includes('No kind')")
    await dd_set(page, "#tk-state", "in_review")
    await page.until("document.querySelector('.tk-item[data-key=KA-1]').dataset.state === 'in_review'", "the legacy state change")
    results[f"{t}: a legacy ticket moves as before"] = 'PUT /api/tickets/KA-1 {"state": "in_review"}' in calls()
    await dd_set(page, "#tk-kind", "machine")
    await page.until("document.querySelector('.tk-needs-head')?.textContent === 'To make it this computer, answer:'", "the kind refused in review")
    results[f"{t}: giving it a kind it is not ready for shows what that kind needs (the daemon's check), not an error"] = await page.js("[...document.querySelectorAll('.tk-needs-block li')].map(l => l.dataset.item).join()") == "doneWhen" and not await page.js("!!document.querySelector('.tk-detail .tk-error')")
    await type_into(page, "#tk-needs-done", "the journal is small")
    await page.click_when(".tk-needs-block button.primary", ".tk-needs-block button.primary")
    await page.until("document.querySelector('#tk-kind').textContent.includes('This computer')", "the kind is set")
    results[f"{t}: answering sends the kind and the lines together and the ticket has its kind"] = 'PUT /api/tickets/KA-1 {"kind": "machine", "doneWhen": ["the journal is small"]}' in calls() and not await page.js("!!document.querySelector('.tk-needs-block')")
    await page.shot(f"kind-given-{theme}-{w}")
    await page.click_when("button[aria-label=\"Close the ticket\"]", "button[aria-label=\"Close the ticket\"]")
    await page.click_when(".tk-item[data-key=KA-4]", ".tk-item[data-key=KA-4]")
    await page.until("document.querySelector('aside.tk-detail')?.dataset.key === 'KA-4'", "the pane of KA-4")
    await dd_set(page, "#tk-kind", "note")
    await page.until("document.querySelector('#tk-kind').textContent.includes('A note')", "a note kind")
    results[f"{t}: a legacy ticket becomes a note at once (a note needs nothing)"] = 'PUT /api/tickets/KA-4 {"kind": "note"}' in calls() and not await page.js("!!document.querySelector('.tk-needs-block')")


QUESTION_CARD = {"requestId": "q1", "sessionId": "s1", "callId": "c1", "tool": "ask_owner", "kind": "question", "summary": "Ask owner", "reason": "The agent asks you a question and waits for your answer.",
                 "risk": "low", "privileged": False, "canRemember": False, "destructive": False, "ruleKey": "ask_owner",
                 "input": {"questions": [{"question": "Which project is it for?", "header": "Project", "multiSelect": False, "options":
                     [{"label": n, "description": "", "preview": ""} for n in ["KAgent", "ZCode", "Web UI", "Dotfiles", "Notes", "Photos", "Tickets", "Budget", "Garden", "Recipes"]]
                     + [{"label": "This computer", "description": "work on this computer, in no project", "preview": ""}, {"label": "Later", "description": "do not add it now", "preview": ""}]}]}}


async def chat_card(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h} chat card"
    await env.size(w, h)
    await env.open(theme, approvals=[QUESTION_CARD], **{k: v for k, v in CFG.items() if k != "tickets"})
    await page.until("!!document.querySelector('.question-card')", "the card")
    info = await page.js("(() => { const c = document.querySelector('.question-card'); return {head: c.querySelector('.question-header').textContent, options: [...c.querySelectorAll('.q-option .q-label')].map(l => l.textContent), other: !!c.querySelector('input.q-other')}; })()")
    results[f"{t}: the ticket card shows the registry, This computer and Later as options and a free answer"] = info["head"] == "Project" and info["options"][-2:] == ["This computer", "Later"] and len(info["options"]) == 12 and info["other"]
    results[f"{t}: the card does not overflow"] = await page.js("(() => { const c = document.querySelector('.question-card'); const e = document.documentElement; return c.scrollWidth <= c.clientWidth && e.scrollWidth <= e.clientWidth; })()")
    await page.js("document.querySelector('.q-option').focus()")
    await page.key("Enter", "Enter", 13, text="\r")
    results[f"{t}: an option is picked with the keyboard"] = await page.js("document.querySelector('.q-option').classList.contains('picked')")
    await page.shot(f"chat-card-{theme}-{w}")


async def main():
    results = {}
    async with Env("kagent-interview", SHOTS) as env:
        for theme in ("dark", "light"):
            for w, h in ((1200, 820), (360, 740)):
                await panel(env, results, theme, w, h)
                await needs(env, results, theme, w, h)
                await moves(env, results, theme, w, h)
                await chat_card(env, results, theme, w, h)
        # The refusals the checks cause on purpose are logged by the browser as failed loads.
        errors = [e for e in env.page.errors if not ("/api/tickets" in e and "status of 400" in e)]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
