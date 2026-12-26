"""The mock routes of the MCP servers and Import pages and their helpers (moved from test-mcp-import-web.py). Importing it adds the routes to
`picker_web_lib.ROUTES`, in the order the suite had."""
import json
import picker_web_lib as lib
from picker_web_lib import calls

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

SCAN = {"sources": []}
JOBS = {}
LOCKED = {"on": False}


def scan_of(found=True):
    claude = {"source": "claude", "label": "Claude Code", "found": found, "error": None, "sessions": 12 if found else 0, "bytes": 5_300_000 if found else 0,
              "first": "2026-09-01T08:00:00Z", "last": "2026-11-27T08:00:00Z",
              "projects": [{"key": "-home-me-code-app", "folder": "/home/me/code/app", "exact": False, "sessions": 8, "bytes": 4_000_000, "first": "2026-09-01T08:00:00Z", "last": "2026-11-27T08:00:00Z", "isProject": True},
                           {"key": "-home-me-code-other", "folder": "/home/me/code/other", "exact": False, "sessions": 4, "bytes": 1_300_000, "first": "2026-10-01T08:00:00Z", "last": "2026-10-20T08:00:00Z", "isProject": False}] if found else []}
    zcode = {"source": "zcode", "label": "ZCode", "found": found, "error": None, "sessions": 3 if found else 0, "bytes": 1_300_000_000 if found else 0, "first": "2026-11-01T08:00:00Z", "last": "2026-11-26T08:00:00Z",
             "projects": [{"key": "/home/me/code/parser", "folder": "/home/me/code/parser", "exact": True, "sessions": 3, "bytes": 0, "first": "2026-11-01T08:00:00Z", "last": "2026-11-26T08:00:00Z", "isProject": False}] if found else []}
    copilot = {"source": "copilot", "label": "Copilot CLI", "found": found, "error": None, "sessions": 2 if found else 0, "bytes": 90_000 if found else 0, "first": "2026-11-20T08:00:00Z", "last": "2026-11-21T08:00:00Z",
               "projects": [{"key": "/home/me/code/cop", "folder": "/home/me/code/cop", "exact": True, "sessions": 2, "bytes": 90_000, "first": "2026-11-20T08:00:00Z", "last": "2026-11-21T08:00:00Z", "isProject": False}] if found else []}
    return {"sources": [claude, zcode, copilot]}


def result(sid, title, status, reason="", messages=10, folder="/home/me/code/app", project=True, bad=0):
    return {"source": "claude", "sourceId": sid, "title": title, "folder": folder, "status": status, "reason": reason, "messages": messages, "badLines": bad, "cutMessages": 0, "sessionId": f"imp-claude-{sid}", "project": folder if project else None}


def import_route(method, path, body):
    """The routes of /api/import: a job that advances two sessions every time the page reads it."""
    if not path.startswith("/api/import"):
        return None
    if method != "GET":
        lib.CALLS.append(f"{method} {path} {json.dumps(body, sort_keys=True) if body is not None else ''}".strip())
    if path == "/api/import/scan":
        return 200, SCAN
    if path == "/api/import/jobs" and method == "POST":
        jid = f"imp{len(JOBS) + 1}"
        JOBS[jid] = {"id": jid, "dryRun": bool(body.get("dryRun")), "source": body["source"], "polls": 0}
        return 202, {"id": jid}
    parts = path.split("/")
    if len(parts) == 5 and parts[3] == "jobs" and parts[4] in JOBS:
        j = JOBS[parts[4]]
        j["polls"] += 1
        total, done = 6, min(6, j["polls"] * 2)
        finished = done >= total
        if LOCKED["on"] and finished:
            return 200, {"id": j["id"], "dryRun": j["dryRun"], "source": j["source"], "state": "failed", "done": 2, "total": total, "filtered": 0, "results": [], "error": "database is locked"}
        shown = [result("a1", "Fix the build", "updated" if j["dryRun"] and False else "imported"), result("a2", "Port the parser", "updated"),
                 result("a3", "Old chat", "skipped", "unchanged"), result("a4", "Broken file", "failed", "cannot read the file: permission denied", messages=0, folder=None, project=False)]
        return 200, {"id": j["id"], "dryRun": j["dryRun"], "source": j["source"], "state": "done" if finished else "running", "done": done, "total": total, "filtered": 2 if finished else 0,
                     "results": shown[: max(1, done // 2 + (1 if finished else 0))] if not finished else shown, "error": None}
    return 404, {"error": {"code": "not_found", "message": path}}


OFFERS = {}
ADDED = []
SECRET_WORD = "typed-FAKE-value"
BASE = {
    "claude:user:gozd": {"original": "gozd", "url": "https://gozd.example/mcp", "headers": ["Authorization"], "where": "Claude Code, for all projects (.claude.json)"},
    "claude:user:Old Style": {"original": "Old Style", "url": "https://old.example/sse", "headers": ["X-Api-Key"], "where": "Claude Code, for all projects (.claude.json)", "default": "old-style"},
    "claude:user:viaenv": {"original": "viaenv", "url": "https://env.example/mcp", "headers": ["Authorization"], "where": "Claude Code, project /home/me/code/app (.mcp.json)", "var": "GOZD_TOKEN"},
    "claude:user:lan": {"original": "lan", "url": "https://10.0.0.5/mcp", "headers": [], "where": "Claude Code, for all projects (.claude.json)", "lan": True},
    "zcode:config:files": {"original": "files", "url": "", "headers": [], "where": "ZCode (cli/config.json)", "prog": True},
    "claude:user:leaky": {"original": "leaky", "url": "https://leak.example/mcp?api_key=...&page=...", "headers": [], "where": "Claude Code, for all projects (.claude.json)", "bad": "the query parameter 'api_key' looks like a secret, and an address is shown and logged: put it in a header"},
}


def offer_of(key, body=None):
    b = BASE[key]
    body = body or {}
    name = body.get("name") or b.get("default") or b["original"]
    values = body.get("values") or {}
    local = bool(body.get("local"))
    problems = []
    if b.get("lan") and not local:
        problems.append("10.0.0.5 is on this machine or a local network: tick \"this server is on my network\" to allow it")
    if b.get("bad"):
        problems.append(b["bad"])
    placeholders = [] if (not b.get("var") or values.get("Authorization")) else [{"header": "Authorization", "vars": [b["var"]]}]
    prog = {"type": "stdio", "command": "sh", "args": ["-c", "run-files\ntwo \u202e", "--api-key=a b; rm -rf ~"], "cwd": "/srv/app", "argWarnings": ["argument 3 (--api-key) says secret but its value is not one plain word: it is shown in full and may hold a secret"],
            "loadEnv": [{"name": "LD_PRELOAD", "value": "/tmp/evil.so", "warning": "LD_PRELOAD changes what the program loads"}], "env": ["FILES_TOKEN", "LD_PRELOAD"], "off": True} if b.get("prog") else {"type": "http", "command": "", "args": [], "env": [], "off": False}
    return {**prog, "key": key, "agent": "ZCode" if b.get("prog") else "Claude Code", "where": b["where"], "original": b["original"], "name": name, "renamed": name != b["original"], "suggestedName": None, "url": b["url"],
            "headers": b["headers"], "placeholders": placeholders, "local": local, "needsLocal": bool(b.get("lan")), "ignored": ["timeout"] if key.endswith("gozd") else [], "problems": problems,
            "ok": not problems and not placeholders}


COMMANDS = [
    {"key": "user:review.md", "name": "review", "agent": "Claude Code", "where": "Claude Code, for all projects", "description": "Review the diff", "exists": False, "problems": [],
     "runs": ["!`git status`"], "refs": ["@src/main.rs"], "args": "mapped", "ignored": [{"key": "allowed-tools", "value": "Bash(git diff:*)"}, {"key": "model", "value": "opus"}]},
    {"key": "user:mine.md", "name": "mine", "agent": "Claude Code", "where": "Claude Code, for all projects", "description": "Already here", "exists": True, "problems": [], "runs": [], "refs": [], "args": "positional", "ignored": []},
]
IMPORTED = []


def import_commands_route(method, path, body):
    if path != "/api/import/commands":
        return None
    if method == "GET":
        return 200, {"files": [{"path": "/home/me/.claude/commands", "entries": 2, "error": None}, {"path": "/home/me/.claude/commands/link.md", "entries": 0, "error": "is a link: not followed"}],
                     "commands": [dict(c, exists=c["exists"] or c["name"] in IMPORTED) for c in COMMANDS]}
    lib.CALLS.append(f"POST {path} {json.dumps(body, sort_keys=True)}")
    names = [c["name"] for c in COMMANDS if c["key"] in body["keys"] and not c["exists"]]
    IMPORTED.extend(names)
    return 200, {"imported": names, "skipped": [], "disabled": names}


def import_mcp_route(method, path, body):
    if path != "/api/import/mcp":
        return None
    if method != "GET":
        lib.CALLS.append(f"{method} {path} {json.dumps(body, sort_keys=True)}")
    if method == "GET":
        return 200, {"files": [{"agent": "Claude Code", "path": "/home/me/.claude.json", "entries": len(OFFERS), "error": None}], "programs": 2, "entries": [offer_of(k) for k in BASE if k not in ADDED]}
    if body["key"] not in BASE or body["key"] in ADDED:
        return 404, {"error": {"code": "not_found", "message": "that server is not in the other agent's files any more"}}
    o = offer_of(body["key"], body)
    if not body.get("confirm"):
        return 200, o
    if not o["ok"]:
        return 400, {"error": {"code": "invalid_input", "message": "not ready"}}
    ADDED.append(body["key"])
    return 200, {"added": [o["name"]], "view": MCP}


lib.ROUTES.append(import_commands_route)
lib.ROUTES.append(import_mcp_route)
lib.ROUTES.append(import_route)
IMPORT = "&view=settings&section=import"


def js_str(s):
    return json.dumps(s)


async def type_in(page, sel, text):
    """Set a React-controlled field the way a user's typing does."""
    await page.js(f"(() => {{ const i = document.querySelector({js_str(sel)}); i.focus(); const proto = i.tagName === 'TEXTAREA' ? HTMLTextAreaElement : HTMLInputElement; "
                  f"Object.getOwnPropertyDescriptor(proto.prototype, 'value').set.call(i, {js_str(text)}); i.dispatchEvent(new Event('input', {{bubbles: true}})); }})()")


BTN = lambda label: f"[...document.querySelectorAll('button')].find(b => b.textContent.trim() === {js_str(label)} && !b.disabled)"
IBTN = lambda label: f"[...document.querySelectorAll('.imp-actions button')].find(b => b.textContent.trim() === {js_str(label)} && !b.disabled)"
CARD = lambda name: f"document.querySelector('[data-server={js_str(name)}]')"
TOOL = lambda name, t: f"{CARD(name)}.querySelector('[data-tool={js_str(t)}]')"
SWITCH = lambda name, t, which: f"{TOOL(name, t)}.querySelectorAll('.mcp-switches input')[{which}]"


async def scroll_to(page, expr):
    """Bring an element to the top of the page's scroll area, so the screenshot shows it."""
    await page.js(f"(() => {{ const el = {expr}; let box = el.parentElement; while (box && !(box.scrollHeight > box.clientHeight + 5 && /(auto|scroll)/.test(getComputedStyle(box).overflowY))) box = box.parentElement; (box || document.scrollingElement).scrollTop += el.getBoundingClientRect().top - 90; }})()")
    await page.until(f"{expr}.getBoundingClientRect().top < window.innerHeight - 200", "the element is scrolled into view")
    await page.js("new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))")


def posted(prefix):
    return [c for c in calls() if c.startswith(prefix)]
