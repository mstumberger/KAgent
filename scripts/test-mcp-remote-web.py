#!/usr/bin/env python3
"""Settings -> MCP servers, servers at an address (mcp-client.md section 8.4) in headless Chrome against a mocked API: the form with its
masked header values and the tick, Test, Paste a config with its preview, the two bulk buttons, Copy as JSON, Reconnect. The daemon's rules
are unit-tested in Rust; here the page is: what it shows, what it sends, what it refuses before sending. Screenshots: /tmp/kagent-mcp-remote-shots/.
Run from the repo root after a build of the current tree (KAGENT_DIST=<dir> names a build elsewhere)."""
import asyncio, json, re, sys
import picker_web_lib as lib
from picker_web_lib import Env, calls, report

SHOTS = "/tmp/kagent-mcp-remote-shots"
MCP = {"enabled": True, "error": None, "servers": []}
TOKEN = "Bearer s3cr3t-token"


def tool(name, description, hint=None, enabled=False):
    return {"name": name, "fullName": f"mcp__gozd__{name}", "description": description, "enabled": enabled, "readOnly": False, "readOnlyHint": hint,
            "destructiveHint": None, "changed": False, "acceptedDescription": "", "refused": None}


def remote(name="gozd", state="running", error=None, tools=None, stream=None, note=None):
    return {"changeStream": stream, "changeStreamNote": note, "name": name, "type": "http", "url": "https://gozd.example/mcp", "headers": ["Authorization"], "local": False, "command": "", "args": [], "env": [], "cwd": "",
            "enabled": True, "state": state, "error": error, "tools": tools or [], "log": []}


def corrected(raw):
    out = re.sub(r"-+", "-", re.sub(r"[^a-z0-9]", "-", raw.lower())).strip("-")
    return out if out[:1].isalpha() else "s" + out


def preview(text, rename):
    top = json.loads(text)
    entries = top.get("mcpServers", top)
    servers = []
    for original, e in entries.items():
        name = rename.get(original, original)
        known = {"type", "url", "headers", "name"}
        values = e.get("headers", {})
        problems = [] if re.fullmatch(r"[a-z][a-z0-9-]{0,19}", name) else ["the name is 1 to 20 characters: a letter, then letters, digits and hyphens (lower case)"]
        servers.append({"original": original, "name": name, "suggestedName": corrected(original) if problems else None, "type": "http", "url": e["url"], "command": "", "args": [],
                        "local": False, "headers": list(values), "env": [], "placeholders": [k for k, v in values.items() if "${" in v],
                        "ignored": sorted(k for k in e if k not in known), "problems": problems})
    ok = all(not s["problems"] and not s["placeholders"] for s in servers)
    return {"ok": ok, "servers": servers}


def route(method, path, body):
    if path == "/api/settings" and method == "PUT" and "mcp" in (body or {}):
        return 200, {}
    if not path.startswith("/api/mcp"):
        return None
    if method != "GET":
        lib.CALLS.append(f"{method} {path} {json.dumps(body) if body is not None else ''}".strip())
    if path == "/api/mcp" and method == "GET":
        return 200, MCP
    if path == "/api/mcp/test":
        if body.get("url", "").startswith("https://bad"):
            return 200, {"ok": False, "error": "the server refused the token (HTTP 401)"}
        return 200, {"ok": True, "error": None, "transport": "streamable-http", "serverName": "Gozd", "serverVersion": "2.4.0", "tools": 27}
    if path == "/api/mcp/paste":
        if body.get("confirm"):
            names = [body["rename"].get(o, o) for o in json.loads(body["text"]).get("mcpServers", {})]
            MCP["servers"] += [remote(n, state="starting") for n in names]
            return 200, {"added": names, "view": MCP}
        return 200, preview(body["text"], body.get("rename", {}))
    if path == "/api/mcp/servers" and method == "POST":
        MCP["servers"].append(remote(body["name"], state="starting"))
        return 201, MCP
    parts = path.split("/")
    if len(parts) == 6 and parts[3] == "servers" and parts[5] == "tools" and method == "POST":
        s = next(x for x in MCP["servers"] if x["name"] == parts[4])
        picked = [t for t in s["tools"] if not t["enabled"] and (body["enable"] == "all" or t["readOnlyHint"] is True)]
        if not body.get("dryRun"):
            for t in picked:
                t["enabled"] = True
        return 200, {"changed": [{"name": t["name"], "action": "enable", "description": t["description"].splitlines()[0], "readOnlyHint": t["readOnlyHint"]} for t in picked], "view": MCP}
    if len(parts) == 6 and parts[5] == "restart":
        s = next(x for x in MCP["servers"] if x["name"] == parts[4])
        s["state"], s["error"] = "running", None
        return 200, {"ok": True, "error": None, "view": MCP}
    return 404, {"error": {"code": "not_found", "message": path}}


lib.ROUTES.append(route)
SECTION = "&view=settings&section=mcp"
js_str = json.dumps
BTN = lambda label: f"[...document.querySelectorAll('button')].find(b => b.textContent.trim() === {js_str(label)} && !b.disabled)"
CARD = lambda name: f"document.querySelector('[data-server={js_str(name)}]')"


async def type_in(page, sel, text):
    await page.js(f"(() => {{ const i = document.querySelector({js_str(sel)}); i.focus(); const proto = i.tagName === 'TEXTAREA' ? HTMLTextAreaElement : HTMLInputElement; "
                  f"Object.getOwnPropertyDescriptor(proto.prototype, 'value').set.call(i, {js_str(text)}); i.dispatchEvent(new Event('input', {{bubbles: true}})); }})()")


def sent(prefix):
    out = []
    for c in calls():
        if c.startswith(prefix):
            rest = c[len(prefix):].strip()
            out.append(json.loads(rest) if rest.startswith("{") else rest)
    return out


async def checks(env, results, theme, w, h):
    page = env.page
    t = f"remote {theme} {w}x{h}"
    await env.size(w, h)
    lib.CALLS.clear()
    MCP.update(enabled=True, error=None, servers=[])
    await env.open(theme, ready=".ui-section-scroll", hash=SECTION)
    await page.until("document.body.textContent.includes('No MCP servers')", "the empty state")
    await page.js(f"{BTN('Add a server')}.click()")
    await page.until("!!document.querySelector('.mcp-tabs')", "the tabs")
    results[f"{t}: Add offers a program, an address and a pasted config"] = await page.js(
        "[...document.querySelectorAll('.mcp-tabs button')].map(b => b.textContent).join('|') === 'A program on this machine|A server at an address|Paste a config' && !!document.querySelector('.mcp-form[data-kind=\"remote\"]') === false")

    # The form of an address.
    await page.js(f"{BTN('A server at an address')}.click()")
    await page.until("!!document.querySelector('.mcp-form[data-kind=\"remote\"]')", "the address form")
    results[f"{t}: the value of a header is a masked field"] = await page.js("document.querySelector(\"input[aria-label='Header value 1']\").type === 'password'")
    await type_in(page, "input[aria-label='Server name']", "gozd")
    await type_in(page, "input[aria-label='Server address']", "ftp://gozd.example/mcp")
    await page.js(f"{BTN('Save and connect')}.click()")
    await page.until("document.querySelector('.mcp-form .mcp-error')?.textContent.includes('starts with https://')", "the address refusal")
    await type_in(page, "input[aria-label='Server address']", "https://gozd.example/mcp")
    await page.js(f"{BTN('Save and connect')}.click()")
    await page.until("document.querySelector('.mcp-form .mcp-error')?.textContent.includes('Give the value of Authorization')", "the value refusal")
    results[f"{t}: a bad address or a header without a value is refused before anything is sent"] = not sent("POST /api/mcp/servers") and not sent("POST /api/mcp/test")
    await type_in(page, "input[aria-label='Header value 1']", TOKEN)
    await page.js(f"{BTN('Test')}.click()")
    await page.until("!!document.querySelector('.mcp-form [data-test=ok]')", "the test result")
    shown = await page.js("document.querySelector('.mcp-form [data-test=ok]').textContent")
    results[f"{t}: Test shows the server's name and version, the transport and the tool count"] = "Gozd 2.4.0 over streamable-http, 27 tools" in shown
    body = (sent("POST /api/mcp/test") or [{}])[0]
    results[f"{t}: Test sends the entry unsaved and saves nothing"] = body.get("url") == "https://gozd.example/mcp" and body.get("headers") == {"Authorization": TOKEN} and not sent("POST /api/mcp/servers")
    results[f"{t}: the token is nowhere in the text of the page"] = await page.js(f"!document.body.textContent.includes('s3cr3t-token')")
    await type_in(page, "input[aria-label='Server address']", "http://127.0.0.1:9000/mcp")
    results[f"{t}: a local address ticks the box and says so"] = await page.js(
        "(() => { const c = document.querySelector(\"input[aria-label='This server is on my network']\"); return c.checked && c.disabled && !!document.querySelector('[data-note=local]'); })()")
    await page.shot(f"form-{theme}-{w}")
    await type_in(page, "input[aria-label='Server address']", "https://gozd.example/mcp")
    results[f"{t}: a public address leaves the box to the owner"] = await page.js("(() => { const c = document.querySelector(\"input[aria-label='This server is on my network']\"); return !c.checked && !c.disabled && !document.querySelector('[data-note=local]'); })()")
    await page.js(f"{BTN('Save and connect')}.click()")
    await page.until(f"!!{CARD('gozd')}", "the saved server")
    body = (sent("POST /api/mcp/servers") or [{}])[0]
    results[f"{t}: Save sends name, type, address, header values and the tick"] = body == {"name": "gozd", "type": "http", "url": "https://gozd.example/mcp", "headers": {"Authorization": TOKEN}, "local": False}
    results[f"{t}: the card shows the address and the header NAME as set, never the value"] = await page.js(
        f"{CARD('gozd')}.textContent.includes('https://gozd.example/mcp') && {CARD('gozd')}.textContent.includes('Authorization <set>') && !document.body.textContent.includes('s3cr3t-token')")
    results[f"{t}: a server at an address has Reconnect"] = await page.js(f"[...{CARD('gozd')}.querySelectorAll('button')].some(b => b.textContent === 'Reconnect')")

    # Test of a saved server, bulk buttons, copy as JSON.
    MCP["servers"] = [remote(tools=[tool("list_items", "Lists items.\nSecond line.", hint=True), tool("get_item", "Gets one.", hint=True), tool("delete_item", "Deletes one.", hint=False), tool("rename", "Renames.")])]
    await env.open(theme, ready=".ui-section-scroll", hash=SECTION)
    await page.until(f"!!{CARD('gozd')}.querySelector('[data-tool=list_items]')", "the tools")
    lib.CALLS.clear()
    await page.js(f"{BTN('Test')}.click()")
    await page.until(f"!!{CARD('gozd')}.querySelector('[data-test=ok]')", "the saved test")
    results[f"{t}: Test of a saved server sends its name only"] = sent("POST /api/mcp/test") == [{"name": "gozd"}]
    await page.js(f"{BTN('Switch on the ones hinted read-only')}.click()")
    await page.until("!!document.querySelector('.mcp-bulk-list')", "the list")
    items = await page.js("[...document.querySelectorAll('[data-bulk-tool]')].map(e => e.dataset.bulkTool).join(',')")
    results[f"{t}: the first button lists only the hinted tools, with the first line of the description"] = items == "list_items,get_item" and await page.js(
        "document.querySelector('.mcp-bulk-list').textContent.includes('Lists items.') && !document.querySelector('.mcp-bulk-list').textContent.includes('Second line')")
    results[f"{t}: listing switches nothing on"] = [b["dryRun"] for b in sent("POST /api/mcp/servers/gozd/tools")] == [True]
    await page.shot(f"bulk-{theme}-{w}")
    await page.js(f"{BTN('Switch on 2')}.click()")
    await page.until(f"{CARD('gozd')}.querySelector('[data-tool=list_items] input').checked", "the tools on")
    posts = sent("POST /api/mcp/servers/gozd/tools")
    results[f"{t}: Confirm switches on that list and marks nothing read-only"] = posts[-1] == {"enable": "read-only-hinted", "dryRun": False} and not any("PUT" in c and "readOnly" in c for c in calls())
    await page.js(f"{BTN('Switch on all')}.click()")
    await page.until("document.querySelectorAll('[data-bulk-tool]').length === 2", "the second list")
    results[f"{t}: Switch on all lists what is still off"] = await page.js("[...document.querySelectorAll('[data-bulk-tool]')].map(e => e.dataset.bulkTool).join(',') === 'delete_item,rename'")
    await page.js(f"{BTN('Cancel')}.click()")
    await page.js(f"{BTN('Copy as JSON')}.click()")
    await page.until(f"!!{CARD('gozd')}.querySelector('.mcp-json')", "the json")
    text = await page.js(f"{CARD('gozd')}.querySelector('.mcp-json').textContent")
    results[f"{t}: Copy as JSON gives the usual shape with <token> for the secret"] = json.loads(text) == {"mcpServers": {"gozd": {"type": "http", "url": "https://gozd.example/mcp", "headers": {"Authorization": "<token>"}}}}

    # A failed server.
    MCP["servers"][0].update(state="failed", error="the server refused the token (HTTP 401)")
    await env.open(theme, ready=".ui-section-scroll", hash=SECTION)
    await page.until(f"!!{CARD('gozd')}", "the failed server")
    results[f"{t}: a failed server shows its sentence and Reconnect"] = await page.js(f"{CARD('gozd')}.querySelector('p[role=alert]').textContent.includes('refused the token (HTTP 401)')")
    await page.js(f"{BTN('Reconnect')}.click()")
    await page.until(f"{CARD('gozd')}.querySelector('.ui-badge').textContent === 'running'", "running after Reconnect")
    results[f"{t}: Reconnect posts to restart"] = "POST /api/mcp/servers/gozd/restart" in calls()

    # Paste a config.
    MCP["servers"] = []
    lib.CALLS.clear()
    await env.open(theme, ready=".ui-section-scroll", hash=SECTION)
    await page.until("document.body.textContent.includes('No MCP servers')", "the empty state again")
    await page.js(f"{BTN('Add a server')}.click()")
    await page.until("!!document.querySelector('.mcp-tabs')", "the tabs again")
    await page.js(f"{BTN('Paste a config')}.click()")
    await page.until("!!document.querySelector('textarea[aria-label=\"Pasted config\"]')", "the paste form")
    text = json.dumps({"mcpServers": {"My Gozd": {"type": "http", "url": "https://gozd.example/mcp", "headers": {"Authorization": "Bearer ${GOZD_TOKEN}"}, "timeout": 30}}})
    await type_in(page, "textarea[aria-label='Pasted config']", text)
    await page.js(f"{BTN('Preview')}.click()")
    await page.until("!!document.querySelector('[data-preview]')", "the preview")
    results[f"{t}: the preview shows the kind, the address, the header names masked, what is ignored, a placeholder and a bad name"] = await page.js(
        "(() => { const p = document.querySelector('[data-preview]').textContent; return p.includes('a server at an address') && p.includes('https://gozd.example/mcp') && p.includes('Authorization = ******') && "
        "p.includes('ignored: timeout') && p.includes('This value contains a placeholder: replace it') && p.includes('the name is 1 to 20 characters') && p.includes('Use the name my-gozd'); })()")
    results[f"{t}: Confirm is off and nothing was added while the preview has problems"] = await page.js(f"!!document.evaluate(\"//button[text()='Confirm and add']\", document, null, 9, null).singleNodeValue.disabled") and not sent("POST /api/mcp/paste") == [] and not any('"confirm": true' in c for c in calls())
    await page.js(f"{BTN('Use the name my-gozd')}.click()")
    await page.until("document.querySelector('[data-preview]').textContent.includes('my-gozd') && !document.querySelector('[data-preview]').textContent.includes('the name is 1 to 20')", "the name used")
    await type_in(page, "textarea[aria-label='Pasted config']", text.replace("${GOZD_TOKEN}", "abc123"))
    await page.js(f"{BTN('Preview')}.click()")
    await page.until("!!document.querySelector('[data-preview]') && !document.querySelector('[data-preview]').textContent.includes('placeholder')", "the fixed preview")
    await page.shot(f"paste-{theme}-{w}")
    await page.js(f"{BTN('Confirm and add')}.click()")
    await page.until(f"!!{CARD('my-gozd')}", "the pasted server")
    confirm = [b for b in sent("POST /api/mcp/paste") if b.get("confirm")]
    results[f"{t}: Confirm sends the text and the chosen name, and only then is anything added"] = len(confirm) == 1 and confirm[0]["rename"] == {"My Gozd": "my-gozd"} and "abc123" in confirm[0]["text"]
    results[f"{t}: the pasted value is not shown anywhere afterwards"] = await page.js("!document.body.textContent.includes('abc123')")


async def stream_checks(env, results, theme, w, h):
    """The card of a server at an address says whether it listens for changes (mcp-client.md section 8.7)."""
    page = env.page
    t = f"stream {theme} {w}x{h}"
    await env.size(w, h)
    lib.CALLS.clear()
    want = [("open", None, "Listens for changes"), ("none", None, "No change stream (the server does not offer one)"),
            ("connecting", None, "Change stream: connecting"), ("ended", "the change stream sent too much (over 600 events or 16 MiB a minute)", "Change stream ended: the change stream sent too much")]
    MCP.update(enabled=True, error=None, servers=[remote(f"s-{k}", stream=k, note=n) for k, n, _ in want])
    MCP["servers"].append(remote("stopped", state="idle"))
    MCP["servers"].append({**remote("prog"), "type": "stdio", "url": "", "headers": [], "command": "python3", "changeStream": None})
    await env.open(theme, ready=".ui-section-scroll", hash=SECTION)
    await page.until(f"!!{CARD('s-open')}", "the cards")
    for k, _, text in want:
        results[f"{t}: a server whose change stream is {k} says so"] = await page.js(f"{CARD('s-' + k)}.querySelector('[data-change-stream={k}]')?.textContent.includes({js_str(text)}) === true")
    results[f"{t}: a server that is not running and a program say nothing of a stream"] = await page.js(f"!{CARD('stopped')}.querySelector('[data-change-stream]') && !{CARD('prog')}.querySelector('[data-change-stream]')")
    results[f"{t}: nothing is asked of the daemon but the list"] = [c for c in calls() if not c.startswith("GET")] == []
    await page.shot(f"stream-{theme}-{w}")


async def main():
    results = {}
    async with Env("kagent-mcp-remote", SHOTS) as env:
        for theme in ("dark", "light"):
            await checks(env, results, theme, 1200, 820)
            await stream_checks(env, results, theme, 1200, 820)
        await checks(env, results, "dark", 700, 500)
        await stream_checks(env, results, "dark", 700, 500)
        results["no console errors"] = not env.page.errors
        if env.page.errors:
            print("ERRORS", env.page.errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
