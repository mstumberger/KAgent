#!/usr/bin/env python3
"""agent-loop.md B.1 and C.1: the tool card labels the five result kinds, and a note of the daemon is dimmed. Also E.5:
the block "Where it is" of the work panel (the task file of a running long turn, read-only), and G.2: the entry "Record for tests"
of a conversation's menu, its dialog (what is stored, the switch, the export with and without the owner's own words). And api.md section 4:
an older answer never replaces newer state in the store (store_order_web.py).

The mock and the page driver are picker_web_lib.py. A session of stored messages holds a tool result of each kind
(ok, error, `not done`, `shown`, `partly done`) and a note message (`via: "note"`); the checks read the card labels and
their marks, and that the note is its own dimmed line, dark at 1200x820 (its look and the width in both themes, and at 340x460). Screenshots go to
/tmp/kagent-loop-shots/. Run from the repo root after a build of web/ (KAGENT_DIST=<dir> names a build elsewhere)."""
import tempfile
import asyncio
import json, sys
import picker_web_lib as lib
from picker_web_lib import Env, report
from store_order_web import order_checks

CFG = dict(sessions={"s1": {"title": "Results", "updatedAt": "2026-11-28T09:00:00Z"}})
TASK = {"text": ""}
TASK_TEXT = "# Where it is\nGoal: clear the old logs\n## Done\n1. read_file /var/log/a: ok - 3 lines\n2. read_file /var/log/b: ok - 9 lines\n3. shell df -h: ok - 12G free\n## In progress\n- delete the oldest log\n## Left\n- report what was freed\n- tell the owner\n## Decisions and notes\n- kept the logs of this week because the owner may need them\n## Files touched\n- (none)\n"


def task_route(method, path, body):
    """`GET /api/sessions/:id/task`: the task file of s1; an empty text while it has none."""
    if method == "GET" and path == "/api/sessions/s1/task":
        return 200, {"text": TASK["text"], "goal": "clear the old logs" if TASK["text"] else "", "updatedAt": None}
    return None


lib.ROUTES.append(task_route)


def turn_route(method, path, body):
    """The retry and the cancel of s1: recorded in the mock's calls, answered as the daemon does."""
    if method == "POST" and path == "/api/sessions/s1/retry":
        lib.CALLS.append("POST /api/sessions/s1/retry")
        return 200, {"status": "started", "turnId": "t8"}
    if method == "POST" and path == "/api/sessions/s1/cancel":
        lib.CALLS.append("POST /api/sessions/s1/cancel")
        return 200, {"cancelled": True}
    return None


lib.ROUTES.append(turn_route)
CALL = lambda i, name: {"id": f"c{i}", "name": name, "input": {}}
HISTORY = [
    {"role": "user", "content": "show me the settings"},
    {"role": "assistant", "content": "", "toolCalls": [CALL(1, "system_info"), CALL(2, "read_file"), CALL(3, "message"), CALL(4, "ui"), CALL(5, "package")]},
    {"role": "tool", "toolCallId": "c1", "toolName": "system_info", "content": "{}"},
    {"role": "tool", "toolCallId": "c2", "toolName": "read_file", "content": "/x: not found", "isError": True},
    {"role": "tool", "toolCallId": "c3", "toolName": "message", "isError": True, "content": "not done: nothing was sent: the owner has not answered since the text was typed. Next: read the typed text back, wait for their yes, then call send again."},
    {"role": "tool", "toolCallId": "c4", "toolName": "ui", "content": "shown to the owner: the settings page was opened in the UI. Nothing was changed."},
    {"role": "tool", "toolCallId": "c5", "toolName": "package", "content": "partly done: 3 of 5 packages. Missing: 2 are not in the repositories. Next: search for their names."},
    {"role": "user", "via": "note", "content": "[note from the daemon, not from the owner; it is not an approval]\n- The owner changed `persona.address` from \"Marko\" to \"Mark\"."},
    {"role": "assistant", "content": "The settings page is open."},
]
CARDS = "[...document.querySelectorAll('.tool-card')].map(c => [c.querySelector('.tool-name').textContent, c.querySelector('.tool-state').textContent, c.querySelector('.tool-mark').className.replace('tool-mark ', '')])"


DIMMED = "(() => { const n = document.querySelector('.bubble.note'); return !!n && parseFloat(getComputedStyle(n).opacity) < 0.8; })()"
FITS = "document.documentElement.scrollWidth <= innerWidth"


async def checks(env, results, theme, label):
    page = env.page
    t = f"{label} {theme}"
    await env.open(theme, messages={"s1": HISTORY}, **CFG)
    await page.until("document.querySelectorAll('.tool-card').length === 5", "the five tool cards")
    cards = await page.js(CARDS)
    results[f"{t}: each result kind has its own label"] = [c[1] for c in cards] == ["done", "failed", "not done", "shown", "partial"]
    results[f"{t}: the marks are ok, bad, warn, info, warn"] = [c[2] for c in cards] == ["ok", "bad", "warn", "info", "warn"]
    results[f"{t}: only the failed card has the error border"] = await page.js("[...document.querySelectorAll('.tool-card')].map(c => c.classList.contains('tool-error'))") == [False, True, False, False, False]
    note = await page.js("(() => { const n = document.querySelector('.bubble.note'); if (!n) return null; return {text: n.textContent, user: n.classList.contains('user')}; })()")
    results[f"{t}: a note of the daemon is its own line, not the owner's bubble"] = bool(note) and not note["user"] and "persona.address" in note["text"] and "daemon" in note["text"]
    await lib.in_themes(page, results, f"{t}: a note of the daemon is dimmed", DIMMED)
    results[f"{t}: the owner's bubbles are only the owner's words"] = await page.js("[...document.querySelectorAll('.bubble.user')].map(b => b.textContent.trim())") == ["show me the settings"]
    await page.shot(f"results-{t.replace(' ', '-')}")
    await streaming(page, results, t)
    await new_build(page, results, t)
    await where_it_is(env, results, theme, label)
    await waiting_and_end(env, results, theme, label)
    await rule_refusal(env, results, theme, label)
    await answered_end(env, results, theme, label)
    await record_for_tests(env, results, theme, label)


async def layout(env, results, theme, label):
    """What depends on the size: the note's look and the width of the refusal block."""
    page, t = env.page, f"{label} {theme}"
    await env.open(theme, messages={"s1": HISTORY}, **CFG)
    await page.until("document.querySelectorAll('.tool-card').length === 5", "the five tool cards")
    await lib.in_themes(page, results, f"{t}: a note of the daemon is dimmed", DIMMED)
    await page.shot(f"results-{t.replace(' ', '-')}")
    await env.open(theme, messages={"s1": [{"role": "user", "content": "acme code"}]}, **with_last(RULE_REFUSED))
    await page.until(f"!!{END}", "the block of a refused request")
    await lib.in_themes(page, results, f"{t}: the refusal block fits the width", FITS)
    await page.shot(f"rule-refused-{t.replace(' ', '-')}")


EMIT = "window.__emit(%s)"
USER = "[...document.querySelectorAll('.bubble.user')].map(b => b.textContent.trim())"
ANSWERS = "[...document.querySelectorAll('.bubble.assistant')].map(b => b.textContent.trim())"


WHERE = "document.querySelector('[data-testid=where-it-is]')"
SECTIONS = "[...document.querySelectorAll('.work-section')].map(x => x.dataset.section)"


async def where_it_is(env, results, theme, label):
    """The task file of a running long turn is a read-only block of the work panel; nothing shows while no turn runs."""
    page, t = env.page, f"{label} {theme}"
    TASK["text"] = TASK_TEXT
    await env.open(theme, messages={"s1": HISTORY}, **CFG)
    await page.until("document.querySelectorAll('.tool-card').length === 5", "the session")
    await asyncio.sleep(0.3)
    results[f"{t}: a task file with no running turn shows nothing of it"] = await page.js("!document.querySelector('.work-capsule') && !" + WHERE)
    emit = lambda ev: page.js(EMIT % json.dumps(dict(ev, sessionId="s1")))
    await emit({"type": "turnStarted", "turnId": "t7"})
    await page.until("!!document.querySelector('.work-capsule')", "the capsule of a running turn with a task file")
    results[f"{t}: the capsule counts the steps done and says where it is"] = await page.js("document.querySelector('.cap-where b').textContent") == "3" and "where it is: 3 steps done" in await page.js("document.querySelector('.work-capsule').getAttribute('aria-label')")
    await page.click(".work-capsule")
    await page.until(f"!!{WHERE}", "the block Where it is")
    results[f"{t}: the panel has the block 'Where it is' with the goal, the open items, the last steps and the notes"] = await page.js(f"(() => {{ const x = {WHERE}.textContent; return x.includes('clear the old logs') && x.includes('delete the oldest log') && x.includes('report what was freed') && x.includes('shell df -h') && x.includes('kept the logs of this week'); }})()")
    results[f"{t}: its header counts what is done and what is open"] = await page.js("document.querySelector('[data-section=where] .work-section-count').textContent") == "3 done, 3 open"
    results[f"{t}: the block is read-only: no button, no input, no link in it"] = await page.js(f"{WHERE}.querySelectorAll('button, input, textarea, a, [contenteditable]').length") == 0
    await page.shot(f"where-{t.replace(' ', '-')}")
    await emit({"type": "taskUpdated", "text": "# Where it is\nGoal: clear the old logs\n## Done\n1. shell df -h: ok - 40G free\n## In progress\n- (nothing open)\n## Left\n- (nothing open)\n## Decisions and notes\n- (none)\n## Files touched\n- (none)\n"})
    await page.until("document.querySelector('[data-section=where] .work-section-count').textContent === '1 done, 0 open'", "the block follows the event")
    results[f"{t}: a task update rewrites the block"] = "40G free" in await page.js(f"{WHERE}.textContent")
    await emit({"type": "turnFinished", "turnId": "t7", "status": "completed", "usage": {"inputTokens": 0, "outputTokens": 0}})
    await asyncio.sleep(0.4)
    results[f"{t}: the block is gone when the turn is over"] = await page.js("!" + WHERE + " && !document.querySelector('.cap-where')")
    TASK["text"] = ""


WAITING = "document.querySelector('[data-testid=waiting-line]')"
END = "document.querySelector('[data-testid=turn-end]')"
FAILED = {"turnId": "t5", "status": "failed", "error": "provider error 503: <b>the model</b> is busy, asked 3 times", "class": "busy", "model": "gemini::gemini-3.8-flash", "at": "2026-11-29T10:00:00Z"}


def with_last(last):
    """CFG with `lastTurn` in the meta of s1: what a reload reads."""
    return dict(CFG, sessions={"s1": dict(CFG["sessions"]["s1"], lastTurn=last)})


async def waiting_and_end(env, results, theme, label):
    """api.md section 21: a turn that waits says so (the model, the seconds, the status line of the turn, Stop after 20 s), and a turn that
    ended without an answer says why under the last message, also after a reload."""
    page, t = env.page, f"{label} {theme}"
    first = [{"role": "user", "content": "check"}]
    emit = lambda ev: page.js(EMIT % json.dumps(dict(ev, sessionId="s1")))
    await env.open(theme, messages={"s1": first}, **CFG)
    await page.until("document.querySelectorAll('.bubble.user').length === 1", "the question")
    results[f"{t}: nothing waits and nothing failed before a turn"] = await page.js(f"!{WAITING} && !{END}")
    await emit({"type": "turnStarted", "turnId": "t5", "input": "check"})
    await page.until(f"!!{WAITING}", "the waiting line")
    text = await page.js(f"{WAITING}.textContent")
    model = await page.js("document.querySelector('.mm-trigger').textContent.trim()")
    results[f"{t}: it names the model of the composer"] = model in text
    results[f"{t}: from turnStarted the place of the answer says Waiting for the model with the seconds"] = text.startswith("Waiting for ") and "... " in text and text.rstrip().endswith(" s") and await page.js("/^\\d+ s$/.test(document.querySelector('.waiting-secs').textContent)")
    s0 = int((await page.js("document.querySelector('.waiting-secs').textContent")).split()[0])
    await asyncio.sleep(2.3)
    s1 = int((await page.js("document.querySelector('.waiting-secs').textContent")).split()[0])
    results[f"{t}: the seconds tick in the page"] = s1 >= s0 + 2
    results[f"{t}: no Stop in the first seconds"] = await page.js(f"![...{WAITING}.querySelectorAll('button')].some(b => b.textContent === 'Stop')")
    await emit({"type": "notice", "level": "info", "key": "turn:t5:status", "text": "Google Gemini answered 503: asking again (2 of 3)"})
    await page.until(f"{WAITING}.textContent.includes('asking again (2 of 3)')", "the status line in the chat")
    results[f"{t}: the status line of the turn is drawn in place, not as a toast"] = await page.js("document.querySelectorAll('.toast').length") == 0
    await emit({"type": "notice", "level": "info", "key": "turn:other:status", "text": "a line of another turn"})
    await asyncio.sleep(0.2)
    results[f"{t}: a status line of another turn is not drawn"] = "another turn" not in await page.js(f"{WAITING}.textContent")
    await page.js("(() => { const real = Date.now.bind(Date); Date.now = () => real() + 21000; })()")
    await page.until(f"[...{WAITING}.querySelectorAll('button')].some(b => b.textContent === 'Stop')", "Stop after 20 s")
    await page.shot(f"waiting-{t.replace(' ', '-')}")
    await page.js(f"[...{WAITING}.querySelectorAll('button')].find(b => b.textContent === 'Stop').click()")
    await asyncio.sleep(0.3)
    results[f"{t}: Stop posts the cancel of the conversation once"] = [c for c in lib.calls() if "/cancel" in c] == ["POST /api/sessions/s1/cancel"]
    await emit({"type": "textDelta", "turnId": "t5", "text": "Here"})
    await page.until(f"!{WAITING} && {ANSWERS}.length > 0", "the line gone with the first piece")
    results[f"{t}: the first piece of the answer ends the waiting line"] = await page.js(ANSWERS) == ["Here"]
    # The turn failed: the daemon wrote lastTurn into the meta before turnFinished; the page draws it under the last message.
    lib.SESSIONS["s1"]["lastTurn"] = FAILED
    await emit({"type": "turnFinished", "turnId": "t5", "status": "failed", "error": FAILED["error"], "usage": {"inputTokens": 0, "outputTokens": 0}})
    await page.until(f"!!{END}", "the block of the failed turn")
    body = await page.js(f"{END}.textContent")
    results[f"{t}: a failed turn says No answer with the error and the model"] = body.startswith("No answer: provider error 503") and "gemini-3.8-flash" in body
    results[f"{t}: the error is plain text, not HTML"] = await page.js(f"!{END}.querySelector('b') && {END}.textContent.includes('<b>the model</b>')")
    results[f"{t}: it has Try again and Choose another model"] = await page.js(f"[...{END}.querySelectorAll('button')].map(b => b.textContent)") == ["Try again", "Choose another model"]
    results[f"{t}: no toast says the same"] = await page.js("[...document.querySelectorAll('.toast')].filter(x => x.textContent.includes('Turn failed')).length") == 0
    await page.shot(f"turn-end-{t.replace(' ', '-')}")
    # After a reload the conversation says the same: lastTurn is in the meta.
    await env.open(theme, messages={"s1": first}, **with_last(FAILED))
    await page.until(f"!!{END}", "the block after a reload")
    results[f"{t}: after a reload the block is still there"] = (await page.js(f"{END}.textContent")).startswith("No answer: provider error 503")
    await page.js(f"[...{END}.querySelectorAll('button')].find(b => b.textContent === 'Try again').click()")
    await asyncio.sleep(0.4)
    results[f"{t}: Try again posts the retry once and appends no message"] = [c for c in lib.calls() if "/retry" in c] == ["POST /api/sessions/s1/retry"] and not [c for c in lib.calls() if "/messages" in c] and await page.js("document.querySelectorAll('.bubble.user').length") == 1
    await page.js(f"[...{END}.querySelectorAll('button')].find(b => b.textContent === 'Choose another model').click()")
    await page.until("document.querySelector('.mm-trigger').getAttribute('aria-expanded') === 'true'", "the model menu")
    results[f"{t}: Choose another model opens the model menu"] = True
    await page.key("Escape", "Escape", 27)
    # A new turn clears it.
    lib.SESSIONS["s1"].pop("lastTurn", None)
    await emit({"type": "turnStarted", "turnId": "t8", "input": "check"})
    await page.until(f"!{END}", "the block cleared by a new turn")
    results[f"{t}: a new turn clears the block"] = await page.js(f"!{END} && !!{WAITING}")
    # Stopped: only Try again.
    await env.open(theme, messages={"s1": first}, **with_last(dict(FAILED, status="cancelled", error=None)))
    await page.until(f"!!{END}", "the block of a stopped turn")
    results[f"{t}: a stopped turn says Stopped with Try again only"] = await page.js(f"{END}.textContent") == "Stopped.Try again"
    # A turn that ends well leaves nothing.
    lib.SESSIONS["s1"]["lastTurn"] = dict(FAILED, status="completed", error=None)
    await emit({"type": "turnStarted", "turnId": "t9", "input": "check"})
    await emit({"type": "turnFinished", "turnId": "t9", "status": "completed", "usage": {"inputTokens": 0, "outputTokens": 0}})
    await asyncio.sleep(0.5)
    results[f"{t}: a completed turn draws no block"] = await page.js(f"!{END} && !{WAITING}")


LIMIT = {"turnId": "t10", "status": "failed", "error": "stopped after 40 model requests (max iterations)", "class": "other", "model": "nvidia::nvidia/nemotron-3.5-lightning-30b-a3b", "at": "2026-12-17T10:15:28Z"}
ACCOUNT = "Let me continue.\n\nStopped at the limit of 40 model requests of this turn, before the work was finished (this account is KAgent's, not the model's).\n- Ran: shell 35 times (2 failed).\nWhat was done is kept: a new message goes on from here; a narrower request or another model may finish sooner."


async def answered_end(env, results, theme, label):
    """api.md section 21: a failed turn that has an answer (the model's words or the daemon's account at the request limit, context.md
    section 5) is not labelled "No answer": it says Stopped and why, with the same buttons. "No answer" stays for a turn with no text."""
    page, t = env.page, f"{label} {theme}"
    answered = [{"role": "user", "content": "sup"}, {"role": "assistant", "content": ACCOUNT}]
    await env.open(theme, messages={"s1": answered}, **with_last(LIMIT))
    await page.until(f"!!{END}", "the block of a turn stopped at the limit")
    body = await page.js(f"{END}.textContent")
    results[f"{t}: a turn with an answer is not labelled No answer"] = "No answer" not in body
    results[f"{t}: the request limit reads as what it is"] = body.startswith("Stopped: 40 model requests (the limit)")
    results[f"{t}: after the limit the first button is Continue"] = await page.js(f"[...{END}.querySelectorAll('button')].map(b => b.textContent)") == ["Continue", "Choose another model"]
    await page.shot(f"limit-answered-{t.replace(' ', '-')}")
    before = len([c for c in lib.calls() if "/retry" in c])
    await page.js(f"[...{END}.querySelectorAll('button')].find(b => b.textContent === 'Continue')?.click()")
    # Polled with a deadline, not a fixed wait: the call is decided when it has come (or the deadline passed).
    deadline = asyncio.get_running_loop().time() + 5
    while len([c for c in lib.calls() if "/retry" in c]) == before and asyncio.get_running_loop().time() < deadline:
        await asyncio.sleep(0.05)
    results[f"{t}: Continue posts the retry once"] = len([c for c in lib.calls() if "/retry" in c]) == before + 1
    # Another error after an answer: its words after "Stopped:".
    await env.open(theme, messages={"s1": answered}, **with_last(dict(LIMIT, error="provider error 503: busy")))
    await page.until(f"!!{END}", "the block of a failed turn after an answer")
    results[f"{t}: another error after an answer says Stopped with the error"] = (await page.js(f"{END}.textContent")).startswith("Stopped: provider error 503: busy")
    results[f"{t}: another error keeps Try again"] = await page.js(f"[...{END}.querySelectorAll('button')].map(b => b.textContent)") == ["Try again", "Choose another model"]
    # No text at all: still No answer, also when the last message is the owner's or a tool's.
    await env.open(theme, messages={"s1": [{"role": "user", "content": "sup"}, {"role": "assistant", "content": "", "toolCalls": [CALL(1, "shell")]}, {"role": "tool", "toolCallId": "c1", "toolName": "shell", "content": "ok"}]}, **with_last(LIMIT))
    await page.until(f"!!{END}", "the block of a turn with no answer")
    results[f"{t}: a turn with no text says No answer"] = (await page.js(f"{END}.textContent")).startswith("No answer: stopped after 40 model requests")


RULE_REFUSED = {"turnId": "t6", "status": "failed", "error": "not sent: project acme allows only local providers; gemini-3.8-flash is at Google Gemini (https://generativelanguage.googleapis.com/v1beta)",
                "class": "other", "model": "gemini::gemini-3.8-flash", "at": "2026-12-04T18:00:00Z"}


async def rule_refusal(env, results, theme, label):
    """routes.md section 12.5: a request the project's provider rule refused ends the turn with the rule's sentence, in the same block, with
    Choose another model."""
    page, t = env.page, f"{label} {theme}"
    await env.open(theme, messages={"s1": [{"role": "user", "content": "acme code"}]}, **with_last(RULE_REFUSED))
    await page.until(f"!!{END}", "the block of a refused request")
    body = await page.js(f"{END}.textContent")
    results[f"{t}: a request the project's rule refused ends the turn with the rule's sentence"] = body.startswith("No answer: not sent: project acme allows only local providers; gemini-3.8-flash is at Google Gemini")
    results[f"{t}: it offers Choose another model"] = await page.js(f"[...{END}.querySelectorAll('button')].map(b => b.textContent)") == ["Try again", "Choose another model"]
    await lib.in_themes(page, results, f"{t}: the refusal block fits the width", FITS)
    await page.shot(f"rule-refused-{t.replace(' ', '-')}")


ROW = "[...document.querySelectorAll('.sb-item')].find(r => r.querySelector('.sb-title').textContent === 'Results')"
DIALOG = "document.querySelector('[data-testid=record-for-tests]')"


async def record_for_tests(env, results, theme, label):
    """G.2: the menu of a conversation has "Record for tests"; its dialog says what is stored and switches the recording."""
    page, t = env.page, f"{label} {theme}"
    await env.open(theme, **CFG)
    await page.until(f"!!({ROW})", "the row of the conversation")
    await page.js(f"({ROW}).querySelector('.sb-more').click()")
    await page.until("!!document.querySelector('.menu')", "the menu of the conversation")
    items = await page.js("[...document.querySelectorAll('.menu [role=menuitem]')].map(e => e.textContent.trim().replace(/(F2|Del)$/, ''))")
    results[f"{t}: the menu of a conversation has 'Record for tests' before Archive"] = "Record for tests" in items and items.index("Record for tests") == items.index("Archive") - 1
    results[f"{t}: it is not checked while the recording is off"] = await page.js("(() => { const e = [...document.querySelectorAll('.menu [role=menuitem]')].find(e => e.textContent.includes('Record for tests')); return !!e && !e.querySelector('.pop-check'); })()")
    await page.js("[...document.querySelectorAll('.menu [role=menuitem]')].find(e => e.textContent.includes('Record for tests')).click()")
    await page.until(f"!!{DIALOG}", "the dialog Record for tests")
    text = await page.js(f"{DIALOG}.textContent")
    results[f"{t}: the dialog says what is stored, on this computer, with the owner's words withheld, and that nothing is sent"] = all(x in text for x in ("model request of this conversation", "kept in a file on this computer", "Your own words are withheld from an export unless you confirm it", "Nothing is sent anywhere", "Recording is off"))
    await page.shot(f"record-{t.replace(' ', '-')}")
    results[f"{t}: the export asks again for the owner's own words (a box, off)"] = await page.js(f"{DIALOG}.querySelector('input[type=checkbox]').checked") is False
    # Export before anything was recorded: the daemon says so, in the dialog.
    await page.js(f"[...{DIALOG}.querySelectorAll('button')].find(b => b.textContent === 'Export').click()")
    await page.until(f"!!{DIALOG}.querySelector('.record-error')", "the refusal of an empty export")
    results[f"{t}: an export of nothing says to switch the recording on"] = "Record for tests" in await page.js(f"{DIALOG}.querySelector('.record-error').textContent")
    await page.js(f"[...{DIALOG}.querySelectorAll('button')].find(b => b.textContent === 'Start recording').click()")
    await page.until(f"{DIALOG}.textContent.includes('Recording is on')", "the recording switched on")
    calls = lib.calls()
    results[f"{t}: Start recording sends one PUT with on: true"] = [c for c in calls if "/recording" in c and c.startswith("PUT")][-1:] == ['PUT /api/sessions/s1/recording {"on": true}']
    results[f"{t}: the button now stops the recording"] = await page.js(f"[...{DIALOG}.querySelectorAll('button')].some(b => b.textContent === 'Stop recording')")
    await page.js(f"{DIALOG}.querySelector('input[type=checkbox]').click()")
    await page.js(f"[...{DIALOG}.querySelectorAll('button')].find(b => b.textContent === 'Export').click()")
    await page.until(f"{DIALOG}.textContent.includes('Saved as recording-')", "the saved export")
    calls = lib.calls()
    results[f"{t}: the export with the box ticked asks for the owner's words, the one without does not"] = [c for c in calls if c.startswith("GET /api/sessions/s1/recording")][-1:] == ["GET /api/sessions/s1/recording?confirm=owner-text"] and "GET /api/sessions/s1/recording" in calls
    await page.js("document.querySelector('.ui-dialog-head button').click()")
    await page.until(f"!{DIALOG}", "the dialog closed")
    await page.js(f"({ROW}).querySelector('.sb-more').click()")
    await page.until("!!document.querySelector('.menu')", "the menu again")
    results[f"{t}: with the recording on the menu entry is checked"] = await page.js("(() => { const e = [...document.querySelectorAll('.menu [role=menuitem]')].find(e => e.textContent.includes('Record for tests')); return !!e && !!e.querySelector('.pop-check'); })()")
    await page.key("Escape", "Escape", 27)


async def new_build(page, results, t):
    """A newer build of the page is told once, by a toast (the page's script name differs in the served index.html)."""
    toast = "[...document.querySelectorAll('.toast')].filter(x => x.textContent.includes('newer version')).length"
    await page.js("document.dispatchEvent(new Event('visibilitychange'))")
    await asyncio.sleep(0.4)
    results[f"{t}: the same build shows no notice"] = await page.js(toast) == 0
    await page.js("(() => { const real = window.fetch; window.fetch = (u, ...r) => String(u).endsWith('/index.html') ? Promise.resolve(new Response('<script src=\"/assets/index-NEWBUILD1.js\"></script>')) : real(u, ...r); })()")
    await page.js("document.dispatchEvent(new Event('visibilitychange'))")
    await page.until(f"{toast} === 1", "the notice of a newer build")
    await page.js("document.dispatchEvent(new Event('visibilitychange'))")
    await asyncio.sleep(0.4)
    results[f"{t}: a newer build is told once"] = await page.js(toast) == 1


async def streaming(page, results, t):
    """An answer being written is its own bubble. It once went into the last stored message: the owner's question went blank
    and the answer filled into it, then showed again as the answer when the turn ended."""
    def emit(ev):
        return page.js(EMIT % json.dumps(dict(ev, sessionId="s1")))
    await emit({"type": "turnStarted", "turnId": "t9"})
    await emit({"type": "messageAppended", "message": {"role": "user", "content": "what is in the table?"}})
    await page.until(f"{USER}.length === 2", "the new question")
    results[f"{t}: the question stays readable before the first piece of the answer"] = (await page.js(USER))[-1] == "what is in the table?"
    await emit({"type": "textDelta", "turnId": "t9", "text": "Here it is:\n\n| Budget | GP"})
    await page.until(f"{ANSWERS}.some(a => a.includes('Here it is'))", "the streamed piece")
    results[f"{t}: the answer streams into its own bubble, not the question's"] = (await page.js(USER))[-1] == "what is in the table?" and (await page.js(ANSWERS))[-1].startswith("Here it is")
    results[f"{t}: a table row cut mid-stream shows as a row"] = await page.js("[...document.querySelectorAll('.bubble.assistant:last-of-type .md-table td, .md-table td')].map(c => c.textContent).slice(-2)") == ["Budget", "GP"]
    await emit({"type": "messageAppended", "message": {"role": "tool", "toolCallId": "c9", "toolName": "hardware", "content": "ok"}})
    await emit({"type": "textDelta", "turnId": "t9", "text": "after the tool"})
    await page.until(f"{ANSWERS}.some(a => a === 'after the tool')", "a piece streamed after a tool result")
    results[f"{t}: text after a tool result streams too"] = (await page.js(ANSWERS))[-1] == "after the tool"


async def main():
    results = {}
    async with Env("kagent-loop", tempfile.gettempdir() + "/kagent-loop-shots", settle=True) as env:
        # Once, in the dark theme at 1200x820; the look and the width are measured in both themes and at 340x460 (factory.md section 11.6).
        await env.size(1200, 820)
        await checks(env, results, "dark", "1200x820")
        await order_checks(env, results, "dark", "1200x820")
        await env.size(340, 460)
        await layout(env, results, "dark", "340x460")
        # The export of nothing is refused on purpose (404): the browser logs it.
        errors = [e for e in env.page.errors if not e.endswith('/api/sessions/s1/recording')]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
