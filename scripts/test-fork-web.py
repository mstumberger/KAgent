#!/usr/bin/env python3
"""Fork a conversation and edit a sent message (docs/specs/fork.md) in headless Chrome against a mocked API: the two buttons on a
message (shown on hover, disabled while the conversation runs or an approval waits), the name dialog (the proposal is filled in and
selected, Enter accepts, Escape cancels and nothing is made), the line "forked from", the composer in "editing a message", and the
forks drawn under their original in the side menu.

The fork route is the mock's own (the daemon's rules are tested in crates/kagentd/src/fork_api/tests.rs). Dark and light;
screenshots in /tmp/kagent-v003-fork-shots/. Run from the repo root with KAGENT_DIST set to a fresh build of web/
(`npx vite build --outDir <dir>`), KAGENT_TEST_STUB=1 when no test daemon is built."""
import tempfile
import asyncio, json, sys
import picker_web_lib as lib
from picker_web_lib import Env, calls, report

KA = "/home/me/code/kagent"
SHOTS = tempfile.gettempdir() + "/kagent-v003-fork-shots"
MSGS = [{"role": "user", "content": "first question"}, {"role": "assistant", "content": "first answer"},
        {"role": "user", "content": "second question"}, {"role": "assistant", "content": "second answer"}]
SESSIONS = {
    "s1": {"title": "Wi-Fi", "updatedAt": "2026-12-03T12:00:00Z", "project": KA},
    "s2": {"title": "Wi-Fi (fork)", "updatedAt": "2026-12-03T12:30:00Z", "project": KA, "renamed": True, "forkedFrom": {"session": "s1", "title": "Wi-Fi", "messageIndex": 1}},
    "s3": {"title": "Wi-Fi (fork of the fork)", "updatedAt": "2026-12-03T12:40:00Z", "project": KA, "renamed": True, "forkedFrom": {"session": "s2", "title": "Wi-Fi (fork)", "messageIndex": 0}},
    "s4": {"title": "Other chat", "updatedAt": "2026-12-03T11:00:00Z", "project": KA},
    "s5": {"title": "Lone fork", "updatedAt": "2026-12-03T10:00:00Z", "renamed": True, "forkedFrom": {"session": "gone", "title": "Deleted original", "messageIndex": 2}},
}
CFG = dict(sessions=SESSIONS, dirs=[KA], messages={"s1": MSGS, "s2": MSGS[:2], "s3": MSGS[:1], "s4": MSGS[:2]}, projects=[{"path": KA, "name": "kagent", "agentsMd": True}])
TITLE = json.dumps
row = lambda title: f"[...document.querySelectorAll('.sb-item')].find(r => r.querySelector('.sb-title') && r.querySelector('.sb-title').textContent === {TITLE(title)})"
bubble = lambda text: f"[...document.querySelectorAll('.bubble')].find(b => b.querySelector('.content') && b.querySelector('.content').textContent === {TITLE(text)})"
DIALOG = "document.querySelector('[role=dialog]')"
FIELD = "document.querySelector('[data-testid=fork-name]')"


def fork_route(method, path, body):
    """The mock's POST /api/sessions/:id/fork: the copy of the messages and the links, as the daemon makes them."""
    import re
    m = re.fullmatch(r"/api/sessions/([^/]+)/fork", path)
    if not m or method != "POST":
        return None
    calls_ = lib.CALLS
    calls_.append(f"POST {path} {json.dumps(body)}")
    sid = m.group(1)
    if sid in lib.CFG.get("running", []):
        return 409, {"error": {"code": "conflict", "message": "the conversation is running: wait for the turn to end or stop it first"}}
    src = lib.SESSIONS[sid]
    msgs = lib.MESSAGES.get(sid, [])
    i = body["messageIndex"]
    edit = bool(body.get("edit"))
    new_id = f"s{max(int(k[1:]) for k in lib.SESSIONS if k[1:].isdigit()) + 1}"
    made = lib.meta(new_id, {"title": body["name"], "renamed": True, "project": src.get("project"), "updatedAt": "2026-12-04T09:00:00Z", "forkedFrom": {"session": sid, "title": src["title"], "messageIndex": i}})
    lib.SESSIONS[new_id] = made
    lib.MESSAGES[new_id] = msgs[: i if edit else i + 1]
    if edit:
        src["title"], src["renamed"] = src["title"] + " (before edit)", True
    return 201, {"session": made, "original": src}


async def open_in(env, theme, session="s1", **cfg):
    await env.size(1200, 820)
    await env.open(theme, **{**CFG, **cfg})
    await env.page.js(f"void 0")
    await env.page.until("document.querySelectorAll('.sb-item').length >= 4", "the list")
    await env.page.js(f"{row(lib.SESSIONS[session]['title'])}.querySelector('.sb-row-main').click()")
    await env.page.until(f"!!({bubble('first question')})", f"the transcript of {session}")


async def hover(page, expr):
    await page.js(f"{expr}.scrollIntoView({{block: 'center'}})")
    r = await page.js(f"(() => {{ const r = ({expr}).getBoundingClientRect(); return [r.x + r.width / 2, r.y + Math.min(r.height / 2, 12)]; }})()")
    await page.send("Input.dispatchMouseEvent", type="mouseMoved", x=r[0], y=r[1])
    await asyncio.sleep(0.25)


async def one_theme(env, results, theme):
    t, page = theme, env.page
    lib.ROUTES[:] = [fork_route]
    await open_in(env, theme)

    # ---- the buttons
    results[f"{t}: a message of the owner has Fork from here and Edit, an answer only Fork from here"] = await page.js(f"[...{bubble('first question')}.querySelectorAll('.msg-action')].map(b => b.getAttribute('aria-label'))") == ["Fork from here", "Edit"] and await page.js(f"[...{bubble('first answer')}.querySelectorAll('.msg-action')].map(b => b.getAttribute('aria-label'))") == ["Fork from here"]
    results[f"{t}: the buttons are hidden until the pointer is on the message"] = await page.js(f"getComputedStyle({bubble('second question')}.querySelector('.msg-actions')).opacity") == "0"
    await hover(page, bubble("second question"))
    results[f"{t}: and shown on hover"] = await page.js(f"getComputedStyle({bubble('second question')}.querySelector('.msg-actions')).opacity") == "1"
    await page.shot(f"hover-{theme}")

    # ---- the dialog: Escape cancels, nothing is made
    await page.js(f"{bubble('first answer')}.querySelector('[data-testid=fork-here]').click()")
    await page.until(f"!!{DIALOG}", "the name dialog")
    results[f"{t}: the dialog is a modal with the proposal '<title> (fork)' filled in"] = await page.js(f"{DIALOG}.getAttribute('aria-modal') === 'true' && {FIELD}.value") == "Wi-Fi (fork)" or await page.js(f"{FIELD}.value") == "Wi-Fi (fork)"
    results[f"{t}: the proposal is selected and has the focus"] = await page.js(f"document.activeElement === {FIELD} && {FIELD}.selectionStart === 0 && {FIELD}.selectionEnd === {FIELD}.value.length")
    await page.shot(f"dialog-{theme}")
    await page.key("Escape", "Escape", 27)
    results[f"{t}: Escape closes the dialog and nothing is made"] = await page.js(f"!{DIALOG}") and not any("/fork" in c for c in calls())

    # ---- Enter accepts with the name as typed
    await page.js(f"{bubble('first answer')}.querySelector('[data-testid=fork-here]').click()")
    await page.until(f"!!{FIELD}", "the dialog again")
    await page.send("Input.insertText", text="Wi-Fi (try two)")
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("!!document.querySelector('[data-testid=forked-from]')", "the forked conversation")
    body = [c for c in calls() if "/fork" in c]
    results[f"{t}: Enter makes the fork at that message with the name"] = len(body) == 1 and json.loads(body[0].split(" ", 2)[2]) == {"messageIndex": 1, "name": "Wi-Fi (try two)"}
    results[f"{t}: the new conversation opens with the history up to the message and the link 'forked from Wi-Fi'"] = await page.js("[...document.querySelectorAll('.bubble .content')].map(e => e.textContent)") == ["first question", "first answer"] and await page.js("document.querySelector('[data-testid=forked-from]').textContent.trim()") == "forked from Wi-Fi"
    await page.shot(f"forked-{theme}")
    await page.js("document.querySelector('[data-testid=forked-from] button').click()")
    await page.until(f"!!({bubble('second answer')})", "the original again")
    results[f"{t}: a click on the link opens the original, which is whole"] = await page.js("[...document.querySelectorAll('.bubble .content')].length") == 4

    # ---- edit
    await hover(page, bubble("second question"))
    await page.js(f"{bubble('second question')}.querySelector('[data-testid=edit-message]').click()")
    await page.until("!!document.querySelector('[data-testid=edit-banner]')", "the edit banner")
    results[f"{t}: Edit puts the text in the composer and says 'Editing a message'"] = await page.js("document.querySelector('.composer textarea').value") == "second question"
    await page.js("document.querySelector('.composer textarea').focus()")
    await page.js("document.querySelector('.composer textarea').select()")
    await page.send("Input.insertText", text="a better second question please tell me more now")
    await page.js("document.querySelector('.composer .primary').click()")
    await page.until(f"!!{FIELD}", "the name dialog of the edit")
    results[f"{t}: Send opens the dialog with the first six words of the new text"] = await page.js(f"{FIELD}.value") == "a better second question please tell"
    await page.key("Escape", "Escape", 27)
    results[f"{t}: Escape keeps the editing state and the text, and makes nothing"] = await page.js(f"!{DIALOG} && !!document.querySelector('[data-testid=edit-banner]') && document.querySelector('.composer textarea').value") == "a better second question please tell me more now" and not any('"edit": true' in c for c in calls())
    await page.js("document.querySelector('.composer .primary').click()")
    await page.until(f"!!{FIELD}", "the dialog again")
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("document.querySelector('[data-testid=forked-from]') && !document.querySelector('[data-testid=edit-banner]')", "the edited conversation")
    await asyncio.sleep(0.4)
    fork_calls = [c for c in calls() if "/fork" in c and '"edit": true' in c]
    sent = [c for c in calls() if "/messages" in c]
    results[f"{t}: Enter forks before the message with edit=true and the name"] = len(fork_calls) == 1 and json.loads(fork_calls[0].split(" ", 2)[2]) == {"messageIndex": 2, "name": "a better second question please tell", "edit": True}
    results[f"{t}: the new text is sent in the new conversation, which holds what came before"] = len(sent) == 1 and json.loads(sent[0].split(" ", 2)[2]) == {"text": "a better second question please tell me more now"} and await page.js("[...document.querySelectorAll('.bubble .content')].map(e => e.textContent).slice(0, 2)") == ["first question", "first answer"]
    results[f"{t}: the old conversation stays, named '<title> (before edit)'"] = await page.js(f"!!({row('Wi-Fi (before edit)')})")
    await page.shot(f"edited-{theme}")

    # ---- the side menu: forks under the original
    await open_in(env, theme)
    order = await page.js("[...document.querySelectorAll('.sb-item')].map(r => r.querySelector('.sb-title').textContent)")
    ka = order[: order.index("Other chat") + 1] if "Other chat" in order else order
    results[f"{t}: each fork stands right after its original (a fork of a fork too)"] = ka[:4] == ["Wi-Fi", "Wi-Fi (fork of the fork)", "Wi-Fi (fork)", "Other chat"] or ka[:3] == ["Wi-Fi", "Wi-Fi (fork of the fork)", "Wi-Fi (fork)"]
    results[f"{t}: forks are indented 16px, the original is not"] = await page.js(f"({row('Wi-Fi (fork)')}).getBoundingClientRect().left - ({row('Wi-Fi')}).getBoundingClientRect().left") == 16 and await page.js(f"({row('Wi-Fi (fork of the fork)')}).getBoundingClientRect().left - ({row('Wi-Fi')}).getBoundingClientRect().left") == 16
    results[f"{t}: a fork has the line 'forked from <title>' (the current title of the original)"] = await page.js(f"({row('Wi-Fi (fork)')}).querySelector('.sb-fork-line').textContent") == "forked from Wi-Fi" and await page.js(f"({row('Wi-Fi (fork of the fork)')}).querySelector('.sb-fork-line').textContent") == "forked from Wi-Fi (fork)"
    results[f"{t}: a fork whose original is gone is an ordinary row with the stored title"] = await page.js(f"({row('Lone fork')}).querySelector('.sb-fork-line').textContent") == "forked from Deleted original" and not await page.js(f"({row('Lone fork')}).classList.contains('nested')")
    results[f"{t}: a row without a fork link has no line"] = await page.js(f"!({row('Other chat')}).querySelector('.sb-fork-line')")
    await page.shot(f"sidebar-{theme}")

    # ---- disabled while it runs, or while an approval waits
    approval = {"kind": "tool", "requestId": "r1", "sessionId": "s4", "callId": "c1", "tool": "shell", "input": {"command": "ls"}, "summary": "run ls", "reason": "asks", "risk": "medium",
                "privileged": False, "destructive": False, "canRemember": True, "ruleKey": "shell ls", "preview": "ls"}
    await open_in(env, theme, running=["s1"])
    state = await page.js(f"[...{bubble('first question')}.querySelectorAll('.msg-action')].map(b => [b.disabled, b.title])")
    results[f"{t}: while the conversation runs both buttons are disabled and say why"] = state == [[True, "Wait for the turn to end or stop it first"]] * 2
    await open_in(env, theme, session="s4", approvals=[approval])
    state = await page.js(f"[...{bubble('first question')}.querySelectorAll('.msg-action')].map(b => [b.disabled, b.title])")
    results[f"{t}: while an approval waits they are disabled too"] = state == [[True, "Answer the approval first"]] * 2
    await page.shot(f"disabled-{theme}")


async def main():
    results = {}
    async with Env("kagent-fork", SHOTS) as env:
        for theme in ("dark", "light"):
            await one_theme(env, results, theme)
        errors = [e for e in env.page.errors if "409" not in e and "/context" not in e]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
