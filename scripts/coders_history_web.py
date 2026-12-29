"""The History card and "Open in a terminal" of the Coders page (coders.md section 7, S37): the mock list, its routes and the checks.
Part of test-coders-web.py; the mock data is made up for the page, not recorded."""
import json
import picker_web_lib as lib

HISTORY = [
    {"tool": "claude", "id": "0199a213-81c0-7800-8aa1-bbab2a035a53", "title": "Fix the parser <img src=x onerror=alert(1)>", "folder": "/home/me/code/app", "project": "/home/me/code/app", "updated": "2026-11-28T09:40:00Z", "kagent": "child-1", "state": "idle"},
    {"tool": "codex", "id": "1234abcd-81c0-7800-8aa1-bbab2a035a53", "title": "Add a health route", "folder": "/home/me/code/a-very-long-folder-name-that-must-wrap-somewhere/api", "project": None, "updated": "2026-11-28T09:30:00Z", "kagent": None, "state": "in use"},
    {"tool": "claude", "id": "5678abcd-81c0-7800-8aa1-bbab2a035a53", "title": "Running now", "folder": "/home/me/code/app", "project": "/home/me/code/app", "updated": "2026-11-28T09:20:00Z", "kagent": "child-2", "state": "running"},
    {"tool": "claude", "id": "9999abcd-81c0-7800-8aa1-bbab2a035a53", "title": "Old work", "folder": "/home/me/gone", "project": None, "updated": "2026-11-01T09:00:00Z", "kagent": None, "state": "folder gone"},
]


def route(method, path, body, STATE):
    """The answer of the mock daemon for the history routes, or None."""
    if path == "/api/coders/terminal" and method == "POST":
        STATE["terminal"].append(body)
        if (body or {}).get("sessionId") == HISTORY[0]["id"]:
            return 200, {"ok": True, "terminal": "konsole"}
        return 409, {"error": {"code": "conflict", "message": "in use: another program has this conversation open or wrote it a moment ago; close it there first"}}
    if path.startswith("/api/coders/sessions") and method == "GET":
        return 200, {"sessions": HISTORY, "cut": False, "skipped": [{"file": "/home/me/.claude/projects/-p/agent-1.jsonl", "reason": "not a session id"}]}
    return None


async def history_checks(env, results, theme, HASH, STATE):
    """History (coders.md section 7.5): title, tool, folder, time and state of each conversation; a title is text, never markup;
    dark and light at 1200 and 360 px."""
    page = env.page
    for w, h in ((1200, 820), (360, 740)):
        t = f"{w}x{h} {theme} history"
        await env.size(w, h)
        await env.open(theme, hash=HASH)
        await page.until("!!document.querySelector('.cd-session')", "the history")
        rows = await page.js("[...document.querySelectorAll('.cd-session')].map(r => [r.dataset.session, r.dataset.state, r.querySelector('.ui-badge').textContent])")
        results[f"{t}: one row per conversation with its state"] = rows == [[x["id"], x["state"], x["state"]] for x in HISTORY]
        first = "document.querySelector('.cd-session[data-session=\"0199a213-81c0-7800-8aa1-bbab2a035a53\"]')"
        facts = await page.js(f"(() => {{ const r = {first}; return [r.querySelector('[data-fact=tool]').textContent, r.querySelector('[data-fact=folder]').textContent, !!r.querySelector('[data-fact=time]').textContent, !!r.querySelector('[data-fact=kagent]')]; }})()")
        results[f"{t}: a row shows the tool, the folder, the time and whether KAgent made it"] = facts == ["Claude Code", "/home/me/code/app", True, True]
        results[f"{t}: a title is shown as text, never as markup"] = await page.js(f"{first}.querySelector('.cd-session-title').textContent") == HISTORY[0]["title"] and await page.js("!document.querySelector('.cd-session img')")
        results[f"{t}: what was skipped is listed with its reason"] = "not a session id" in await page.js("document.querySelector('.cd-skipped').textContent")
        buttons = await page.js("[...document.querySelectorAll('.cd-session')].map(r => { const b = r.querySelector('.cd-open-terminal button'); return [b.disabled, b.title]; })")
        results[f"{t}: Open in a terminal is on for an idle conversation only, and says why it is off"] = buttons == [[False, "Continue this conversation in your terminal"], [True, "Another program has it open"], [True, "A run of KAgent uses it now"], [True, "Its folder is gone"]]
        STATE["terminal"].clear()
        await page.js(f"{first}.querySelector('.cd-open-terminal button').click()")
        await page.until(f"!!{first}.querySelector('.cd-terminal-said')", "the answer")
        results[f"{t}: the owner's click posts the tool and the whole id, and says where it opened"] = STATE["terminal"] == [{"tool": "claude", "sessionId": HISTORY[0]["id"]}] and await page.js(f"{first}.querySelector('.cd-terminal-said').textContent") == "Opened in konsole."
        await lib.in_themes(page, results, f"{t}: the page does not scroll sideways", "document.documentElement.scrollWidth <= innerWidth")
        await page.js("document.querySelector('.cd-sessions').scrollIntoView({block: 'start'})")
        await page.shot(f"history-{theme}-{w}")


async def header_checks(env, results, theme, STATE, SESSIONS, MESSAGES, DETAIL):
    """The session of an ended coder run (coders.md section 7.4): its header says what it resumed and has Open in a terminal; a refusal
    of the daemon is shown."""
    page = env.page
    t = f"1200x820 {theme} header"
    await env.size(1200, 820)
    sessions = json.loads(json.dumps(SESSIONS))
    sessions["c1"]["coder"].update({"sessionId": "5678abcd-81c0-7800-8aa1-bbab2a035a53", "resume": "5678abcd-81c0-7800-8aa1-bbab2a035a53"})
    await env.open(theme, sessions=sessions, messages=MESSAGES, details=json.loads(json.dumps(DETAIL)), path="chat/c1")
    await page.until("!!document.querySelector('.agent-readonly .cd-open-terminal button')", "the header button")
    results[f"{t}: the header says which conversation the run resumed"] = "It resumes the conversation 5678abcd." in await page.js("document.querySelector('.agent-readonly').textContent")
    STATE["terminal"].clear()
    await page.js("document.querySelector('.agent-readonly .cd-open-terminal button').click()")
    await page.until("!!document.querySelector('.agent-readonly .cd-terminal-said')", "the refusal")
    said = await page.js("(() => { const e = document.querySelector('.agent-readonly .cd-terminal-said'); return [e.dataset.ok, e.textContent]; })()")
    results[f"{t}: the click posts the run's conversation and a refusal says why"] = STATE["terminal"] == [{"tool": "claude", "sessionId": "5678abcd-81c0-7800-8aa1-bbab2a035a53"}] and said[0] == "false" and said[1].startswith("in use")
    await page.shot(f"header-terminal-{theme}")
