#!/usr/bin/env python3
"""Coding agents (coders.md; S35 and W4): Settings -> Coding agents, a coder run's card and its session, and the coder worker on the
board, in headless Chrome against the mocked API.

The mock and the page driver are picker_web_lib.py; this suite adds `GET /api/coders` and `POST /api/coders/test` to it (its `ROUTES`
hook). The window's event stream is its FAKE_WS, so a check feeds the page the events the daemon would send (`window.__emit`).
Dark and light at 1200x820, and 700x500 for the settings page; screenshots go to /tmp/kagent-v003-coders-shots/. Run from the repo
root with KAGENT_DIST set to a build of web/ (`npx vite build --outDir <dir>`). No real tool is started: everything is the mock's."""
import asyncio, json, sys
import picker_web_lib as lib
from picker_web_lib import Env, calls, report

HASH = "&view=settings&section=coders"
NOW = "2026-11-28T10:00:00Z"
PROFILES = [{"name": f"{t}-{m}", "description": f"{label}: {what}.", "builtIn": True, "source": "builtin", "tool": t, "mode": m, "model": "", "skipPermissions": False}
            for t, label in (("claude", "Claude Code"), ("agy", "Antigravity"), ("opencode", "OpenCode"))
            for m, what in (("plan", "reads the project and answers; changes nothing"), ("edit", "edits files in the project folder and runs its tests and builds"))]
TOOLS = [
    {"tool": "claude", "label": "Claude Code", "state": "installed", "installed": True, "path": "/home/me/.local/bin/claude", "version": "2.1.332 (Claude Code)", "installLink": "https://docs.claude.com/en/docs/claude-code/setup", "reason": None},
    {"tool": "agy", "label": "Antigravity", "state": "not_installed", "installed": False, "path": None, "version": None, "installLink": "https://antigravity.google", "reason": None},
    {"tool": "opencode", "label": "OpenCode", "state": "not_supported", "installed": False, "path": "/usr/bin/opencode", "version": "0.1.0", "installLink": "https://opencode.ai", "reason": "its help does not print --format"},
    {"tool": "codex", "label": "Codex", "state": "comes_with_s36", "installed": False, "path": None, "version": None, "installLink": None, "reason": "its adapter comes with S36"},
]
STATE = {"puts": [], "test": {"tool": "claude", "installed": True, "version": "2.1.332 (Claude Code)", "ok": True, "seconds": 7, "reply": "OK"}}


def route(method, path, body):
    if path == "/api/coders" and method == "GET":
        return 200, {"tools": TOOLS, "profiles": PROFILES, "invalid": [], "running": [], "defaultProfile": "claude-edit", "timeoutMin": 60}
    if path == "/api/settings" and method == "PUT" and "coders" in (body or {}):
        STATE["puts"].append(body["coders"])
        lib.merge(lib.STUB["settings"], body)
        return 200, lib.STUB["settings"]
    if path == "/api/coders/test" and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body)}")
        if not body.get("run"):
            return 200, {"tool": body["tool"], "installed": True, "path": "/home/me/.local/bin/claude", "version": "2.1.332 (Claude Code)", "state": "installed"}
        return 200, STATE["test"]
    return None


lib.ROUTES.append(route)


async def settings_checks(env, results, theme):
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    lib.STUB["settings"].pop("coders", None)
    STATE["puts"].clear()
    await env.open(theme, hash=HASH)
    await page.until("!!document.querySelector('.cd-tool[data-tool=codex]')", "the tools")
    states = await page.js("[...document.querySelectorAll('.cd-tool')].map(e => e.dataset.tool + ':' + e.dataset.state)")
    results[f"{t}: each tool is listed with its state, and Codex as coming with S36"] = states == ["claude:installed", "agy:not_installed", "opencode:not_supported", "codex:comes_with_s36"]
    results[f"{t}: an installed tool shows its version and path"] = await page.js("(() => { const e = document.querySelector('.cd-tool[data-tool=claude]'); return [e.querySelector('[data-fact=version]').textContent, e.querySelector('[data-fact=path]').textContent]; })()") == ["2.1.332 (Claude Code)", "/home/me/.local/bin/claude"]
    link = await page.js("(() => { const a = document.querySelector('.cd-tool[data-tool=agy] [data-fact=link]'); return [a.href, a.rel, a.target]; })()")
    results[f"{t}: a tool that is not installed shows the link to install it, and KAgent never installs it"] = link[0] == "https://antigravity.google/" and "noopener" in link[1] and "never installs" in await page.js("document.querySelector('.cd-tool[data-tool=agy]').textContent")
    results[f"{t}: a version that is not supported says which option is missing"] = "its help does not print --format" in await page.js("document.querySelector('.cd-tool[data-tool=opencode] [data-fact=reason]').textContent")
    results[f"{t}: only an installed tool has Check and Test"] = await page.js("[...document.querySelectorAll('.cd-tool')].map(e => e.querySelectorAll('.cd-test button').length)") == [2, 0, 0, 0]
    profiles = await page.js("[...document.querySelectorAll('.cd-profiles tbody tr')].map(r => r.dataset.profile)")
    results[f"{t}: the shipped profiles are listed (plan and edit of each tool)"] = profiles == [p["name"] for p in PROFILES]
    text = (await page.js("document.querySelector('main, .settings-page, body').innerText")).lower()
    results[f"{t}: no control on the page skips a tool's permission checks"] = not any(w in text for w in ("dangerously", "skip permission", "bypass"))
    await page.shot(f"settings-{theme}")
    # Check and Test
    await page.js("document.querySelector('button[aria-label=\"Check Claude Code\"]').click()")
    await page.until("!!document.querySelector('.cd-result')", "the check")
    shown = await page.js("document.querySelector('.cd-result').textContent")
    results[f"{t}: Check posts the probe (run false) and shows what it found"] = 'POST /api/coders/test {"tool": "claude", "run": false}' in calls() and "2.1.332" in shown
    STATE["test"] = {"tool": "claude", "installed": True, "ok": False, "seconds": 2, "error": "the tool exited at once: Error: not logged in"}
    await page.js("document.querySelector('button[aria-label=\"Test Claude Code\"]').click()")
    await page.until("!!document.querySelector('.cd-result[data-ok=false]')", "the failing test")
    results[f"{t}: Test posts run true; a failure says which step failed and why"] = 'POST /api/coders/test {"tool": "claude", "run": true}' in calls() and "not logged in" in await page.js("document.querySelector('.cd-result').textContent")
    STATE["test"] = {"tool": "claude", "installed": True, "version": "2.1.332 (Claude Code)", "ok": True, "seconds": 7, "reply": "OK"}
    await page.js("document.querySelector('button[aria-label=\"Test Claude Code\"]').click()")
    await page.until("!!document.querySelector('.cd-result[data-ok=true]')", "the passing test")
    results[f"{t}: a passing Test shows the answer and its time"] = "It answered" in await page.js("document.querySelector('.cd-result').textContent") and "7 s" in await page.js("document.querySelector('.cd-result').textContent")
    # the limits
    save = "[...document.querySelectorAll('form.ui-form button')].find(b => b.textContent === 'Save')"
    results[f"{t}: Save is off until something changes"] = await page.js(f"{save}.disabled")
    await page.js("(() => { const i = document.querySelector('input[aria-label=\"Time limit in minutes\"]'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, '5000'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    results[f"{t}: a time limit out of range keeps Save off and says so"] = await page.js(f"{save}.disabled") and "whole numbers" in await page.js("document.querySelector('.ui-inline-bad').textContent")
    await page.js("(() => { const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; let i = document.querySelector('input[aria-label=\"Time limit in minutes\"]'); set.call(i, '90'); i.dispatchEvent(new Event('input', {bubbles: true})); i = document.querySelector('input[aria-label=\"Claude Code binary\"]'); set.call(i, 'claude'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    results[f"{t}: a binary that is not an absolute path keeps Save off"] = await page.js(f"{save}.disabled")
    await page.js("(() => { const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; const i = document.querySelector('input[aria-label=\"Claude Code binary\"]'); set.call(i, '/opt/claude'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await page.until(f"!{save}.disabled", "Save is on")
    await page.js(f"{save}.click()")
    await asyncio.sleep(0.5)
    sent = STATE["puts"][-1] if STATE["puts"] else {}
    results[f"{t}: Save puts the section (limit, cap, default profile, binaries)"] = sent.get("timeoutMin") == 90 and sent.get("claudeBinary") == "/opt/claude" and sent.get("launchesPerMinute") == 6 and sent.get("defaultProfile") == "claude-edit"
    await page.shot(f"settings-saved-{theme}")


async def narrow_checks(env, results, theme):
    page = env.page
    t = f"700x500 {theme}"
    await env.size(700, 500)
    await env.open(theme, hash=HASH)
    await page.until("!!document.querySelector('.cd-tool[data-tool=codex]')", "the tools at 700x500")
    results[f"{t}: the page does not scroll sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"settings-narrow-{theme}")


COMMAND = {"id": "u1", "role": "user", "content": "use Claude Code to add a unit test for the parser"}
CALL = {"id": "a1", "role": "assistant", "content": "", "toolCalls": [{"id": "call1", "name": "coder_run", "input": {"description": "Add a parser test", "prompt": "add a test"}}]}
RESULT = {"id": "t1", "role": "tool", "toolCallId": "call1", "toolName": "coder_run", "content": json.dumps({"agentId": "c1", "status": "running", "title": "Add a parser test", "profile": "claude-edit"})}
SESSIONS = {"s1": {"title": "Parser tests", "updatedAt": "2026-11-28T09:00:00Z"},
            "c1": {"title": "Add a parser test", "updatedAt": "2026-11-28T07:00:00Z", "origin": "subagent", "parent": "s1", "coder": {"tool": "claude", "sessionId": None, "profile": "claude-edit", "project": "/home/me/code/kagent"}}}
MESSAGES = {"s1": [COMMAND, CALL, RESULT], "c1": [{"id": "m1", "role": "user", "content": "Your job:\nadd a test"}, {"id": "m2", "role": "assistant", "content": "I will read the parser first."}]}
DETAIL = {"c1": {"child": {"id": "c1", "title": "Add a parser test", "profile": "claude-edit", "status": "running", "startedAt": NOW, "tool": "claude"}, "job": "Add a parser test", "todo": [], "transcript": []}}


def child(status="running", **kw):
    return {"id": "c1", "title": "Add a parser test", "profile": "claude-edit", "tool": "claude", "startedAt": NOW, "status": status, **kw}


async def emit(page, ev):
    await page.js(f"window.__emit({json.dumps(ev)})")
    await asyncio.sleep(0.15)


async def card_checks(env, results, theme):
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    await env.open(theme, sessions=SESSIONS, messages=MESSAGES, details=json.loads(json.dumps(DETAIL)))
    await emit(page, {"type": "subagentUpdated", "sessionId": "s1", "child": child(), "status": "running"})
    await page.until("!!document.querySelector('.agent-card[data-child=c1]')", "the card")
    results[f"{t}: a coder_run call shows a card with its profile and says it is a coding agent"] = await page.js("(() => { const c = document.querySelector('.agent-card[data-child=c1]'); return [c.querySelector('.agent-profile').textContent, !!c.querySelector('.agent-tool')]; })()") == ["claude-edit", True]
    await emit(page, {"type": "subagentUpdated", "sessionId": "s1", "status": "running", "child": child(lastAction={"tool": "Edit", "summary": "Edit: src/parser.rs", "status": "running", "at": NOW}, files=[{"path": "/p/src/parser.rs", "changed": True}, {"path": "/p/src/lib.rs", "changed": False}], tail=["I will read the parser first.", "Now adding the test."])})
    await page.until("!!document.querySelector('.agent-card[data-child=c1] .coder-tail li')", "the live part")
    live = await page.js("(() => { const c = document.querySelector('.agent-card[data-child=c1] .coder-live'); return [c.querySelector('.agent-doing').textContent, c.querySelector('.coder-files').textContent, [...c.querySelectorAll('.coder-tail li')].map(l => l.textContent)]; })()")
    results[f"{t}: a running coder shows its current action, the files it touched and the tail of its messages"] = live == ["Doing: Edit: src/parser.rs", "2 files: edited parser.rs, read lib.rs", ["I will read the parser first.", "Now adding the test."]]
    await page.shot(f"card-running-{theme}")
    await emit(page, {"type": "subagentUpdated", "sessionId": "s1", "status": "running", "child": child(lastAction={"tool": "Bash", "summary": "Bash: cargo test", "status": "running", "at": NOW}, tail=["Now adding the test.", "Running the tests."])})
    await page.until("document.querySelector('.agent-card[data-child=c1] .agent-doing').textContent.includes('cargo test')", "the card follows the stream")
    results[f"{t}: the card follows subagentUpdated (action and tail move on)"] = await page.js("[...document.querySelectorAll('.agent-card[data-child=c1] .coder-tail li')].map(l => l.textContent)") == ["Now adding the test.", "Running the tests."]
    # Stop on the card
    await page.js("document.querySelector('.agent-card[data-child=c1] button.agent-stop').click()")
    await asyncio.sleep(0.3)
    results[f"{t}: Stop on the card posts the stop of the run"] = "POST /api/sessions/s1/subagents/c1/stop" in calls()
    # the end
    await emit(page, {"type": "subagentUpdated", "sessionId": "s1", "status": "done", "child": child("done", endedAt="2026-11-28T10:01:00Z")})
    await page.until("document.querySelector('.agent-card[data-child=c1]').dataset.status === 'done'", "done")
    results[f"{t}: when it ended the live part and Stop are gone"] = await page.js("!document.querySelector('.agent-card[data-child=c1] .coder-live') && !document.querySelector('.agent-card[data-child=c1] button.agent-stop')")
    await page.shot(f"card-done-{theme}")
    # the session of the run: read-only, and the box under the transcript says a coder cannot be told
    await page.js("document.querySelector('.agent-card[data-child=c1] .agent-open').click()")
    await asyncio.sleep(0.5)
    await env.open(theme, sessions=SESSIONS, messages=MESSAGES, details=json.loads(json.dumps(DETAIL)), hash="")
    await page.js("window.location.hash = window.location.hash + '&session=c1'")


async def pane_checks(env, results, theme):
    page = env.page
    t = f"1200x820 {theme}"
    await env.open(theme, sessions=SESSIONS, messages=MESSAGES, details=json.loads(json.dumps(DETAIL)))
    await emit(page, {"type": "subagentUpdated", "sessionId": "s1", "status": "running", "child": child(lastAction={"tool": "Edit", "summary": "Edit: src/parser.rs", "status": "running", "at": NOW}, tail=["Now adding the test."])})
    await page.until("!!document.querySelector('.work-capsule')", "the capsule")
    await page.click(".work-capsule")
    await page.until("!!document.querySelector('.agent-row[data-child=c1]')", "the row")
    results[f"{t}: the Agents section shows the tail of a running coder under its line"] = await page.js("[...document.querySelectorAll('.agent-row[data-child=c1] .coder-tail li')].map(l => l.textContent)") == ["Now adding the test."]
    await page.js("document.querySelector('.agent-row[data-child=c1] .work-line-main').click()")
    await page.until("!!document.querySelector('form.worker-tell')", "the worker pane")
    off = await page.js("(() => { const t = document.querySelector('form.worker-tell textarea'); return [t.disabled, t.placeholder, [...document.querySelectorAll('form.worker-tell button')].every(b => b.disabled)]; })()")
    results[f"{t}: a coding agent cannot be told or interrupted: the box is off and says why"] = off[0] is True and "cannot be told something while it works" in off[1] and off[2] is True
    await page.shot(f"worker-pane-{theme}")


def board_state():
    task = {"id": "T1", "title": "Add the test", "description": "d", "doneWhen": ["it passes"], "dependsOn": [], "files": [], "ticket": None, "kaTicket": None, "state": "implementing", "round": 1, "extraRounds": 0, "accepted": False,
            "error": "", "rounds": [], "workers": [{"role": "implementer", "session": "cw1", "round": 1, "startedAt": NOW, "endedAt": None}], "progress": [], "changedFiles": [], "startedAt": NOW, "endedAt": None}
    steps = [{"id": "build", "role": "implementer", "worker": {"kind": "coder", "profile": "claude-edit"}, "model": None, "gate": None},
             {"id": "review", "role": "reviewer", "worker": {"kind": "subagent", "profile": "reviewer"}, "model": None, "gate": None},
             {"id": "wrap", "role": "orchestrator", "worker": None, "model": None, "gate": None}]
    run = {"id": "run_cc1", "title": "Add a parser test", "workflow": "implement-review-coder", "project": "/home/me/code/kagent", "state": "working", "reason": "", "ticket": None, "goal": "Add a parser test", "originSession": None,
           "definition": {"name": "implement-review-coder", "description": "d", "steps": steps}, "runSession": "rs1", "planSummary": "One task.", "tasks": [task], "questions": [], "messages": [], "plannerSession": None, "rejections": 0, "report": "",
           "createdAt": NOW, "updatedAt": NOW}
    return run


async def board_checks(env, results, theme):
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    wf = [{"name": "implement-review-coder", "description": "Claude Code implements, a subagent reviews.", "shipped": True, "steps": board_state()["definition"]["steps"]}]
    children = {"rs1": [{"id": "cw1", "title": "Implement T1: Add the test", "profile": "claude-edit", "tool": "claude", "status": "running", "startedAt": NOW,
                         "lastAction": {"tool": "Edit", "summary": "Edit: src/parser.rs", "status": "running", "at": NOW}, "files": [{"path": "/p/src/parser.rs", "changed": True}], "tail": ["Reading the parser."]}]}
    await env.open(theme, runs=[board_state()], workflows=wf, run_children=children, hash="&view=runs")
    await page.until("!!document.querySelector('.rn-tree button, .rn-left button')", "the board")
    await page.js("(document.querySelector('.rn-run, .rn-left [data-run]') || document.querySelector('.rn-left button')).click()")
    await page.until("!!document.querySelector('.rn-worker[data-coder=claude]')", "the coder worker card")
    card = await page.js("(() => { const w = document.querySelector('.rn-worker[data-coder=claude]'); return [w.querySelector('.rn-agent-title').textContent, w.querySelector('.rn-agent-word').textContent, w.querySelector('.agent-doing').textContent, w.querySelector('.coder-files').textContent, [...w.querySelectorAll('.coder-tail li')].map(l => l.textContent)]; })()")
    results[f"{t}: the board's worker card of a coder shows its tool, current action, files and the tail of its messages"] = card == ["Implement T1", "claude", "Doing: Edit: src/parser.rs", "1 file: edited parser.rs", ["Reading the parser."]]
    await emit(page, {"type": "subagentUpdated", "sessionId": "rs1", "status": "running", "child": {"id": "cw1", "title": "Implement T1: Add the test", "profile": "claude-edit", "tool": "claude", "status": "running", "startedAt": NOW,
                      "lastAction": {"tool": "Bash", "summary": "Bash: cargo test", "status": "running", "at": NOW}, "files": [{"path": "/p/src/parser.rs", "changed": True}], "tail": ["Reading the parser.", "Running the tests."]}})
    await page.until("document.querySelector('.rn-worker .agent-doing').textContent.includes('cargo test')", "the card follows the stream")
    results[f"{t}: the worker card follows the stream (a new action and a longer tail)"] = await page.js("[...document.querySelectorAll('.rn-worker .coder-tail li')].map(l => l.textContent)") == ["Reading the parser.", "Running the tests."]
    await page.shot(f"board-coder-{theme}")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent.trim() === 'Stop run').click()")
    await asyncio.sleep(0.4)
    results[f"{t}: Stop on the run is posted (the coder ends with it)"] = any(c.startswith("POST /api/runs/run_cc1/stop") for c in calls())


async def main():
    results = {}
    async with Env("kagent-coders", "/tmp/kagent-v003-coders-shots") as env:
        for theme in ("dark", "light"):
            await settings_checks(env, results, theme)
            await narrow_checks(env, results, theme)
            await card_checks(env, results, theme)
            await pane_checks(env, results, theme)
            await board_checks(env, results, theme)
        errors = list(env.page.errors)
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
