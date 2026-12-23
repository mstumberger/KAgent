#!/usr/bin/env python3
"""Tickets (tickets.md section 6): the sidebar entry, the list, the board, Mine now, the filters, quick add, the detail pane, and the
desk's plan with Plan, Go, Ask for changes and Drop (factory.md section 5.9) in dark and light at 1200x820 and 360x740.

The mock and the page driver are picker_web_lib.py (its tickets routes). Dark and light at 1200x820, and 700x500 for the narrow
layout; screenshots go to /tmp/kagent-v003-tickets-shots/. Run from the repo root with KAGENT_DIST set to a build of web/
(`npx vite build --outDir <dir>`)."""
import tempfile
import asyncio, json, sys
import picker_web_lib as lib
from picker_web_lib import dd_set, dd_values, Env, calls, report, ticket

P1, P2 = "/home/me/code/kagent", "/home/me/code/web-ui"
PROJECTS = [{"id": "inbox", "path": None, "name": "Inbox", "prefix": "IN", "count": 1}, {"id": "kagent-1", "path": P1, "name": "kagent", "prefix": "KA", "count": 6}, {"id": "web-ui-1", "path": P2, "name": "web-ui", "prefix": "WU", "count": 1}]
TICKETS = [
    ticket("KA-1", "Fix the overlay focus", "in_progress", priority="high", labels=["ui"], assignee="owner", description="The **overlay** loses focus.", doneWhen=["focus stays after a click"]),
    ticket("KA-2", "Review the usage card", "in_review", priority="medium", labels=["ui", "usage"]),
    ticket("KA-3", "Write the release notes", "todo", labels=["docs"], outOfLine=[
        {"id": "KA-1:state", "source": "KA-1", "kind": "state", "what": "state: todo -> dropped", "at": "2026-11-28T09:30:00Z"},
        {"id": "KA-1:scope", "source": "KA-1", "kind": "scope", "what": "title, description changed", "at": "2026-11-28T09:40:00Z"}]),
    ticket("KA-4", "Think about the plasmoid", "backlog", priority="low"),
    ticket("KA-5", "Ship v0.0.2", "done"),
    ticket("KA-6", "Old idea", "dropped"),
    ticket("WU-1", "Dark theme for the web UI", "todo", project=P2, labels=["ui"]),
    ticket("IN-1", "Renew the certificate", "todo", project=None, priority="urgent"),
]
CFG = dict(tickets=TICKETS, ticket_projects=PROJECTS, projects=[{"path": P1, "name": "kagent", "agentsMd": True}, {"path": P2, "name": "web-ui", "agentsMd": False}], dirs={P1, P2},
           sessions={"s1": {"title": "Chat", "updatedAt": "2026-11-28T09:00:00Z"}})
RELATED = {"KA-1": {"key": "KA-1", "truncated": True, "related": [
    {"kind": "ticket", "id": "KA-2", "title": "Review the usage card", "state": "in_review", "why": ["its child", "shares words: overlay, focus, click"], "score": 8},
    {"kind": "run", "id": "run_1", "title": "Fix the loop", "state": "working", "why": ["this is the run's ticket"], "score": 5},
    {"kind": "conversation", "id": "s1", "title": "Chat about focus", "why": ["linked on this ticket"], "score": 5},
    {"kind": "change", "id": "c1", "title": "edit_file src/focus.rs", "why": ["made in a linked conversation"], "score": 4}]}}
CFG["ticket_related"] = RELATED
HASH = "&view=tickets"
ROWS = "[...document.querySelectorAll('.tk-item')].map(r => r.dataset.key)"
SHOW = {"in_progress": "KA-1", "in_review": "KA-2"}


async def drag(page, key, state):
    """A drag of a card to a column: the events a browser sends, with one DataTransfer."""
    await page.js(f"""(() => {{
      const dt = new DataTransfer(), card = document.querySelector('.tk-item[data-key="{key}"]'), col = document.querySelector('.tk-column[data-state="{state}"]');
      const fire = (el, type) => el.dispatchEvent(new DragEvent(type, {{bubbles: true, cancelable: true, dataTransfer: dt}}));
      fire(card, 'dragstart'); fire(col, 'dragenter'); fire(col, 'dragover'); fire(col, 'drop'); fire(card, 'dragend');
    }})()""")


async def checks(env, results, theme):
    page = env.page
    t = f"{theme} 1200x820"
    await env.size(1200, 820)
    await env.open(theme, hash=HASH, **CFG)
    await page.until("!!document.querySelector('.tickets')", "the tickets view")
    # --- the sidebar entry
    entries = await page.js("[...document.querySelectorAll('.sb-nav-item')].map(b => b.textContent.trim())")
    results[f"{t}: the sidebar has the entry Tickets after Tasks (then Time, then Runs)"] = entries[entries.index("Tasks") + 1: entries.index("Tasks") + 4] == ["Tickets", "Time", "Runs"]
    results[f"{t}: the entry is the current page and the view says Tickets"] = await page.js("document.querySelector('.sb-nav-item[aria-current=page]').textContent.trim()") == "Tickets" and await page.js("document.querySelector('.tk-head h2').textContent") == "Tickets"
    # --- the list
    await page.until("document.querySelectorAll('.tk-item').length >= 6", "the rows")
    sections = await page.js("[...document.querySelectorAll('.tk-section')].map(s => s.dataset.state + ':' + s.querySelector('.tk-count').textContent)")
    results[f"{t}: the list groups by state: in progress, in review, to do, backlog, done, dropped, with counts"] = sections == ["in_progress:1", "in_review:1", "todo:3", "backlog:1", "done:1", "dropped:1"]
    results[f"{t}: done and dropped start folded (their rows are not drawn), the others show their rows"] = await page.js(ROWS) == ["KA-1", "KA-2", "IN-1", "KA-3", "WU-1", "KA-4"]
    results[f"{t}: a section is ordered urgent first (IN-1 before KA-3)"] = await page.js("[...document.querySelectorAll('.tk-section[data-state=todo] .tk-item')].map(r => r.dataset.key).join()") == "IN-1,KA-3,WU-1"
    row = await page.js("(() => { const r = document.querySelector('.tk-item[data-key=KA-1]'); return {key: r.querySelector('.tk-key').textContent, title: r.querySelector('.tk-title').textContent, pri: r.querySelector('.tk-pri').textContent, labels: [...r.querySelectorAll('.tk-label')].map(l => l.textContent), project: r.querySelector('.tk-project').textContent, mine: !!r.querySelector('.tk-assignee')}; })()")
    results[f"{t}: a row shows key, title, priority, labels, the project name (all projects) and the assignee"] = row == {"key": "KA-1", "title": "Fix the overlay focus", "pri": "High", "labels": ["ui"], "project": "kagent", "mine": True}
    await page.click_when(".tk-section[data-state=done] .tk-fold", ".tk-section[data-state=done] .tk-fold")
    await page.until("!!document.querySelector('.tk-item[data-key=KA-5]')", "the done section opens")
    results[f"{t}: a folded section opens on a click (aria-expanded)"] = await page.js("document.querySelector('.tk-section[data-state=done] .tk-fold').getAttribute('aria-expanded')") == "true"
    await page.shot(f"list-{theme}")
    # --- quick add
    await page.js("""(() => { const i = document.querySelector('.tk-section[data-state=todo] .tk-quick input'); i.focus(); })()""")
    await page.js("""(() => { const i = document.querySelector('.tk-section[data-state=todo] .tk-quick input'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, 'Back up the keys'); i.dispatchEvent(new Event('input', {bubbles: true})); })()""")
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("!!document.querySelector('.tk-item[data-key=IN-2]')", "the quick-added ticket")
    results[f"{t}: quick add in a section posts the title and the state (all projects: the Inbox) and the ticket appears"] = 'POST /api/tickets {"title": "Back up the keys", "state": "todo", "project": null}' in calls()
    results[f"{t}: the quick-add input is empty again and announces to a screen reader"] = await page.js("document.querySelector('.tk-section[data-state=todo] .tk-quick input').value") == "" and "IN-2 added to To do" in await page.js("document.querySelector('.tk-live').textContent")
    await page.js("""(() => { const i = document.querySelector('.tk-section[data-state=todo] .tk-quick input'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, 'x'.repeat(201)); i.dispatchEvent(new Event('input', {bubbles: true})); i.focus(); })()""")
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("!!document.querySelector('.tk-quick .tk-error')", "the refusal")
    results[f"{t}: a refusal of the daemon is shown under the input and nothing is added"] = "title: 1 to 200 characters (it has 201)" in await page.js("document.querySelector('.tk-quick .tk-error').textContent") and "IN-3" not in await page.js(ROWS)
    # --- the c key
    await page.js("document.activeElement.blur(); document.body.focus()")
    await page.key("c", "KeyC", 67, text="c")
    await page.until("!!document.querySelector('form.tk-new')", "the new ticket bar")
    results[f"{t}: the c key opens the new ticket panel with its first choice focused (the kind is asked first, factory.md section 8.4)"] = await page.js("document.activeElement === document.querySelector('form.tk-new .tk-kind input')")
    await page.key("Escape", "Escape", 27)
    results[f"{t}: Escape closes the panel"] = await page.js("!document.querySelector('form.tk-new')")
    await page.click_when(".tk-head .primary", ".tk-head .primary")
    await page.click_when("form.tk-new .tk-kind input[value=note]", "form.tk-new .tk-kind input[value=note]")
    await page.until("!!document.querySelector('#tk-new-title')", "the title of a note")
    await page.js("""(() => { const i = document.querySelector('#tk-new-title'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, 'Typed with c'); i.dispatchEvent(new Event('input', {bubbles: true})); i.focus(); })()""")
    await page.until("!document.querySelector('form.tk-new button.primary').disabled", "Create on once the daemon says ready")
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("!document.querySelector('form.tk-new') && !!document.querySelector('.tk-item[data-key=IN-3]')", "the ticket of the panel")
    results[f"{t}: Enter in the title makes the ticket (a note: kind first) and closes the panel"] = 'POST /api/tickets {"title": "Typed with c", "state": "todo", "project": null, "kind": "note"}' in calls()
    # --- Mine now
    await page.click_text_when(".tk-switch", "button", "Mine now", "the Mine now button")
    await page.until("document.querySelectorAll('.tk-section').length === 2", "Mine now")
    results[f"{t}: Mine now shows only in progress and in review"] = await page.js(ROWS) == ["KA-1", "KA-2"] and await page.js("[...document.querySelectorAll('.tk-section')].map(s => s.dataset.state).join()") == "in_progress,in_review"
    await page.shot(f"mine-{theme}")
    # --- the board
    await page.click_text_when(".tk-switch", "button", "Board", "the Board button")
    await page.until("document.querySelectorAll('.tk-column').length === 6", "the board")
    cols = await page.js("[...document.querySelectorAll('.tk-column')].map(c => c.dataset.state + ':' + c.querySelector('.tk-count').textContent)")
    results[f"{t}: the board has a column per state, with counts"] = cols == ["backlog:1", "todo:5", "in_progress:1", "in_review:1", "done:1", "dropped:1"]
    results[f"{t}: every column has a quick-add input"] = await page.js("document.querySelectorAll('.tk-column .tk-quick input').length") == 6
    await page.shot(f"board-{theme}")
    await drag(page, "KA-3", "in_progress")
    await page.until("!!document.querySelector('.tk-column[data-state=in_progress] .tk-item[data-key=KA-3]')", "the dropped card")
    results[f"{t}: dragging a card to a column changes its state with one PUT and the card moves"] = 'PUT /api/tickets/KA-3 {"state": "in_progress"}' in calls()
    results[f"{t}: the move is announced"] = "KA-3 moved to In progress" in await page.js("document.querySelector('.tk-live').textContent")
    # keyboard: the Move to menu
    await page.js("document.querySelector('.tk-item[data-key=KA-4] .tk-move').focus()")
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("!!document.querySelector('[role=menu]')", "the move menu")
    items = await page.js("[...document.querySelectorAll('[role=menuitem], [role=menuitemradio]')].map(i => i.textContent.trim())")
    results[f"{t}: the Move to menu lists the six states (keyboard: Enter on the card's button)"] = [i for i in items] == ["Backlog", "To do", "In progress", "In review", "Done", "Dropped"]
    await page.key("Escape", "Escape", 27)
    results[f"{t}: Escape closes the menu and the focus returns to the button"] = await page.js("!document.querySelector('[role=menu]') && document.activeElement === document.querySelector('.tk-item[data-key=KA-4] .tk-move')")
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("!!document.querySelector('[role=menu]')", "the menu again")
    await page.key("ArrowDown", "ArrowDown", 40)
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("!!document.querySelector('.tk-column[data-state=todo] .tk-item[data-key=KA-4]')", "the card moved by the menu")
    results[f"{t}: Arrow Down and Enter pick a state: KA-4 goes to To do"] = 'PUT /api/tickets/KA-4 {"state": "todo"}' in calls()
    await page.js("document.querySelector('.tk-item[data-key=KA-4]').focus()")
    await page.key("]", "BracketRight", 221, text="]")
    await page.until("!!document.querySelector('.tk-column[data-state=in_progress] .tk-item[data-key=KA-4]')", "the card moved by ]")
    results[f"{t}: the key ] moves a focused card to the next state"] = 'PUT /api/tickets/KA-4 {"state": "in_progress"}' in calls()
    # --- the filters
    await page.click_text_when(".tk-switch", "button", "List", "the List button")
    await page.until("document.querySelectorAll('.tk-section').length === 6", "the list again")
    await dd_set(page, ".dd-trigger[aria-label=Project]", "/home/me/code/web-ui")
    await page.until("document.querySelectorAll('.tk-item').length === 1", "the project filter")
    results[f"{t}: the project filter shows that project's tickets and no project name on the rows"] = await page.js(ROWS) == ["WU-1"] and await page.js("!document.querySelector('.tk-project')")
    await dd_set(page, ".dd-trigger[aria-label=Project]", "inbox")
    await page.until("!!document.querySelector('.tk-item[data-key=IN-1]')", "the Inbox filter")
    results[f"{t}: the Inbox filter shows the tickets without a project"] = (await page.js(ROWS)).count("IN-1") == 1 and all(k.startswith("IN") for k in await page.js(ROWS))
    await dd_set(page, ".dd-trigger[aria-label=Project]", "")
    await dd_set(page, ".dd-trigger[aria-label=Label]", "usage")
    await page.until("document.querySelectorAll('.tk-item').length === 1", "the label filter")
    results[f"{t}: the label filter lists the labels of all tickets and filters"] = await page.js(ROWS) == ["KA-2"] and "usage" in await dd_values(page, ".dd-trigger[aria-label=Label]")
    await dd_set(page, ".dd-trigger[aria-label=Label]", "")
    await page.js("(() => { const i = document.querySelector('input[aria-label=\"Filter tickets\"]'); const s2 = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; s2.call(i, 'certificate'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await page.until("document.querySelectorAll('.tk-item').length === 1", "the text filter")
    results[f"{t}: the text filter reads the title (any case)"] = await page.js(ROWS) == ["IN-1"]
    await page.js("(() => { const i = document.querySelector('input[aria-label=\"Filter tickets\"]'); const s2 = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; s2.call(i, 'overlay'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await page.until("document.querySelectorAll('.tk-item').length === 1", "the text filter on the description")
    results[f"{t}: and the description"] = await page.js(ROWS) == ["KA-1"]
    await page.js("(() => { const i = document.querySelector('input[aria-label=\"Filter tickets\"]'); const s2 = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; s2.call(i, ''); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    # --- the detail pane
    await page.until("document.querySelectorAll('.tk-item').length >= 6", "all rows again")
    await page.click_when(".tk-item[data-key=KA-1]", ".tk-item[data-key=KA-1]")
    await page.until("!!document.querySelector('aside.tk-detail')", "the detail pane")
    d = await page.js("(() => { const a = document.querySelector('aside.tk-detail'); return {head: a.querySelector('h3').textContent, project: a.querySelector('.tk-project').textContent, title: a.querySelector('#tk-title').value, state: a.querySelector('#tk-state').value, pri: a.querySelector('#tk-priority').value, assignee: a.querySelector('#tk-assignee').value, desc: a.querySelector('#tk-description').value, preview: a.querySelector('.tk-preview').textContent, done: a.querySelector('#tk-done').value, labels: [...a.querySelectorAll('.tk-chips .tk-label')].map(l => l.textContent.trim()), history: a.querySelectorAll('.tk-history li').length}; })()")
    # --- related work (section 11): opening KA-1 asks for it, and each item shows its kind, title and why
    await page.until("!!document.querySelector('.tk-related li')", "the related work")
    rel = await page.js("[...document.querySelectorAll('.tk-related li')].map(l => l.dataset.kind + ':' + l.dataset.id + ':' + l.querySelector('.tk-why').textContent)")
    results[f"{t}: the pane lists the related work, one item per match, with why"] = rel == ["ticket:KA-2:its child; shares words: overlay, focus, click", "run:run_1:this is the run's ticket", "conversation:s1:linked on this ticket", "change:c1:made in a linked conversation"]
    results[f"{t}: a cut list says so in its heading"] = "not all shown" in await page.js("document.querySelector('.tk-related > span').textContent")
    results[f"{t}: related work is read with a GET and never written"] = "GET /api/tickets/KA-1/related" in calls() and not any("related" in c and not c.startswith("GET") for c in calls())
    results[f"{t}: a click opens the detail pane with every field"] = d == {"head": "KA-1", "project": "kagent", "title": "Fix the overlay focus", "state": "in_progress", "pri": "high", "assignee": "owner", "desc": "The **overlay** loses focus.", "preview": "The overlay loses focus.", "done": "focus stays after a click", "labels": ["ui"], "history": 1}
    await page.shot(f"detail-{theme}")
    # a field saves on blur, one PUT
    await page.js("""(() => { const i = document.querySelector('#tk-title'); i.focus(); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, 'Fix the overlay focus loss'); i.dispatchEvent(new Event('input', {bubbles: true})); i.blur(); })()""")
    await page.until("!!document.querySelector('.tk-item[data-key=KA-1]') && document.querySelector('.tk-item[data-key=KA-1] .tk-title').textContent === 'Fix the overlay focus loss'", "the saved title")
    results[f"{t}: the title is saved when the focus leaves it, with one PUT carrying only that field"] = 'PUT /api/tickets/KA-1 {"title": "Fix the overlay focus loss"}' in calls()
    await dd_set(page, "#tk-state", "in_review")
    await page.until("document.querySelector('.tk-item[data-key=KA-1]').dataset.state === 'in_review'", "the state saved")
    results[f"{t}: the state select saves at once and the row moves section"] = 'PUT /api/tickets/KA-1 {"state": "in_review"}' in calls()
    await page.js("""(() => { const i = document.querySelector('input[aria-label="Add a label"]'); i.focus(); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, 'bug'); i.dispatchEvent(new Event('input', {bubbles: true})); })()""")
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("[...document.querySelectorAll('.tk-detail .tk-chips .tk-label')].length === 2", "the label")
    results[f"{t}: Enter in the label field adds a label (the whole list is sent)"] = 'PUT /api/tickets/KA-1 {"labels": ["ui", "bug"]}' in calls()
    await page.click_when(".tk-detail button[aria-label=\"Remove label ui\"]", ".tk-detail button[aria-label=\"Remove label ui\"]")
    await page.until("[...document.querySelectorAll('.tk-detail .tk-chips .tk-label')].length === 1", "the label removed")
    results[f"{t}: a label is removed with its button"] = 'PUT /api/tickets/KA-1 {"labels": ["bug"]}' in calls()
    await page.js("""(() => { const i = document.querySelector('input[aria-label="Add a note"]'); i.focus(); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, 'checked on the laptop'); i.dispatchEvent(new Event('input', {bubbles: true})); })()""")
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("!!document.querySelector('.tk-note')", "the note")
    results[f"{t}: a note is added and shown with its author"] = 'PUT /api/tickets/KA-1 {"note": "checked on the laptop"}' in calls() and "owner" in await page.js("document.querySelector('.tk-note').textContent")
    await page.js("""(() => { const i = document.querySelector('input[aria-label="Link value"]'); i.focus(); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, 'master..v0.0.3'); i.dispatchEvent(new Event('input', {bubbles: true})); })()""")
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("!!document.querySelector('.tk-link[data-kind=range]')", "the link")
    results[f"{t}: a git range link is added (kind and value) and listed"] = 'PUT /api/tickets/KA-1 {"links": [{"kind": "range", "value": "master..v0.0.3", "label": ""}]}' in calls()
    hist = await page.js("[...document.querySelectorAll('.tk-history li')].map(l => l.textContent)")
    results[f"{t}: the history lists the changes, newest first, with who"] = len(hist) >= 5 and "owner" in hist[0] and "created" in hist[-1]
    # a refusal shows its message at the top of the pane
    await page.js("""(() => { const i = document.querySelector('#tk-title'); i.focus(); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, ' '); i.dispatchEvent(new Event('input', {bubbles: true})); i.blur(); })()""")
    await page.until("!!document.querySelector('.tk-detail .tk-error')", "the pane refusal")
    results[f"{t}: a refusal of the daemon is shown in the pane as an alert"] = "title: 1 to 200" in await page.js("document.querySelector('.tk-detail .tk-error').textContent") and await page.js("document.querySelector('.tk-detail .tk-error').getAttribute('role')") == "alert"
    # delete asks first
    await page.click_when(".tk-actions button.danger", ".tk-actions button.danger")
    results[f"{t}: Delete asks first and Cancel keeps the ticket"] = "Delete KA-1?" in await page.js("document.querySelector('.tk-actions').textContent")
    await page.click_text_when(".tk-actions", "button", "Cancel", "the Cancel button")
    results[f"{t}: Cancel keeps it"] = not any(c.startswith("DELETE") for c in calls())
    await page.click_when(".tk-actions button.danger", ".tk-actions button.danger")
    await page.click_text_when(".tk-actions", "button", "Delete", "the Delete button")
    await page.until("!document.querySelector('aside.tk-detail') && !document.querySelector('.tk-item[data-key=KA-1]')", "the deleted ticket")
    results[f"{t}: Delete removes the ticket and closes the pane"] = "DELETE /api/tickets/KA-1" in calls()
    # the view is remembered
    await page.click_text_when(".tk-switch", "button", "Board", "the Board button")
    await page.send("Page.reload")
    await page.until("!!document.querySelector('.sb-nav-item')", "the window after a reload")
    await page.js("[...document.querySelectorAll('.sb-nav-item')].find(b => b.textContent.trim() === 'Tickets').click()")
    await page.until("!!document.querySelector('.tickets')", "the view after a reload")
    await page.until("document.querySelectorAll('.tk-column').length === 6", "the board after a reload")
    results[f"{t}: the chosen view survives a reload"] = await page.js("document.querySelector('.tk-switch button[aria-pressed=true]').textContent") == "Board"


async def aligning(env, results, theme):
    """Out of line (section 12): the pill in the list and on the card, the block in the pane, Accept and Dismiss, a refusal."""
    page = env.page
    t = f"{theme} 1200x820 out of line"
    await env.size(1200, 820)
    await env.open(theme, hash=HASH, **CFG)
    await page.until("!!document.querySelector('.tk-item[data-key=KA-3]')", "the rows")
    pills = await page.js("[...document.querySelectorAll('.tk-item .tk-ool')].map(p => p.closest('.tk-item').dataset.key + ':' + p.textContent)")
    results[f"{t}: only the ticket with marks has the pill, with the count"] = pills == ["KA-3:Out of line (2)"]
    await page.click_when(".tk-item[data-key=KA-3]", ".tk-item[data-key=KA-3]")
    await page.until("!!document.querySelector('.tk-ool-block')", "the block")
    rows = await page.js("[...document.querySelectorAll('.tk-ool-block li')].map(l => l.dataset.mark + '|' + l.textContent)")
    results[f"{t}: the pane lists each mark with its source and what changed"] = rows[0].startswith("KA-1:state|From KA-1: state: todo -> dropped") and rows[1].startswith("KA-1:scope|From KA-1: title, description changed")
    results[f"{t}: the detail header has the pill too"] = await page.js("document.querySelector('.tk-detail-head .tk-ool').textContent") == "Out of line (2)"
    await page.shot(f"out-of-line-{theme}")
    await page.click_when(".tk-ool-block button[aria-label^=\"Accept the change from KA-1 (state)\"]", ".tk-ool-block button[aria-label^=\"Accept the change from KA-1 (state)\"]")
    await page.until("document.querySelectorAll('.tk-ool-block li').length === 1", "the accepted mark goes")
    results[f"{t}: Accept posts the mark and the action, the mark goes and the note shows"] = 'POST /api/tickets/KA-3/align {"mark": "KA-1:state", "action": "accept"}' in calls() and "Aligned with KA-1" in await page.js("document.querySelector('.tk-note').textContent")
    results[f"{t}: Accept changes no field (no PUT was sent)"] = not any(c.startswith("PUT /api/tickets/KA-3") for c in calls())
    await page.click_when(".tk-ool-block button[aria-label^=\"Dismiss the change from KA-1\"]", ".tk-ool-block button[aria-label^=\"Dismiss the change from KA-1\"]")
    await page.until("!document.querySelector('.tk-ool-block')", "the block is gone with the last mark")
    results[f"{t}: Dismiss posts dismiss and, with no mark left, the block and the pills are gone"] = 'POST /api/tickets/KA-3/align {"mark": "KA-1:scope", "action": "dismiss"}' in calls() and not await page.js("!!document.querySelector('.tk-ool')")
    # the link kind Blocks is offered
    results[f"{t}: the link kinds offered include blocks"] = await dd_values(page, ".dd-trigger[aria-label='Link kind']") == ["range", "commit", "conversation", "url", "blocks"]


SIGNALS = {"signals": [
    {"id": "KA-1:stale:1", "key": "KA-1", "kind": "stale", "what": "no change for 9 days", "at": "2026-12-01T09:00:00Z", "new": True},
    {"id": "KA-5:reopened:2", "key": "KA-5", "kind": "reopened", "what": "reopened from done", "at": "2026-12-02T09:00:00Z", "new": False}],
    "proposals": [
    {"id": "KA-2:priority:medium:high", "key": "KA-2", "kind": "priority", "what": "KA-2 blocks KA-1, which is high: raise KA-2 from medium to high", "from": "medium", "to": "high"},
    {"id": "KA-3:plan:abc", "key": "KA-3", "kind": "plan", "what": "KA-3 changed after its plan: plan it again?"}], "truncated": False}


async def signals(env, results, theme, w, h):
    """Went off (section 15): the signals, the proposals, Accept and Refuse; text of a signal is plain text."""
    page = env.page
    t = f"{theme} {w}x{h} went off"
    await env.size(w, h)
    await env.open(theme, hash=HASH, **dict(CFG, ticket_signals=json.loads(json.dumps(SIGNALS))))
    await page.until("!!document.querySelector('.tk-went')", "the Went off block")
    rows = await page.js("[...document.querySelectorAll('.tk-went li')].map(l => (l.dataset.signal || l.dataset.proposal) + '|' + l.textContent)")
    results[f"{t}: two signals and two proposals, each with its words"] = len(rows) == 4 and rows[0].startswith("stale|KA-1: no change for 9 days") and rows[2].startswith("priority|KA-2 blocks KA-1")
    results[f"{t}: only the new signal is marked new"] = await page.js("document.querySelectorAll('.tk-went-new').length") == 1
    results[f"{t}: the block does not make the page scroll sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"went-off-{theme}-{w}")
    await page.click_text_when(".tk-went li", "button", "KA-1", "the KA-1 button")
    await page.until("!!document.querySelector('aside.tk-detail')", "the ticket of a signal opens")
    await page.click_when("button[aria-label=\"Close the ticket\"]", "button[aria-label=\"Close the ticket\"]")
    await page.click_when(".tk-went button[aria-label^=\"Accept: KA-2\"]", ".tk-went button[aria-label^=\"Accept: KA-2\"]")
    await page.until("document.querySelectorAll('.tk-went li[data-proposal]').length === 1", "the accepted proposal goes")
    results[f"{t}: Accept posts the id and the action once, and the proposal goes"] = 'POST /api/tickets/proposals {"id": "KA-2:priority:medium:high", "action": "accept"}' in calls()
    await page.click_when(".tk-went button[aria-label^=\"Refuse: KA-3\"]", ".tk-went button[aria-label^=\"Refuse: KA-3\"]")
    await page.until("document.querySelectorAll('.tk-went li[data-proposal]').length === 0", "the refused proposal goes")
    results[f"{t}: Refuse posts refuse"] = 'POST /api/tickets/proposals {"id": "KA-3:plan:abc", "action": "refuse"}' in calls()
    results[f"{t}: the signals stay while their facts hold"] = await page.js("document.querySelectorAll('.tk-went li[data-signal]').length") == 2


async def broken_record(env, results, theme):
    """A record that cannot be read is said on the page (tickets.md section 15)."""
    page = env.page
    t = f"{theme} 1200x820 damaged record"
    await env.size(1200, 820)
    await env.open(theme, hash=HASH, **dict(CFG, ticket_signals={"signals": [], "proposals": [], "truncated": False, "recordBroken": True}))
    await page.until("!!document.querySelector('.tk-went')", "the block with only the damaged record")
    results[f"{t}: the page says the record cannot be read, what that means, and that setting it aside deletes nothing"] = await page.js("(() => { const e = document.querySelector('.tk-went [data-broken=record]'); return !!e && e.textContent.includes('cannot be read') && e.textContent.includes('`do` starts nothing') && e.textContent.includes('ticket-signals.json') && e.textContent.includes('nothing is deleted'); })()")
    await page.shot(f"went-off-broken-{theme}")
    await page.click_text_when(".tk-went [data-broken=record]", "button", "Set it aside", "the Set it aside button")
    await page.until("!document.querySelector('.tk-went [data-broken=record]')", "the damaged record is set aside")
    said = await page.js("(document.querySelector('.tk-went [data-aside=record]') || {}).textContent || ''")
    results[f"{t}: Set it aside posts once, the warning goes and the new name is said"] = calls().count('POST /api/tickets/signals/set-aside {}') == 1 and 'ticket-signals.json.damaged-' in said


async def worker_signals(env, results, theme, w, h):
    """The signals of a worker (tickets.md section 15.1): a mark per signal with its words, shown as plain text, and the block alone."""
    page = env.page
    t = f"{theme} {w}x{h} worker signals"
    await env.size(w, h)
    ws = [
        {"key": "KA-1", "worker": "w1", "kind": "silent", "what": "no activity for 12 minutes", "at": "2026-12-23T09:00:00Z"},
        {"key": "KA-1", "worker": "w1", "kind": "looping", "what": "the same call of <img src=x onerror=window.__pwned=1> 5 times in a row", "at": "2026-12-23T09:01:00Z"},
        {"key": "KA-5", "worker": "w2", "kind": "steered_ignored", "what": "your note 7 minutes ago: no step since", "at": "2026-12-23T09:02:00Z"}]
    await env.open(theme, hash=HASH, **dict(CFG, ticket_signals={"signals": [], "proposals": [], "truncated": False, "workerSignals": ws}))
    await page.until("!!document.querySelector('.tk-went')", "the block with only worker signals")
    rows = await page.js("[...document.querySelectorAll('.tk-went li[data-worker-signal]')].map(l => l.dataset.workerSignal + '|' + l.textContent)")
    results[f"{t}: one mark per worker signal, with its kind and words"] = len(rows) == 3 and rows[0].startswith("silent|KA-1: worker no activity for 12 minutes") and rows[2].startswith("steered_ignored|KA-5:")
    results[f"{t}: the words are text, never HTML"] = await page.js("document.querySelectorAll('.tk-went img').length") == 0 and await page.js("window.__pwned === undefined") and "<img" in rows[1]
    await page.shot(f"worker-signals-{theme}-{w}")
    await page.js("[...document.querySelectorAll('.tk-went li[data-worker-signal] button')].find(b => b.textContent === 'KA-1').click()")
    await page.until("!!document.querySelector('aside.tk-detail')", "the ticket of a worker signal opens")


async def narrow(env, results, theme):
    page = env.page
    t = f"{theme} 700x500"
    await env.size(700, 500)
    await env.open(theme, hash=HASH, **CFG)
    await page.until("document.querySelectorAll('.tk-item').length >= 6", "the rows at 700x500")
    results[f"{t}: the list has no horizontal page scroll"] = await page.js("document.documentElement.scrollWidth <= innerWidth && document.body.scrollWidth <= innerWidth")
    await page.shot(f"list-narrow-{theme}")
    await page.click_when(".tk-item[data-key=KA-1]", ".tk-item[data-key=KA-1]")
    await page.until("!!document.querySelector('aside.tk-detail')", "the pane at 700x500")
    box = await page.js("(() => { const r = document.querySelector('aside.tk-detail').getBoundingClientRect(), m = document.querySelector('.tickets').getBoundingClientRect(); return {covers: Math.abs(r.width - m.width) < 2 && Math.abs(r.height - m.height) < 2, scroll: document.documentElement.scrollWidth <= innerWidth}; })()")
    results[f"{t}: the detail pane takes the whole view and the page does not scroll sideways"] = box["covers"] and box["scroll"]
    await page.shot(f"detail-narrow-{theme}")
    await page.click_when("button[aria-label=\"Close the ticket\"]", "button[aria-label=\"Close the ticket\"]")
    results[f"{t}: Close goes back to the list"] = await page.js("!document.querySelector('aside.tk-detail') && !!document.querySelector('.tk-item')")
    await page.click_text_when(".tk-switch", "button", "Board", "the Board button")
    await page.until("document.querySelectorAll('.tk-column').length === 6", "the board at 700x500")
    results[f"{t}: the board scrolls inside the view, not the page"] = await page.js("document.documentElement.scrollWidth <= innerWidth && document.querySelector('.tk-main').scrollWidth > document.querySelector('.tk-main').clientWidth")
    await page.shot(f"board-narrow-{theme}")


PLAN = "## Plan\n1. Add `tests/parser.rs` with **three** cases.\n2. Run `cargo test parser`.\n\n<img src=x onerror=\"window.__owned=1\"><script>window.__owned=2</script>\n\n- risk: none"


REPORT = "## Found\nThe journal holds **40 GB** in `/var/log/journal` (disk_info, journal).\n\n## Recommended\nVacuum the journal to 1 GB.\n\n<img src=x onerror=\"window.__owned=3\">"


def desk_views():
    """Fresh views each time: the mock changes them on Plan, Go, Ask for changes and Drop."""
    base = {"round": 1, "reason": "", "planRun": "s1", "buildRun": None, "security": False, "securityPaths": [], "plan": None, "planHash": None, "stale": False, "autoPlan": True, "canPlan": False, "canGo": False, "planBlocked": None, "build": "single", "teamWorkflow": "team-ticket"}
    return {
        "KA-7": dict(base, key="KA-7", kind="project", phase="planned", plan=PLAN, planHash="h7", canGo=True, canPlan=True),
        "KA-8": dict(base, key="KA-8", kind="machine", phase="planned", research=True, canPlan=True, planRun="s8", plan=REPORT, planHash="h8"),
        "KA-9": dict(base, key="KA-9", kind="self", phase="planned", plan="Change `crates/kagentd/src/agent_api/door.rs`.", planHash="h9", stale=True, canPlan=True, security=True, securityPaths=["crates/kagentd/src/agent_api/door.rs"]),
        "KA-10": dict(base, key="KA-10", kind="project", phase="failed", reason="The plan run stopped: Claude Code's usage limit is reached (usage limit reached: resets at 5pm).", canPlan=True),
        "KA-12": dict(base, key="KA-12", kind="self", phase="planned", plan="Change `crates/kagentd/src/tickets/desk/go.rs`.", planHash="h12", canGo=True, security=True, securityPaths=["crates/kagentd/src/tickets/desk/go.rs"], build="team", ticketBuild="team"),
        "KA-13": dict(base, key="KA-13", kind="self", phase="building", plan="## Plan\n1. Add built.txt.", planHash="h13", buildRun="run_s13", security=True, securityPaths=["crates/kagentd/src/agent_api/x.rs"],
                      afterBuild={"run": "run_s13", "paths": ["crates/kagentd/src/agent_api/x.rs"], "outside": [], "planNamed": False, "at": "2026-12-19T09:00:00Z"}),
        "KA-14": dict(base, key="KA-14", kind="self", phase="planned", plan="## Plan\n1. Add built.txt.", planHash="h14", canGo=True, ticketBuild="team"),
    }


DESK_TICKETS = [
    ticket("KA-7", "Add a parser test", "in_review", kind="project", ready=True, doneWhen=["cargo test parser passes"]),
    ticket("KA-8", "Clean the journal", "todo", project=None, kind="machine", ready=True, doneWhen=["the journal is under 1 GB"]),
    ticket("KA-9", "Tighten the agent door", "in_review", kind="self", ready=True, labels=["self", "security"], doneWhen=["the walk passes"]),
    ticket("KA-10", "Speed up the list", "todo", kind="project", ready=True, doneWhen=["the list draws in 16 ms"]),
    ticket("KA-11", "Buy milk", "todo", kind="note", ready=True),
    ticket("KA-12", "Let voice say go", "in_review", kind="self", ready=True, labels=["self", "security"], doneWhen=["the go tests pass"]),
    ticket("KA-13", "Add a small file", "in_review", kind="self", ready=True, labels=["self", "security"], doneWhen=["the file is there"]),
    ticket("KA-14", "Stop the looping start", "in_review", kind="self", ready=True, labels=["self", "from-review"], doneWhen=["one start"]),
]


async def self_desk(env, results, theme, w, h):
    """A self ticket (factory.md sections 10.6 and 10.8): who builds it is kept on the ticket; a security ticket is built by Claude Code
    alone; the check after a self build is said first, above the plan."""
    page = env.page
    t = f"{theme} {w}x{h} self"
    await env.size(w, h)
    await env.open(theme, hash=HASH, **dict(CFG, tickets=DESK_TICKETS, ticket_desk=desk_views()))
    open_ = lambda key: page.js(f"document.querySelector('.tk-item[data-key={key}]').click()")
    trigger = "document.querySelector('.tk-desk-build .dd-trigger')"
    # The ticket's own choice presets the dropdown, and a change is kept on the ticket at once.
    await page.until("!!document.querySelector('.tk-item[data-key=KA-14]')", "the rows")
    await open_("KA-14")
    await page.until("document.querySelector('aside.tk-detail')?.dataset.key === 'KA-14' && !!document.querySelector('.tk-desk-build .dd-trigger')", "the choice")
    results[f"{t}: the dropdown is preset from the ticket's own choice"] = await page.js(f"{trigger}.querySelector('.dd-value').textContent") == "the team (team-ticket)"
    await page.js(f"{trigger}.dispatchEvent(new MouseEvent('click', {{bubbles: true, detail: 1}}))")
    await page.until("document.querySelectorAll('[role=option]').length === 2", "the options")
    await page.js("document.querySelectorAll('[role=option]')[0].click()")
    await page.until("""document.querySelector('.tk-desk-build .dd-value').textContent === 'Claude Code alone'""", "the new choice")
    await asyncio.sleep(0.3)
    results[f"{t}: a change of who builds it is posted to the ticket's desk"] = 'POST /api/tickets/KA-14/desk/build {"build": "single"}' in calls()
    await page.shot(f"self-choice-{theme}-{w}")
    # A security ticket: Claude Code alone, the dropdown is off, Go sends single whatever the ticket's choice said.
    await page.click_when("button[aria-label=\"Close the ticket\"]", "button[aria-label=\"Close the ticket\"]")
    await page.until("!!document.querySelector('.tk-item[data-key=KA-12]')", "the list")
    await open_("KA-12")
    await page.until("document.querySelector('aside.tk-detail')?.dataset.key === 'KA-12' && !!document.querySelector('.tk-desk-build')", "the security plan")
    sec = await page.js("(() => { const b = document.querySelector('.tk-desk-build'); return {choice: !!b.querySelector('.dd-trigger'), says: b.querySelector('.tk-desk-alone')?.textContent}; })()")
    results[f"{t}: a security ticket is built by Claude Code alone: no choice, and it says so"] = sec == {"choice": False, "says": "Claude Code alone (security)"}
    results[f"{t}: the security plan fits the pane"] = await page.js("(() => { const d = document.querySelector('.tk-desk').getBoundingClientRect(), a = document.querySelector('aside.tk-detail').getBoundingClientRect(); return d.right <= a.right + 1 && document.documentElement.scrollWidth <= innerWidth; })()")
    await page.shot(f"self-security-{theme}-{w}")
    await page.click_text_when(".tk-desk-actions", "button", "Go", "the Go button")
    await page.until("document.querySelector('.tk-desk .tk-phase')?.textContent === 'Building'", "the build")
    results[f"{t}: Go of a security ticket sends Claude Code alone"] = 'POST /api/tickets/KA-12/desk/go {"planHash": "h12", "build": "single"}' in calls()
    # The check after the build: said first, above the plan, as an alert.
    await page.click_when("button[aria-label=\"Close the ticket\"]", "button[aria-label=\"Close the ticket\"]")
    await page.until("!!document.querySelector('.tk-item[data-key=KA-13]')", "the list")
    await open_("KA-13")
    await page.until("document.querySelector('aside.tk-detail')?.dataset.key === 'KA-13' && !!document.querySelector('.tk-after')", "the check after the build")
    after = await page.js("(() => { const a = document.querySelector('.tk-after'); const p = document.querySelector('.tk-plan'); return {flag: a.classList.contains('is-flagged'), role: a.getAttribute('role'), first: !!(a.compareDocumentPosition(p) & Node.DOCUMENT_POSITION_FOLLOWING), text: a.textContent}; })()")
    results[f"{t}: a safety file in the diff is said first, above the plan, as an alert"] = after["flag"] and after["role"] == "alert" and after["first"] and after["text"].startswith("Security: this build changed the safety of the system (crates/kagentd/src/agent_api/x.rs) although its plan named none")
    results[f"{t}: the check fits the pane"] = await page.js("(() => { const d = document.querySelector('.tk-after').getBoundingClientRect(), a = document.querySelector('aside.tk-detail').getBoundingClientRect(); return d.right <= a.right + 1 && document.documentElement.scrollWidth <= innerWidth; })()")
    await page.shot(f"self-after-{theme}-{w}")


async def desk(env, results, theme, w, h):
    """The desk's block in the pane: the plan as safe markdown, Go with the hash, Ask for changes, Drop, Plan, and what waits."""
    page = env.page
    t = f"{theme} {w}x{h} desk"
    await env.size(w, h)
    cfg = dict(CFG, tickets=DESK_TICKETS, ticket_desk=desk_views())
    await env.open(theme, hash=HASH, **cfg)
    await page.until("!!document.querySelector('.tk-item[data-key=KA-7]')", "the rows")
    await page.click_when(".tk-item[data-key=KA-7]", ".tk-item[data-key=KA-7]")
    await page.until("!!document.querySelector('.tk-desk .tk-plan')", "the plan")
    block = await page.js("(() => { const d = document.querySelector('.tk-desk'); return {phase: d.querySelector('.tk-phase').textContent, h2: d.querySelector('.tk-plan h4')?.textContent ?? '', items: d.querySelectorAll('.tk-plan li').length, code: [...d.querySelectorAll('.tk-plan code')].map(c => c.textContent), buttons: [...d.querySelectorAll('.tk-desk-actions button:not(.dd-trigger)')].map(b => b.textContent)}; })()")
    results[f"{t}: the plan is shown as markdown (a heading, a list, code) with the phase"] = block["phase"] == "Plan ready" and block["h2"] == "Plan" and block["items"] >= 3 and "tests/parser.rs" in block["code"]
    results[f"{t}: a planned ticket offers Go, Ask for changes and Drop, not Plan"] = block["buttons"] == ["Go", "Ask for changes", "Drop"]
    safe = await page.js("(() => { const p = document.querySelector('.tk-plan'); return {img: !!p.querySelector('img'), script: !!p.querySelector('script'), owned: window.__owned ?? 0, text: p.textContent.includes('onerror')}; })()")
    results[f"{t}: raw HTML in the plan is text, never an element, and nothing of it ran"] = safe == {"img": False, "script": False, "owned": 0, "text": True}
    box = await page.js("(() => { const d = document.querySelector('.tk-desk').getBoundingClientRect(), a = document.querySelector('aside.tk-detail').getBoundingClientRect(); return d.left >= a.left - 1 && d.right <= a.right + 1 && document.documentElement.scrollWidth <= innerWidth; })()")
    results[f"{t}: the block fits the pane and the page does not scroll sideways"] = box
    await page.shot(f"desk-planned-{theme}-{w}")
    # Ask for changes: a text and Send.
    await page.click_text_when(".tk-desk-actions", "button", "Ask for changes", "the Ask for changes button")
    await page.until("!!document.querySelector('.tk-desk-ask textarea')", "the changes field")
    await page.js("""(() => { const a = document.querySelector('.tk-desk-ask textarea'); const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set; set.call(a, 'use the parser module'); a.dispatchEvent(new Event('input', {bubbles: true})); })()""")
    await page.shot(f"desk-ask-{theme}-{w}")
    await page.click_text_when(".tk-desk-ask", "button", "Send", "the Send button")
    await page.until("document.querySelector('.tk-desk .tk-phase')?.textContent === 'Planning'", "a new round")
    results[f"{t}: Ask for changes posts his words and the block says Planning"] = 'POST /api/tickets/KA-7/desk/changes {"text": "use the parser module"}' in calls() and await page.js("document.querySelector('.tk-desk .tk-by').textContent") == "round 2"
    # Go on a fresh plan: the hash the page shows is sent.
    await env.open(theme, hash=HASH, **dict(cfg, ticket_desk=desk_views()))
    await page.until("!!document.querySelector('.tk-item[data-key=KA-7]')", "the rows again")
    await page.click_when(".tk-item[data-key=KA-7]", ".tk-item[data-key=KA-7]")
    await page.until("!!document.querySelector('.tk-desk .tk-plan')", "the plan again")
    # Beside Go, who builds it (factory.md section 7.1): preset from desk.build, sent with the go.
    trigger = "document.querySelector('.tk-desk-build .dd-trigger')"
    shown = await page.js(f"{trigger}.querySelector('.dd-value').textContent + '|' + {trigger}.getAttribute('aria-label')")
    await page.js(f"{trigger}.dispatchEvent(new MouseEvent('click', {{bubbles: true, detail: 1}}))")
    await page.until("document.querySelectorAll('[role=option]').length === 2", "who can build it")
    options = await page.js("[...document.querySelectorAll('[role=option]')].map(o => o.textContent.trim())")
    results[f"{t}: beside Go the owner picks who builds it, preset from the setting"] = shown == "Claude Code alone|Who builds it" and options == ["Claude Code alone", "the team (team-ticket)"]
    await page.js("document.querySelectorAll('[role=option]')[1].click()")
    results[f"{t}: the choice beside Go fits the pane"] = await page.js("(() => { const d = document.querySelector('.tk-desk-build').getBoundingClientRect(), a = document.querySelector('aside.tk-detail').getBoundingClientRect(); return d.right <= a.right + 1 && document.documentElement.scrollWidth <= innerWidth; })()")
    await page.shot(f"desk-team-{theme}-{w}")
    await page.click_text_when(".tk-desk-actions", "button", "Go", "the Go button")
    await page.until("document.querySelector('.tk-desk .tk-phase')?.textContent === 'Building'", "the build")
    results[f"{t}: Go posts the hash of the plan it shows and the owner's choice, and the block links the build run"] = 'POST /api/tickets/KA-7/desk/go {"planHash": "h7", "build": "team"}' in calls() and await page.js("document.querySelector('.tk-desk a.tk-desk-link').getAttribute('href')") == "/runs/run_b1"
    results[f"{t}: while it builds there is no Go and no Drop"] = await page.js("[...document.querySelectorAll('.tk-desk-actions button')].map(b => b.textContent).join()") == ""
    await page.shot(f"desk-building-{theme}-{w}")
    # A stale plan of a security ticket: no Go, Plan again, the security mark and why.
    await page.click_when("button[aria-label=\"Close the ticket\"]", "button[aria-label=\"Close the ticket\"]")
    await page.until("!!document.querySelector('.tk-item[data-key=KA-9]')", "the list")
    await page.click_when(".tk-item[data-key=KA-9]", ".tk-item[data-key=KA-9]")
    await page.until("document.querySelector('aside.tk-detail')?.dataset.key === 'KA-9' && !!document.querySelector('.tk-desk .tk-plan')", "the stale plan")
    st = await page.js("(() => { const d = document.querySelector('.tk-desk'); return {sec: d.querySelector('.tk-sec')?.textContent, stale: d.textContent.includes('The ticket changed after this plan was made'), go: [...d.querySelectorAll('.tk-desk-actions button')].find(b => b.textContent === 'Go')?.disabled, plan: [...d.querySelectorAll('.tk-desk-actions button')].some(b => b.textContent === 'Plan')}; })()")
    results[f"{t}: a stale plan has Go disabled, offers Plan, and a security ticket is marked"] = st == {"sec": "security", "stale": True, "go": True, "plan": True}
    await page.shot(f"desk-stale-{theme}-{w}")
    await page.click_text_when(".tk-desk-actions", "button", "Plan", "the Plan button")
    await page.until("document.querySelector('.tk-desk .tk-phase')?.textContent === 'Planning'", "planning again")
    results[f"{t}: Plan posts the plan route"] = "POST /api/tickets/KA-9/desk/plan {}" in calls()
    # A failed run says why and offers Plan; Drop asks first.
    await page.click_when("button[aria-label=\"Close the ticket\"]", "button[aria-label=\"Close the ticket\"]")
    await page.until("!!document.querySelector('.tk-item[data-key=KA-10]')", "the list")
    await page.click_when(".tk-item[data-key=KA-10]", ".tk-item[data-key=KA-10]")
    await page.until("document.querySelector('aside.tk-detail')?.dataset.key === 'KA-10' && document.querySelector('.tk-desk .tk-phase')?.textContent === 'No plan'", "the failed plan")
    f = await page.js("(() => { const d = document.querySelector('.tk-desk'); return {reason: d.querySelector('.tk-desk-reason').textContent, buttons: [...d.querySelectorAll('.tk-desk-actions button')].map(b => b.textContent)}; })()")
    results[f"{t}: a limited run says why and offers Plan and Drop"] = "usage limit is reached" in f["reason"] and f["buttons"] == ["Plan", "Drop"]
    await page.shot(f"desk-failed-{theme}-{w}")
    await page.click_text_when(".tk-desk-actions", "button", "Drop", "the Drop button")
    await page.until("[...document.querySelectorAll('.tk-desk-actions button')].some(b => b.textContent === 'Cancel')", "the confirm")
    results[f"{t}: Drop asks first and sends nothing yet"] = not any("KA-10/desk/drop" in c for c in calls())
    await page.js("[...document.querySelectorAll('.tk-desk-actions button.danger')].find(b => b.textContent === 'Drop').click()")
    await page.until("document.querySelector('.tk-desk .tk-phase')?.textContent === 'Dropped'", "dropped")
    results[f"{t}: Drop posts the drop route"] = "POST /api/tickets/KA-10/desk/drop {}" in calls()
    # A machine ticket gets its research back (factory.md section 5.12): the report, no Go, no Ask for changes; a note has no block.
    await page.click_when("button[aria-label=\"Close the ticket\"]", "button[aria-label=\"Close the ticket\"]")
    await page.until("!!document.querySelector('.tk-item[data-key=KA-8]')", "the list")
    await page.click_when(".tk-item[data-key=KA-8]", ".tk-item[data-key=KA-8]")
    await page.until("document.querySelector('aside.tk-detail')?.dataset.key === 'KA-8' && document.querySelector('.tk-desk .tk-phase')?.textContent === 'Report ready'", "the research block")
    m = await page.js("(() => { const d = document.querySelector('.tk-desk'); return {label: d.getAttribute('aria-label'), head: d.querySelector(':scope > span').textContent, note: d.querySelector('.tk-desk-note')?.textContent || '', report: d.querySelector('.tk-plan[aria-label=\"The report\"] strong')?.textContent, link: d.querySelector('.tk-desk-link')?.textContent, buttons: [...d.querySelectorAll('.tk-desk-actions button')].map(b => b.textContent), wide: d.scrollWidth <= d.clientWidth + 1}; })()")
    results[f"{t}: a machine ticket shows its research report with Research again and Drop, and no Go or Ask for changes"] = m["label"] == "Research" and m["head"] == "Research" and m["report"] == "40 GB" and m["link"] == "research run" and m["buttons"] == ["Research again", "Drop"] and m["wide"]
    results[f"{t}: the research block says it only read the machine, where its reads went, and who makes a change"] = "read-only tools" in m["note"] and "goes to Anthropic" in m["note"] and "each with your card" in m["note"]
    results[f"{t}: the report is markdown without its raw HTML"] = await page.js("!window.__owned && !document.querySelector('.tk-desk img')")
    await page.shot(f"desk-research-{theme}-{w}")
    await page.click_text_when(".tk-desk-actions", "button", "Research again", "the Research again button")
    await page.until("document.querySelector('.tk-desk .tk-phase')?.textContent === 'Researching'", "researching again")
    results[f"{t}: Research again posts the plan route of the desk"] = "POST /api/tickets/KA-8/desk/plan {}" in calls()
    await page.click_when("button[aria-label=\"Close the ticket\"]", "button[aria-label=\"Close the ticket\"]")
    await page.js("[...document.querySelectorAll('.tk-section[data-state=todo] .tk-item')].find(r => r.dataset.key === 'KA-11')?.click()")
    await page.until("document.querySelector('aside.tk-detail')?.dataset.key === 'KA-11'", "the note")
    results[f"{t}: a note has no plan block"] = not await page.js("!!document.querySelector('.tk-desk')")


async def main():
    results = {}
    async with Env("kagent-tickets", tempfile.gettempdir() + "/kagent-v003-tickets-shots") as env:
        for theme in ("dark", "light"):
            await checks(env, results, theme)
            await aligning(env, results, theme)
            await narrow(env, results, theme)
            await broken_record(env, results, theme)
            for w, h in ((1200, 820), (360, 740)):
                await signals(env, results, theme, w, h)
                await worker_signals(env, results, theme, w, h)
            for w, h in ((1200, 820), (360, 740)):
                await desk(env, results, theme, w, h)
                await self_desk(env, results, theme, w, h)
        # The refusals the checks cause on purpose are logged by the browser as failed loads.
        errors = [e for e in env.page.errors if not ("/api/tickets" in e and ("status of 400" in e or "status of 409" in e))]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
