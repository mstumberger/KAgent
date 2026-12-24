"""The line comments and Approve in the diff view of a task, and the tree of projects, runs and tasks (moved from test-runs-web.py)."""
import asyncio, json

from picker_web_lib import calls
from runs_web_lib import ALL, CFG, HASH, R1, R2, R3, R4, R5, R6, TXT, opened

async def review_checks(env, results, theme):
    """Line comments and Approve in the diff view of a task (diff.md section 9)."""
    page = env.page
    t = f"{theme} 1200x820"
    await env.open(theme, hash=HASH, **CFG)
    await page.until("document.querySelectorAll('.rn-run').length === 6", "the six runs")
    # A task that is done: the view has the comment buttons, Approve is off with the reason.
    await page.click_when(".rn-run[data-run=run_aaaa1]", ".rn-run[data-run=run_aaaa1]", drawn=False)
    await page.until("!!document.querySelector('.rn-state-badge')", "run 1 opens")
    await page.js("[...document.querySelectorAll('[role=tab]')].find(b => b.textContent === 'Plan').click()")
    await page.click_text_when(".rn-table tr[data-task=T1]", "button", "Changes", "the Changes button")
    await page.until("!!document.querySelector('.rn-changes .diffview')", "the diff view")
    ap = lambda: page.js("[...document.querySelectorAll('.dv-bar button')].find(b => b.textContent === 'Approve')")
    results[f"{t}: Approve is off for a task that does not wait for the owner, and says why"] = await page.js("(() => { const b = [...document.querySelectorAll('.dv-bar button')].find(b => b.textContent === 'Approve'); return b.disabled && b.title.includes('The task is done') ; })()")
    # A task that waits for the owner.
    await page.click_when(".rn-run[data-run=run_aaaa5]", ".rn-run[data-run=run_aaaa5]", drawn=False)
    await page.until("!!document.querySelector('.rn-state-badge') && document.querySelector('.rn-run[data-run=run_aaaa5]').getAttribute('aria-selected') === 'true'", "run 5")
    await asyncio.sleep(0.4)
    await page.js("[...document.querySelectorAll('[role=tab]')].find(b => b.textContent === 'Plan').click()")
    await page.click_text_when(".rn-table tr[data-task=T1]", "button", "Changes", "the Changes button")
    await page.until("!!document.querySelector('.rn-changes .diffview')", "the diff view of run 5")
    results[f"{t}: every line of a hunk has a Comment button; the bar has Send to worker (off) and Approve (on)"] = await page.js("(() => { const bs = [...document.querySelectorAll('.dv-add-comment')]; const send = [...document.querySelectorAll('.dv-bar button')].find(b => b.textContent === 'Send to worker'); const ok = [...document.querySelectorAll('.dv-bar button')].find(b => b.textContent === 'Approve'); return bs.length >= 2 && bs.every(b => b.getAttribute('aria-label').startsWith('Comment on src/focus.rs line ')) && send.disabled && !ok.disabled; })()")
    # Comment on the added line (new side 2), save with Enter; the count and the text show.
    await page.click_when(".dv-add-comment[aria-label=\"Comment on src/focus.rs line 2\"]", ".dv-add-comment[aria-label=\"Comment on src/focus.rs line 2\"]")
    await page.until("!!document.querySelector('.dv-comment textarea')", "the editor")
    await page.js("(() => { const t = document.querySelector('.dv-comment textarea'); const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set; set.call(t, 'rename this (please)'); t.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await page.key("Enter", "Enter", 13)
    await page.until("!!document.querySelector('.dv-comment .dv-comment-text')", "the saved comment")
    results[f"{t}: a saved comment shows under its line, the bar counts it, and Send is on"] = await page.js("document.querySelector('.dv-comment-text').textContent") == "rename this (please)" and "1 comment, not saved until sent" in await page.js("document.querySelector('.dv-review-note').textContent") and await page.js("![...document.querySelectorAll('.dv-bar button')].find(b => b.textContent === 'Send to worker').disabled")
    # Edit, then Remove, then comment again on the same line.
    await page.click_when("button[aria-label=\"Edit the comment on src/focus.rs line 2\"]", "button[aria-label=\"Edit the comment on src/focus.rs line 2\"]")
    results[f"{t}: Edit opens the editor with the text; Escape leaves the comment as it was"] = await page.js("document.querySelector('.dv-comment textarea').value") == "rename this (please)"
    await page.key("Escape", "Escape", 27)
    results[f"{t}: after Escape the comment is still there"] = await page.js("!!document.querySelector('.dv-comment .dv-comment-text') && !document.querySelector('.dv-comment textarea')")
    await page.click_when("button[aria-label=\"Remove the comment on src/focus.rs line 2\"]", "button[aria-label=\"Remove the comment on src/focus.rs line 2\"]")
    results[f"{t}: Remove takes it away and Send is off again"] = await page.js("!document.querySelector('.dv-comment') && [...document.querySelectorAll('.dv-bar button')].find(b => b.textContent === 'Send to worker').disabled")
    # A comment on a removed line goes by its old number; two comments are one body.
    for label, text in (("line 2", "rename this"), ):
        await page.click_when(".dv-add-comment[aria-label=\"Comment on src/focus.rs line 2\"]", ".dv-add-comment[aria-label=\"Comment on src/focus.rs line 2\"]")
        await page.js("(() => { const t = document.querySelector('.dv-comment textarea'); const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set; set.call(t, %s); t.dispatchEvent(new Event('input', {bubbles: true})); })()" % json.dumps(text))
        await page.key("Enter", "Enter", 13)
    await page.click_text_when(".dv-switch", "button", "Unified", "the Unified button")
    await asyncio.sleep(0.2)
    await page.js("[...document.querySelectorAll('.dv-row')].filter(r => r.querySelector('.k-del'))[0].querySelector('.dv-add-comment').click()")
    await page.js("(() => { const t = document.querySelector('.dv-comment textarea'); const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set; set.call(t, 'why removed?'); t.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await page.key("Enter", "Enter", 13)
    await page.shot(f"review-{theme}")
    await page.click_text_when(".dv-bar", "button", "Send to worker", "the Send to worker button")
    await page.until("document.querySelector('.dv-review-note').textContent.startsWith('Sent')", "the answer of Send")
    sent = [c for c in calls() if c.startswith("POST /api/runs/run_aaaa5/tasks/T1/comments ")]
    body = json.loads(sent[0].split(" ", 2)[2]) if sent else {}
    got = sorted((c["path"], c["line"], c["side"], c["text"]) for c in body.get("comments", []))
    results[f"{t}: Send posts one body with the path, line, side and text of each comment, and nothing from the diff"] = len(sent) == 1 and got == [("src/focus.rs", 2, "new", "rename this"), ("src/focus.rs", 2, "old", "why removed?")] and set(body) == {"comments"}
    results[f"{t}: the page says it went to the worker now, and the comments are gone"] = await page.js("document.querySelector('.dv-review-note').textContent") == "Sent 2 comments to the worker now." and await page.js("!document.querySelector('.dv-comment')")
    # Approve with a comment waiting asks first; without one it accepts.
    await page.click_when(".dv-add-comment", ".dv-add-comment")
    await page.js("(() => { const t = document.querySelector('.dv-comment textarea'); const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set; set.call(t, 'one more'); t.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await page.key("Enter", "Enter", 13)
    await page.click_text_when(".dv-bar", "button", "Approve", "the Approve button")
    results[f"{t}: Approve with a comment waiting asks first and has not posted"] = await page.js("document.querySelector('.dv-confirm').textContent.includes('Approve without sending your 1 comment?')") and not any("/decision" in c for c in calls())
    await page.click_text_when(".dv-confirm", "button", "Cancel", "the Cancel button")
    await page.click_when("button[aria-label^=\"Remove the comment\"]", "button[aria-label^=\"Remove the comment\"]")
    await page.click_text_when(".dv-bar", "button", "Approve", "the Approve button")
    await page.until("document.querySelector('.dv-review-note').textContent === 'Approved.' || !!document.querySelector('.dv-review-note').textContent", "the answer of Approve")
    results[f"{t}: Approve posts the existing decision, accept"] = "POST /api/runs/run_aaaa5/tasks/T1/decision {\"choice\": \"accept\"}" in calls()
    # The way it went when the worker is not running; and a refusal is shown as it was said.
    await env.open(theme, hash=HASH, comment_via="mailbox", **CFG)
    await page.until("document.querySelectorAll('.rn-run').length === 6", "the runs again")
    await page.click_when(".rn-run[data-run=run_aaaa5]", ".rn-run[data-run=run_aaaa5]", drawn=False)
    await asyncio.sleep(0.4)
    await page.js("[...document.querySelectorAll('[role=tab]')].find(b => b.textContent === 'Plan').click()")
    await page.click_text_when(".rn-table tr[data-task=T1]", "button", "Changes", "the Changes button")
    await page.until("!!document.querySelector('.rn-changes .diffview')", "the diff view")
    await page.click_when(".dv-add-comment", ".dv-add-comment")
    await page.js("(() => { const t = document.querySelector('.dv-comment textarea'); const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set; set.call(t, 'later'); t.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await page.key("Enter", "Enter", 13)
    await page.click_text_when(".dv-bar", "button", "Send to worker", "the Send to worker button")
    await page.until("document.querySelector('.dv-review-note').textContent.startsWith('Sent')", "the answer of Send")
    results[f"{t}: a note for a worker that is not running says it waits until the worker runs again"] = await page.js("document.querySelector('.dv-review-note').textContent") == "Sent 1 comment: they wait until the worker runs again."

async def tree_checks(env, results, theme):
    page = env.page
    t = f"{theme} 1200x820"
    await env.size(1200, 820)
    await opened(env, theme)
    entries = await page.js("[...document.querySelectorAll('.sb-nav-item')].map(b => b.textContent.trim())")
    results[f"{t}: the sidebar has the entry Runs after Tickets and Time"] = entries[entries.index("Tickets") + 1 : entries.index("Tickets") + 3] == ["Time", "Runs"]
    results[f"{t}: the entry is the current page and the view says Runs"] = await page.js("document.querySelector('.sb-nav-item[aria-current=page]').textContent.trim()") == "Runs" and await page.js(TXT(".rn-head h2")) == "Runs"
    results[f"{t}: the work panel keeps its own name (the view is not called Work)"] = "Work" not in entries
    projects = await page.js(ALL(".rn-project .rn-name"))
    results[f"{t}: the tree has the projects of the runs"] = sorted(projects) == ["kagent", "web-ui"]
    names = await page.js(ALL(".rn-run .rn-name"))
    results[f"{t}: each project lists its runs"] = set(names) == {R["title"] for R in (R1, R2, R3, R4, R5, R6)}
    dots = await page.js("Object.fromEntries([...document.querySelectorAll('.rn-run')].map(r => [r.dataset.run, r.querySelector('.rn-dot').dataset.dot]))")
    results[f"{t}: the dots say working, needs you, done, failed, needs you, paused"] = dots == {"run_aaaa1": "run", "run_aaaa2": "owner", "run_aaaa3": "done", "run_aaaa4": "fail", "run_aaaa5": "owner", "run_aaaa6": "wait"}
    results[f"{t}: the status is also in words for a screen reader"] = await page.js("document.querySelector('.rn-run[data-run=run_aaaa2] .rn-sr').textContent") == "needs you" and await page.js("document.querySelector('.rn-run[data-run=run_aaaa4] .rn-sr').textContent") == "failed"
    results[f"{t}: a run shows its tasks done of total"] = await page.js("document.querySelector('.rn-run[data-run=run_aaaa1] .rn-count').textContent") == "1/3"
    # --- keyboard: the arrow keys move between the items, Enter opens
    await page.js("document.querySelector('.rn-run[data-run=run_aaaa1]').focus()")
    await page.key("ArrowDown", "ArrowDown", 40)
    after = await page.js("document.activeElement.dataset.run || document.activeElement.className")
    results[f"{t}: the arrow keys move the focus along the tree"] = after != "rn-run selected" and await page.js("document.activeElement.hasAttribute('data-ti')")
    await page.js("document.querySelector('.rn-run[data-run=run_aaaa1]').focus()")
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("!!document.querySelector('.rn-run-head')", "the run opens with Enter")
    results[f"{t}: Enter opens a run in the middle"] = await page.js(TXT(".rn-run-head h2")) == "Make the overlay keep focus"
    # --- the tasks of the open run
    await page.until("document.querySelectorAll('.rn-task').length === 3", "its tasks")
    tasks = await page.js(ALL(".rn-task", "t => [t.dataset.task, t.querySelector('.rn-dot').dataset.dot, t.querySelector('.rn-key') && t.querySelector('.rn-key').textContent].join('|')"))
    results[f"{t}: the open run's tasks are under it in plan order with a dot and a ticket key"] = tasks == ["T1|done|CYB-1", "T2|run|KA-22", "T3|wait|KA-23"]
    await page.shot(f"tree-{theme}")
