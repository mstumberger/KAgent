#!/usr/bin/env python3
"""Settings -> Agents and the card of an outside agent (agent-integration.md sections 2, 5 and 6), in headless Chrome against the mocked
API (picker_web_lib.py; this suite adds the `/api/agent-tokens` routes through its `ROUTES` hook). Dark and light at 1200x820, and 700x500;
screenshots go to /tmp/kagent-v003-agents-web-shots/. Run from the repo root with KAGENT_DIST set to a build of web/
(`npx vite build --outDir <dir>`) and the two port variables."""
import tempfile
import asyncio, json, sys
import picker_web_lib as lib
from picker_web_lib import Env, calls, report

HASH = "&view=settings&section=outside-agents"
GROUPS = ["system", "kernel", "services", "files", "hardware", "change"]
DEF = {"read": ["system", "kernel", "services", "files", "hardware"], "propose": ["services", "change"]}
STATE = {"tokens": [], "recent": [], "proposals": [], "defaults": dict(DEF), "locks": []}
SECRET = "at_" + "ab" * 32
REASON = "the **service** hangs <img src=x onerror=window.__pwned=1> [click](http://evil.example)"


def view():
    return {"tokens": STATE["tokens"], "defaults": STATE["defaults"], "configured": {"read": [], "propose": []}, "eligible": GROUPS, "recent": STATE["recent"],
            "proposals": STATE["proposals"], "locks": STATE["locks"], "limits": {"requestsPerMinute": 60, "concurrentCalls": 4, "answerBytes": 16384, "bytesPerMinute": 262144}}


def route(method, path, body):
    if path == "/api/agent-tokens" and method == "GET":
        return 200, view()
    if path == "/api/agent-tokens" and method == "POST":
        lib.CALLS.append(f"POST /api/agent-tokens {json.dumps(body, sort_keys=True)}")
        t = {"id": "a_1a2b3c4d", "name": body["name"], "createdAt": "2026-11-29T09:00:00Z", "expiresAt": "2026-12-29T09:00:00Z" if body.get("expiresInDays") else None, "lastUsedAt": None, "allow": {}}
        STATE["tokens"].append(t)
        return 201, dict(t, token=SECRET)
    if path.startswith("/api/agent-tokens/") and path.endswith("/unlock") and method == "POST":
        lib.CALLS.append(f"POST {path}")
        tid = path.split("/")[3]
        STATE["locks"] = [l for l in STATE["locks"] if l["tokenId"] != tid]
        return 200, {"ok": True}
    if path.startswith("/api/agent-tokens/") and method == "PUT":
        lib.CALLS.append(f"PUT {path} {json.dumps(body, sort_keys=True)}")
        STATE["tokens"][0]["allow"] = body["allow"]
        return 200, STATE["tokens"][0]
    if path.startswith("/api/agent-tokens/") and method == "DELETE":
        lib.CALLS.append(f"DELETE {path}")
        STATE["tokens"] = []
        return 200, {}
    if path == "/api/settings" and method == "PUT" and "agents" in (body or {}):
        lib.CALLS.append(f"PUT /api/settings {json.dumps(body, sort_keys=True)}")
        STATE["defaults"].update(body["agents"]["allow"])
        return 200, lib.STUB["settings"]
    if path.startswith("/api/approvals/") and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body, sort_keys=True)}")
        return 200, {}
    return None


lib.ROUTES.append(route)


def button(label):
    return f"[...document.querySelectorAll('button')].find(b => b.textContent.trim() === {json.dumps(label)})"


async def emit(page, ev):
    await page.js(f"window.__emit({json.dumps(ev)})")
    await asyncio.sleep(0.25)


async def checks(env, results, theme):
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    STATE.update(tokens=[], recent=[], proposals=[], defaults=dict(DEF), locks=[])
    lib.APPROVALS[:] = []
    await env.open(theme, hash=HASH)
    await page.until("[...document.querySelectorAll('.ui-card h3')].some(h => h.textContent === 'Agent tokens')", "the tokens card")
    await page.until("document.body.innerText.includes('No agent has a token.')", "the empty list")
    text = await page.js("document.body.innerText")
    results[f"{t}: the page says a token reaches nothing else, and nothing is listed or waits"] = "reaches nothing else of KAgent" in text and "Nothing waits." in text
    await page.shot(f"empty-{theme}")

    await page.js("(() => { const i = document.querySelector('input[aria-label=\"Token name\"]'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, 'claude-code'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await lib.dd_set(page, "button[aria-label=\"Token expiry\"]", "30")
    await page.js(f"{button('Make a token')}.click()")
    await page.until("!!document.querySelector('.ag-new')", "the new token")
    results[f"{t}: the token is made with its name and expiry and shown once with the file and the MCP line"] = (
        'POST /api/agent-tokens {"expiresInDays": 30, "name": "claude-code"}' in calls()
        and SECRET in await page.js("document.querySelector('.ag-secret').innerText")
        and "shown once" in await page.js("document.querySelector('.ag-new').innerText")
        and "KAGENT_AGENT_TOKEN_FILE" in await page.js("document.querySelector('.ag-new').innerText")
    )
    await page.shot(f"made-{theme}")
    await page.js(f"{button('I saved it')}.click()")
    await page.until("!document.querySelector('.ag-new')", "the panel is gone")
    body = await page.js("document.body.innerText + document.body.innerHTML")
    results[f"{t}: after 'I saved it' no token is on the page, and the list shows the defaults and never used"] = SECRET not in body and "Last used never" in body and "(the defaults)" in body and "May propose: services, change" in body
    await page.shot(f"listed-{theme}")

    # The groups of the token.
    await page.js(f"{button('Groups')}.click()")
    await page.until("!!document.querySelector('.ag-editor')", "the editor")
    await page.js("[...document.querySelectorAll('.ag-editor .ag-groups')][1].querySelectorAll('input')[3].click()")
    await page.js(f"{button('Save groups')}.click()")
    await asyncio.sleep(0.4)
    results[f"{t}: Save groups sends the lists of that token"] = any(c.startswith("PUT /api/agent-tokens/a_1a2b3c4d") and '"propose": ["services", "change", "files"]' in c for c in calls())
    await page.js(f"{button('Groups')}.click()")
    await page.until("!!document.querySelector('.ag-editor')", "the editor again")
    await page.js(f"{button('Use the defaults')}.click()")
    await asyncio.sleep(0.4)
    results[f"{t}: Use the defaults sends null lists"] = any(c.endswith('{"allow": {"propose": null, "read": null}}') for c in calls())

    # The default of agents.allow.
    await page.js("document.querySelectorAll('.ui-card')[2].querySelectorAll('.ag-groups')[1].querySelectorAll('input')[3].click()")
    await asyncio.sleep(0.4)
    results[f"{t}: a default group is saved as settings.agents.allow"] = any(c.startswith("PUT /api/settings") and '"agents": {"allow": {"propose": ["services", "change", "files"]}}' in c for c in calls())

    # Recent requests and a proposal that waits, with the card of the agent.
    STATE["recent"] = [{"ts": "2026-11-29T09:30:00Z", "tokenId": "a_1a2b3c4d", "token": "claude-code", "route": "/api/agent/status", "status": 200}]
    STATE["proposals"] = [{"id": "p_1", "tokenId": "a_1a2b3c4d", "token": "claude-code", "reason": REASON, "state": "pending_approval", "via": None, "createdAt": "2026-11-29T09:31:00Z", "expiresAt": "2026-11-29T09:46:00Z", "requestId": "r1", "calls": [{"tool": "systemd", "summary": "restart nginx", "risk": "medium"}]}]
    lib.APPROVALS[:] = [{"requestId": "r1", "sessionId": "agent:a_1a2b3c4d", "tool": "systemd", "kind": "tool", "input": [{"tool": "systemd", "input": {"action": "restart", "unit": "nginx"}}], "summary": "Agent claude-code asks: restart nginx", "reason": "an outside agent asks", "risk": "medium", "privileged": False, "canRemember": False, "ruleKey": "", "agent": {"name": "claude-code", "reason": REASON, "tokenId": "a_1a2b3c4d", "proposalId": "p_1"}}]
    await emit(page, {"type": "agentsChanged"})
    await emit(page, {"type": "approvalRequested", "requestId": "r1", "sessionId": "agent:a_1a2b3c4d", "tool": "systemd", "summary": "", "risk": "medium", "reason": "", "canRemember": False, "privileged": False})
    await page.until("!!document.querySelector('.approval-card.agent')", "the card of the agent")
    card = await page.js("document.querySelector('.approval-card.agent').innerText")
    results[f"{t}: the card says who asks, what will run, and marks the agent's words"] = "claude-code" in card and "outside KAgent" in card and "restart" in card and "The agent says (its own words, not KAgent's)" in card
    results[f"{t}: the agent's words are plain text: no image, no link, no script ran"] = await page.js("!document.querySelector('.approval-agent-says img, .ag-says img, .approval-agent-says a, .ag-says a') && !window.__pwned") and "**service**" in card
    results[f"{t}: the card offers Allow once and Deny and no 'Always' or 'This session'"] = "Allow once" in card and "Deny" in card and "Always" not in card and "This session" not in card
    results[f"{t}: recent requests and the proposal are listed"] = "status" in await page.js("document.querySelector('.ag-recent').innerText") and "pending approval" in await page.js("document.querySelector('.ag-proposals').innerText")
    await page.shot(f"card-{theme}")
    await page.js("[...document.querySelectorAll('.approval-card.agent button')].find(b => b.textContent.trim() === 'Deny').click()")
    await asyncio.sleep(0.4)
    results[f"{t}: Deny answers the card with deny (the owner's route)"] = 'POST /api/approvals/r1 {"decision": "deny"}' in calls()

    # Revoke asks first.
    await page.js(f"{button('Revoke')}.click()")
    await page.until("!!document.querySelector('.ui-confirm-backdrop')", "the confirm")
    results[f"{t}: Revoke asks first and names the token"] = "Revoke claude-code?" in await page.js("document.querySelector('.ui-confirm-backdrop').innerText") and not any(c.startswith("DELETE") for c in calls())
    await page.js("[...document.querySelectorAll('.ui-confirm-backdrop button')].find(b => b.textContent.trim() === 'Cancel').click()")
    await asyncio.sleep(0.2)
    results[f"{t}: Cancel keeps the token"] = not any(c.startswith("DELETE") for c in calls())
    await page.js(f"{button('Revoke')}.click()")
    await page.until("!!document.querySelector('.ui-confirm-backdrop')", "the confirm again")
    await page.js("[...document.querySelectorAll('.ui-confirm-backdrop button')].find(b => b.textContent.trim() === 'Revoke').click()")
    await page.until("document.body.innerText.includes('No agent has a token.')", "the empty list after the revoke")
    results[f"{t}: confirming revokes the token (DELETE)"] = "DELETE /api/agent-tokens/a_1a2b3c4d" in calls()


LOCKS = [
    {"tokenId": "wrong", "name": "wrong agent tokens", "until": "2026-11-29T10:05:00Z", "secs": 60, "level": 1, "reason": "wrong"},
    {"tokenId": "a_1", "name": "claude-code", "until": "2026-11-29T10:12:00Z", "secs": 120, "level": 2, "reason": "limits"},
]


async def locks(env, results, theme):
    """A token locked after a flood and the lock of wrong tokens (agent-integration.md section 3.2): shown, unlocked by the owner, and
    the notice's Unlock button posts to the same route."""
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    STATE.update(tokens=[{"id": "a_1", "name": "claude-code", "createdAt": "2026-11-29T09:00:00Z", "expiresAt": None, "lastUsedAt": None, "allow": {}}], recent=[], proposals=[], locks=[dict(l) for l in LOCKS])
    lib.APPROVALS[:] = []
    await env.open(theme, hash=HASH)
    await page.until("!!document.querySelector('.ag-token') && !!document.querySelector('.ag-lock')", "the locked token and the lock of wrong tokens")
    row = await page.js("document.querySelector('.ag-token').innerText")
    line = await page.js("document.querySelector('.ag-lock[data-lock=wrong]').innerText")
    results[f"{t}: a locked token says locked, until when and why, with Unlock"] = "locked" in row and "Locked until" in row and "kept running into its limits" in row and "Unlock" in row and "active" not in row
    results[f"{t}: the lock of wrong tokens is a line above the list that says real tokens still work, with Unlock"] = "Wrong agent tokens are refused until" in line and "Real agent tokens still work" in line and "Unlock" in line
    await page.shot(f"locked-{theme}")
    await page.js("[...document.querySelectorAll('.ag-token button')].find(b => b.textContent.trim() === 'Unlock').click()")
    await page.until("document.querySelector('.ag-token').innerText.includes('active')", "the token unlocked")
    results[f"{t}: Unlock of a token posts its unlock route and the token is active again"] = "POST /api/agent-tokens/a_1/unlock" in calls()
    await page.js("[...document.querySelectorAll('.ag-lock button')].find(b => b.textContent.trim() === 'Unlock').click()")
    await page.until("!document.querySelector('.ag-lock')", "the wrong-token line gone")
    results[f"{t}: Unlock of the wrong tokens posts the route of the wrong count and the line is gone"] = "POST /api/agent-tokens/wrong/unlock" in calls()
    # The notice the daemon raises once, with its button.
    STATE["locks"] = [dict(LOCKS[1])]
    await emit(page, {"type": "notice", "level": "warn", "kind": "error", "key": "agent-lock:a_1", "text": "Agent token 'claude-code' kept running into its limits and is locked for 1 minute.",
                      "action": {"label": "Unlock", "path": "/api/agent-tokens/a_1/unlock", "body": {}}})
    await page.until("[...document.querySelectorAll('.toast')].some(x => x.innerText.includes('locked for 1 minute'))", "the notice")
    before = calls().count("POST /api/agent-tokens/a_1/unlock")
    await page.js("[...[...document.querySelectorAll('.toast')].find(x => x.innerText.includes('locked for 1 minute')).querySelectorAll('button')].find(b => b.textContent.trim() === 'Unlock').click()")
    await asyncio.sleep(0.5)
    results[f"{t}: the notice's Unlock button posts the unlock route"] = calls().count("POST /api/agent-tokens/a_1/unlock") == before + 1


async def narrow(env, results, theme):
    page = env.page
    await env.size(700, 500)
    STATE.update(tokens=[{"id": "a_1", "name": "claude-code", "createdAt": "2026-11-29T09:00:00Z", "expiresAt": None, "lastUsedAt": None, "allow": {}}], recent=[], proposals=[], locks=[])
    lib.APPROVALS[:] = []
    await env.open(theme, hash=HASH)
    await page.until("!!document.querySelector('.ag-token')", "the page at 700x500")
    results[f"700x500 {theme}: the page does not scroll sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"narrow-{theme}")


SHAPE = {"format": "json", "fields": [{"name": "verdict", "pointer": "/verdict", "type": "string", "required": True}]}
JUDGE = {"name": "judge", "description": "Judges a change", "builtIn": False, "source": "user", "model": "", "toolGroups": [], "maxIterations": 25, "prompt": ""}
FACT = {"v": 1, "session": "c9", "profile": "judge", "contractHash": "x", "at": "2026-11-29T09:00:00Z", "valid": False, "problems": ["risk: missing"], "fields": {"risk": None, "verdict": "<b>pass</b>"}, "missing": ["risk"], "retried": True}
SAVED = {"judge": dict(JUDGE)}


def shape_route(method, path, body):
    if path == "/api/agents" and method == "GET":
        return 200, {"agents": list(SAVED.values()), "invalid": []}
    if path == "/api/agents/judge" and method == "PUT":
        lib.CALLS.append(f"PUT {path} {json.dumps(body, sort_keys=True)}")
        SAVED["judge"] = dict(JUDGE, **({"output": body["output"]} if body.get("output") else {}))
        return 200, SAVED["judge"]
    if path == "/api/sessions/c9/answer" and method == "GET":
        lib.CALLS.append(f"GET {path}")
        return 200, FACT
    return None


lib.ROUTES.append(shape_route)

REPORT = '[Agent "Judge it" done in 4 s]\nagent c9, profile judge\nThe answer did not follow the profile\'s output contract: risk: missing\nFields: risk=null, verdict="pass"\nI looked.'
JUDGED = {"s1": [{"id": "u1", "role": "user", "content": "judge it"},
                 {"id": "a1", "role": "assistant", "content": "", "toolCalls": [{"id": "call1", "name": "agent_run", "input": {"description": "Judge it", "prompt": "x"}}]},
                 {"id": "t1", "role": "tool", "toolCallId": "call1", "toolName": "agent_run", "content": REPORT}]}


async def answer_shape(env, results, theme):
    """The answer shape of a subagent profile (agents.md section 12): the editor's rows and the fields on the Agents card."""
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    SAVED["judge"] = dict(JUDGE)
    await env.open(theme, hash="&view=settings&section=agents")
    row = "[...document.querySelectorAll('.sb-name')].find(n => n.textContent.trim() === 'judge')"
    await page.until(f"!!{row}", "the profile in the list")
    await page.js(f"{row}.closest('button').click()")
    await page.until(f"!!{button('Add a field')}", "the editor")
    await page.js(f"{button('Add a field')}.click()")
    await page.until("!!document.querySelector('input[aria-label=\"Field 1 name\"]')", "a field row")

    async def type_in(label, value):
        await page.js(f"(() => {{ const i = document.querySelector('input[aria-label=\"{label}\"]'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, {json.dumps(value)}); i.dispatchEvent(new Event('input', {{bubbles: true}})); }})()")

    await type_in("Field 1 name", "Bad Name")
    await page.js("document.querySelector('.sb-editor button[type=submit]').click()")
    await asyncio.sleep(0.3)
    results[f"{t}: a bad field name is said at the form and nothing is sent"] = "lowercase letter" in await page.js("document.querySelector('.sb-editor').innerText") and not any(c.startswith("PUT /api/agents/judge") for c in calls())
    await type_in("Field 1 name", "verdict")
    await type_in("Field 1 pointer", "/verdict")
    await page.shot(f"shape-{theme}")
    await page.js("document.querySelector('.sb-editor button[type=submit]').click()")
    await asyncio.sleep(0.4)
    sent = [c for c in calls() if c.startswith("PUT /api/agents/judge")]
    results[f"{t}: Save sends the shape"] = bool(sent) and json.dumps(SHAPE, sort_keys=True) in sent[-1]

    await env.open(theme, messages=JUDGED)
    await page.until("!!document.querySelector('.agent-card[data-child=c9] [data-answer]')", "the fields on the card")
    text = await page.js("document.querySelector('.agent-card[data-child=c9] [data-answer]').innerText")
    results[f"{t}: the card shows the fields of the fact and that the shape was not followed"] = "Did not follow its answer shape: risk: missing" in text and "verdict" in text and "not there" in text
    results[f"{t}: a field value is plain text"] = "<b>pass</b>" in text and await page.js("!document.querySelector('.agent-answer b')")
    await page.shot(f"shape-card-{theme}")


async def main():
    results = {}
    async with Env("kagent-agents", tempfile.gettempdir() + "/kagent-v003-agents-web-shots") as env:
        for theme in ("dark", "light"):
            await checks(env, results, theme)
            await locks(env, results, theme)
            await narrow(env, results, theme)
            await answer_shape(env, results, theme)
        errors = list(env.page.errors)
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
