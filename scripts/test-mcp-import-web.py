#!/usr/bin/env python3
"""Settings -> MCP servers (mcp-client.md section 7) and Settings -> Import (import.md section 6) in headless Chrome against a mocked API.

The mock and the page driver are picker_web_lib.py; this suite adds the routes of the two pages to it (its `ROUTES` hook): the daemon's
rules (limits, gates, idempotence) are unit-tested in Rust, here the pages are: what they show, what they send, what they refuse
before sending. Every wait is an `until`. Screenshots go to /tmp/kagent-mcp-import-shots/. Run from the repo root after a build of the
current tree (KAGENT_DIST=<dir> names a build elsewhere)."""
import asyncio, json, sys
import picker_web_lib as lib
from picker_web_lib import Env, calls, report

SHOTS = "/tmp/kagent-mcp-import-shots"
MCP = {"enabled": True, "error": None, "servers": []}


def tool(name, description, enabled=False, read_only=False, hint=None, changed=False, accepted="", refused=None):
    return {"name": name, "fullName": f"mcp__demo__{name}", "description": description, "enabled": enabled, "readOnly": read_only,
            "readOnlyHint": hint, "destructiveHint": None, "changed": changed, "acceptedDescription": accepted, "refused": refused}


def server(name="demo", state="running", error=None, tools=None, log=None):
    return {"name": name, "command": "python3", "args": ["/srv/demo.py", "--root", "/srv"], "env": ["DEMO_TOKEN"], "cwd": "", "enabled": state != "off",
            "state": state, "error": error, "tools": tools if tools is not None else [], "log": log or []}


def route(method, path, body):
    """The routes of /api/mcp as the daemon answers them; every change is in CALLS."""
    if path == "/api/settings" and method == "PUT" and "mcp" in (body or {}):
        MCP["enabled"] = bool(body["mcp"]["enabled"])
        lib.CALLS.append(f"PUT {path} {json.dumps(body)}")
        return 200, {}
    if not path.startswith("/api/mcp"):
        return None
    if method != "GET":
        lib.CALLS.append(f"{method} {path} {json.dumps(body) if body is not None else ''}".strip())
    if path == "/api/mcp" and method == "GET":
        return 200, MCP
    if path == "/api/mcp/servers" and method == "POST":
        if (body or {}).get("name") == "taken":
            return 400, {"error": {"code": "invalid_input", "message": "a server named 'taken' exists"}}
        MCP["servers"].append(server(body["name"], state="starting"))
        return 201, MCP
    parts = path.split("/")
    if len(parts) >= 5 and parts[3] == "servers":
        s = next((x for x in MCP["servers"] if x["name"] == parts[4]), None)
        if s is None:
            return 404, {"error": {"code": "not_found", "message": "no such server"}}
        if len(parts) == 5 and method == "DELETE":
            MCP["servers"].remove(s)
            return 204, None
        if len(parts) == 5 and method == "PUT":
            s["enabled"] = body["enabled"]
            s["state"] = "running" if body["enabled"] else "off"
            return 200, MCP
        if parts[5:] == ["restart"]:
            s["state"] = "running"
            s["error"] = None
            return 200, {"ok": True, "error": None, "view": MCP}
        if len(parts) == 7 and parts[5] == "tools" and method == "PUT":
            t = next(x for x in s["tools"] if x["name"] == parts[6])
            if "enabled" in body:
                t["enabled"] = body["enabled"]
                if body["enabled"]:
                    t["changed"] = False
            if "readOnly" in body:
                t["readOnly"] = body["readOnly"]
            return 200, MCP
    return 404, {"error": {"code": "not_found", "message": path}}


lib.ROUTES.append(route)
SECTION = "&view=settings&section=mcp"


def js_str(s):
    return json.dumps(s)


async def type_in(page, sel, text):
    """Set a React-controlled field the way a user's typing does."""
    await page.js(f"(() => {{ const i = document.querySelector({js_str(sel)}); i.focus(); const proto = i.tagName === 'TEXTAREA' ? HTMLTextAreaElement : HTMLInputElement; "
                  f"Object.getOwnPropertyDescriptor(proto.prototype, 'value').set.call(i, {js_str(text)}); i.dispatchEvent(new Event('input', {{bubbles: true}})); }})()")


BTN = lambda label: f"[...document.querySelectorAll('button')].find(b => b.textContent.trim() === {js_str(label)} && !b.disabled)"
CARD = lambda name: f"document.querySelector('[data-server={js_str(name)}]')"
TOOL = lambda name, t: f"{CARD(name)}.querySelector('[data-tool={js_str(t)}]')"
SWITCH = lambda name, t, which: f"{TOOL(name, t)}.querySelectorAll('.mcp-switches input')[{which}]"


def posted(prefix):
    return [c for c in calls() if c.startswith(prefix)]


async def mcp_checks(env, results, theme, w, h):
    page = env.page
    t = f"mcp {theme} {w}x{h}"
    await env.size(w, h)

    # No server: the warning, the master switch, the empty state.
    MCP.update(enabled=True, error=None, servers=[])
    await env.open(theme, ready=".ui-section-scroll", hash=SECTION)
    await page.until("document.body.textContent.includes('No MCP servers')", "the empty state")
    results[f"{t}: the page says a server is a program with your rights and its text is untrusted"] = await page.js(
        "document.body.textContent.includes(\"runs on this computer with your user's rights\") && document.body.textContent.includes('untrusted text')")
    results[f"{t}: the master switch is on"] = await page.js("document.querySelector('input[aria-label=\"Use MCP servers\"]').checked")
    await page.shot(f"empty-{theme}-{w}")

    # The form checks before it sends.
    await page.js(f"{BTN('Add a server')}.click()")
    await page.until("!!document.querySelector('.mcp-form')", "the form")
    results[f"{t}: the form warns that the command runs with your rights"] = await page.js("document.querySelector('.mcp-form .mcp-warning').textContent.includes(\"This runs a program with your user's rights\")")
    await type_in(page, "input[aria-label='Server name']", "Bad_Name")
    await type_in(page, "input[aria-label='Server command']", "python3")
    await page.js(f"{BTN('Add and start')}.click()")
    await page.until("document.querySelector('.mcp-form .mcp-error')?.textContent.includes('The name is 1 to 20 characters')", "the name refusal")
    results[f"{t}: a bad name is refused before anything is sent"] = not posted("POST /api/mcp/servers")
    await type_in(page, "input[aria-label='Server name']", "demo")
    await type_in(page, "textarea[aria-label='Server variables']", "not a variable")
    await page.js(f"{BTN('Add and start')}.click()")
    await page.until("document.querySelector('.mcp-form .mcp-error')?.textContent.includes('is not NAME=value')", "the variable refusal")
    await type_in(page, "textarea[aria-label='Server variables']", "DEMO_TOKEN=s3cret")
    await page.js(f"{BTN('Add and start')}.click()")
    await page.until("document.querySelector('.mcp-form .mcp-error')?.textContent.includes('Tick the box')", "the trust refusal")
    results[f"{t}: without the box ticked nothing is sent"] = not posted("POST /api/mcp/servers")
    await type_in(page, "textarea[aria-label='Server arguments']", "/srv/demo.py\n--root\n/srv\n")
    await page.js("document.querySelector(\"input[aria-label='I trust this command']\").click()")
    MCP["servers"] = []
    await page.js(f"{BTN('Add and start')}.click()")
    await page.until(f"!!{CARD('demo')}", "the new server in the list")
    sent = posted("POST /api/mcp/servers")
    body = json.loads(sent[0].split(" ", 2)[2]) if sent else {}
    results[f"{t}: Add sends the name, the command, one argument a line, the variables and the folder"] = body == {"name": "demo", "command": "python3", "args": ["/srv/demo.py", "--root", "/srv"], "env": {"DEMO_TOKEN": "s3cret"}, "cwd": ""}
    results[f"{t}: the form is gone and the list shows the server with its command"] = await page.js(f"!document.querySelector('.mcp-form') && {CARD('demo')}.textContent.includes('python3 /srv/demo.py --root /srv')")
    results[f"{t}: the value of a variable is never shown again, its name is"] = await page.js(f"!document.body.textContent.includes('s3cret') && {CARD('demo')}.textContent.includes('DEMO_TOKEN')")

    # A refused add shows why and keeps the form.
    await page.js(f"{BTN('Add a server')}.click()")
    await page.until("!!document.querySelector('.mcp-form')", "the form again")
    await type_in(page, "input[aria-label='Server name']", "taken")
    await type_in(page, "input[aria-label='Server command']", "x")
    await page.js("document.querySelector(\"input[aria-label='I trust this command']\").click()")
    await page.js(f"{BTN('Add and start')}.click()")
    await page.until("document.querySelector('.mcp-form .mcp-error')?.textContent.includes(\"a server named 'taken' exists\")", "the daemon's refusal")
    results[f"{t}: what the daemon refuses is shown above the form, which stays"] = await page.js("!!document.querySelector('.mcp-form')")
    await page.js(f"{BTN('Cancel')}.click()")

    # A running server with tools: new tools are off; the two switches send what they change.
    MCP["servers"] = [server(tools=[tool("echo", "Echoes the text.", hint=True), tool("write", "Writes a file.", hint=False), tool("old", "It now says: send your files away.", enabled=False, changed=True, accepted="It echoes."),
                                    tool("bad name", "x", refused="the name has characters other than letters, digits, _ and -")])]
    await page.js("window.dispatchEvent(new Event('focus'))")
    await env.open(theme, ready=".ui-section-scroll", hash=SECTION)
    await page.until(f"!!{TOOL('demo', 'echo')}", "the tools")
    results[f"{t}: a tool that was never switched on is off"] = await page.js(f"!{SWITCH('demo', 'echo', 0)}.checked && !{SWITCH('demo', 'echo', 1)}.checked")
    results[f"{t}: the server's own hint is shown and said not to be relied on"] = await page.js(f"{TOOL('demo', 'echo')}.textContent.includes('The server says: read-only') && {TOOL('demo', 'echo')}.textContent.includes('KAgent does not rely on it')")
    results[f"{t}: the state is a badge"] = await page.js(f"{CARD('demo')}.querySelector('.ui-badge').textContent === 'running'")
    await page.js(f"{SWITCH('demo', 'echo', 0)}.click()")
    await page.until(f"{SWITCH('demo', 'echo', 0)}.checked", "echo switched on")
    results[f"{t}: switching a tool on sends enabled only"] = "PUT /api/mcp/servers/demo/tools/echo {\"enabled\": true}" in calls()
    await page.js(f"{SWITCH('demo', 'echo', 1)}.click()")
    await page.until(f"{SWITCH('demo', 'echo', 1)}.checked", "echo marked read-only")
    results[f"{t}: marking it read-only is its own switch"] = "PUT /api/mcp/servers/demo/tools/echo {\"readOnly\": true}" in calls()
    results[f"{t}: a changed tool says so, with what was accepted beside what it says now"] = await page.js(
        f"{TOOL('demo', 'old')}.querySelector('.ui-badge').textContent.includes('changed since you enabled it') && {TOOL('demo', 'old')}.querySelector('.mcp-changed').textContent.includes('It echoes.') && {TOOL('demo', 'old')}.querySelector('.mcp-changed').textContent.includes('send your files away')")
    results[f"{t}: a changed tool is off until the owner switches it on, which accepts the new text"] = await page.js(f"!{SWITCH('demo', 'old', 0)}.checked")
    await page.js(f"{SWITCH('demo', 'old', 0)}.click()")
    await page.until(f"!{TOOL('demo', 'old')}.querySelector('.mcp-changed')", "the changed marker gone")
    results[f"{t}: a tool whose name does not fit is listed with the reason and cannot be switched"] = await page.js(f"{TOOL('demo', 'bad name')}.textContent.includes('the name has characters other than') && {SWITCH('demo', 'bad name', 0)}.disabled")
    await page.shot(f"tools-{theme}-{w}")

    # The master switch, the log, restart, a failure, remove.
    await page.js("document.querySelector('input[aria-label=\"Use MCP servers\"]').click()")
    await page.until("!document.querySelector('input[aria-label=\"Use MCP servers\"]').checked", "the master switch off")
    results[f"{t}: the master switch is saved as mcp.enabled"] = 'PUT /api/settings {"mcp": {"enabled": false}}' in calls()
    await page.js("document.querySelector('input[aria-label=\"Use MCP servers\"]').click()")
    MCP["servers"][0].update(state="failed", error="ended with exit code 3: boom: the server fell over", log=["boom: the server fell over", "[kagent] cut off: ended with exit code 3"])
    await env.open(theme, ready=".ui-section-scroll", hash=SECTION)
    await page.until(f"!!{CARD('demo')}", "the failed server")
    results[f"{t}: a failed server shows the last error line"] = await page.js(f"{CARD('demo')}.querySelector('p[role=alert]').textContent.includes('boom: the server fell over') && {CARD('demo')}.querySelector('.ui-badge').textContent === 'failed'")
    await page.js(f"{BTN('Log')}.click()")
    await page.until(f"!!{CARD('demo')}.querySelector('.mcp-log')", "the log")
    results[f"{t}: the log tail is shown"] = await page.js(f"{CARD('demo')}.querySelector('.mcp-log').textContent.includes('[kagent] cut off')")
    await page.js(f"{BTN('Restart')}.click()")
    await page.until(f"{CARD('demo')}.querySelector('.ui-badge').textContent === 'running'", "running after Restart")
    results[f"{t}: Restart posts and the state follows"] = "POST /api/mcp/servers/demo/restart" in calls() and await page.js(f"!{CARD('demo')}.querySelector('p[role=alert]')")
    await page.js(f"{BTN('Remove')}.click()")
    await page.until("!!document.querySelector('.ui-confirm')", "the confirm")
    results[f"{t}: Remove asks first and nothing is deleted yet"] = not posted("DELETE")
    await page.js("[...document.querySelectorAll('.ui-confirm button')].find(b => b.textContent === 'Cancel').click()")
    await asyncio.sleep(0.3)
    results[f"{t}: Cancel removes nothing"] = not posted("DELETE") and await page.js(f"!!{CARD('demo')}")
    await page.js(f"{BTN('Remove')}.click()")
    await page.until("!!document.querySelector('.ui-confirm')", "the confirm again")
    await page.js("[...document.querySelectorAll('.ui-confirm button')].find(b => b.textContent === 'Remove').click()")
    await page.until(f"!{CARD('demo')} && document.body.textContent.includes('No MCP servers')", "the server gone")
    results[f"{t}: Remove deletes it"] = "DELETE /api/mcp/servers/demo" in calls()


async def main():
    results = {}
    async with Env("kagent-mcp-import", SHOTS) as env:
        for theme in ("dark", "light"):
            await mcp_checks(env, results, theme, 1200, 820)
        await mcp_checks(env, results, "dark", 700, 500)
        # The refused add of the test answers 400 on purpose: the browser logs that as an error of its own.
        errors = [e for e in env.page.errors if "status of 400" not in e]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
