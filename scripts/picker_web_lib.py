"""The mock API, the CDP page driver and the helpers of test-runs-web.py (workflow runs), test-picker-web.py (S41), test-sidebar-web.py (S42), test-work-web.py (S43), test-vision-web.py (S46), test-local-models-web.py (S47) and test-screen-watch-web.py (S48)."""
import daemon_lib
import asyncio, base64, json, os, re, urllib.parse, shutil, subprocess, sys, tempfile, threading, time, urllib.request, urllib.error
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import websockets

ROOT = os.getcwd()
# KAGENT_DIST: a build of the window somewhere else (the owner's daemon serves web/dist, which a test must not replace).
DIST = os.environ.get("KAGENT_DIST") or f"{ROOT}/web/dist"
SHOTS = tempfile.gettempdir() + "/kagent-s41-shots"
# Two checkouts can run their suites at the same time when each sets its own pair of ports.
PORT, CDP = int(os.environ.get("KAGENT_TEST_PORT", "18802")), int(os.environ.get("KAGENT_TEST_CDP", "9334"))
# The test daemon's own port, never the owner's 7878 (daemon_lib.guard); the page talks only to the mock on PORT, which forwards what it
# does not answer to this address.
DAEMON_PORT = int(os.environ.get("KAGENT_TEST_DAEMON_PORT") or daemon_lib.free_port())
DAEMON = f"http://127.0.0.1:{DAEMON_PORT}"
TOKEN = {"v": ""}


def model(pid, pname, mid, levels=(), image=False, local=None, free=None, ctx=200000, tools=True):
    """A model of GET /api/models; `local` and `free` are the flags of the chooser (chooser.md section 2), left out when None."""
    flags = {k: v for k, v in (("local", local), ("free", free)) if v is not None}
    return {"id": mid, "name": mid, "ref": f"{pid}::{mid}", "providerId": pid, "providerName": pname, **flags,
            "config": {"enabled": True, "contextWindow": ctx, "maxOutputTokens": 8000, "supportsToolCall": tools, "supportsImage": image,
                       "reasoningLevels": list(levels), "reasoningPatches": {}, "supportsLive": False, "liveProtocol": None, "requestPatch": None, "roles": ["chat"]}}


MODELS = [model("anthropic", "Anthropic", "claude-opus-4-6", ["low", "medium", "high"], True), model("anthropic", "Anthropic", "claude-haiku-4-5"),
          model("gemini", "Google Gemini", "models/gemini-3.8-flash", [], True)]
CFG = {}
CALLS = []
SESSIONS = {}
# The folders of the mock file system and the projects `GET /api/projects` lists (S42; set with `reset`).
DIRS = set()
PROJECTS = []
# The tickets of the mock (tickets.md): {"projects": [...], "tickets": [...]}; `reset(tickets=..., ticket_projects=...)` fills them.
TICKETS = {"projects": [], "tickets": []}
# The workflow runs of the mock (workflows.md): {id: run}, the workflows GET /api/workflows lists, and the children of a session
# (`GET /api/sessions/:id/subagents`); `reset(runs=[...], workflows=[...], run_children={...}, run_diffs={"<run>/<task>": diff})` fill them.
RUNS = {}
WORKFLOWS = []
OPENED = []  # the sessions the window read (`GET /api/sessions/:id`), in order
# The work panel (S43; set with `reset`): the background tasks per session, the output of a task, the messages per session,
# the pending approvals, and the reads of an output (`GET /api/background/:id/output`) as (task, tail).
TASKS = {}
OUTPUT = {}
MESSAGES = {}
APPROVALS = []
READS = []
# The images of the mock (S46): the bytes of each upload by session and id, and the uploads in order as (session, size).
IMAGES = {}
UPLOADS = []
# The local models page (S47; set with `reset(local=<the view of GET /api/local-models>)`): the view the mock answers and changes
# as the page downloads, cancels, removes and sets a model. Empty: the routes fall through to the daemon.
LOCAL = {}
# One GET of the local models routes whose body the mock holds until the suite releases it (`hold`, `held`, `release`): a read of the
# page that started before an action answers, with what was true when it was asked, after the action's own read, the order a loaded
# machine gives. The headers go out at once with no-store, so the browser does not make a second read of the same address wait for it.
HOLD = {"path": None, "arrived": threading.Event(), "go": threading.Event()}
# Settings -> General -> Root (api.md section 29): the mock answers it itself, never the test daemon, so no suite reaches a
# root helper; a suite changes it in place.
ROOT_VIEW = {"helper": "missing", "privilege": "sudo", "info": None, "expectedApi": 2, "daemonVersion": "test", "older": False, "rootShell": "unknown",
             "note": "the root helper is not installed", "commands": {"reinstall": ["# must print nothing: the agent can write this folder, so build the helper only from committed code you have read", "git -C /src/KAgent status --porcelain crates/kagent-priv Cargo.lock", "# the commit the helper is built from: read its changes to crates/kagent-priv first", "git -C /src/KAgent log -1 --format=%H -- crates/kagent-priv", "cd /src/KAgent", "cargo build --release -p kagent-priv", "sudo install -o root -g root -m 0755 target/release/kagent-priv /usr/local/libexec/kagent-priv"],
             "enable": ["sudo mkdir -p /etc/kagent && sudo touch /etc/kagent/allow-root-shell"], "disable": ["sudo rm -f /etc/kagent/allow-root-shell"]}}
# Routes a suite adds to the mock: callables (method, path, body) -> (status, body) or None; checked before the daemon routes.
ROUTES = []
# The query string of the request a route is answering (a route gets the path alone): `QUERY["v"]`.
QUERY = {"v": ""}
# The model keys the page saved with PUT /api/settings (chooser.md section 1), in order, as JSON text.
SETTING_PUTS = []
# The screen watch (S48; set with `reset(watch=<the watch of GET /api/screen-watch>, watch_model=<GET /api/screen-watch/model>)`):
# the watch the daemon would report (None: none runs), and the model line of the settings card.
WATCH = {}


# The voice session of the window opens a WebSocket on /live; a stand-in that stays open keeps the voice chip in the title bar.
FAKE_LIVE = """(() => { const Real = window.WebSocket; window.WebSocket = function (url, ...rest) { if (String(url).includes('/live?')) { const fake = { readyState: 1, send() {}, close() {}, onopen: null }; setTimeout(() => { fake.onopen && fake.onopen(); fake.onmessage && fake.onmessage({ data: JSON.stringify({ type: 'status', status: 'connecting' }) }); }, 20); return fake; } return new Real(url, ...rest); }; window.WebSocket.OPEN = 1; window.WebSocket.CONNECTING = 0; window.WebSocket.CLOSED = 3; window.WebSocket.CLOSING = 2; })();"""

# The window's own event stream (`/ws`) stands in for a socket the page can be fed through: `window.__emit(event)` is what
# the daemon would send (S43). The voice socket (`/live`) is left to the test that needs it.
FAKE_WS = """(() => { const Real = window.WebSocket; window.__socks = []; window.WebSocket = function (url, ...rest) { if (String(url).includes('/ws?')) { const fake = { readyState: 1, send() {}, close() {}, onopen: null, onmessage: null, onclose: null }; window.__socks.push(fake); setTimeout(() => fake.onopen && fake.onopen(), 10); return fake; } return new Real(url, ...rest); }; window.WebSocket.OPEN = 1; window.WebSocket.CONNECTING = 0; window.WebSocket.CLOSED = 3; window.WebSocket.CLOSING = 2; window.__emit = (ev) => window.__socks.forEach((s) => s.onmessage && s.onmessage({ data: JSON.stringify(ev) })); })();"""


def reset(**kw):
    CFG.clear()
    CFG.update(valid=True, default="gemini::models/gemini-3.8-flash", models=MODELS)
    CFG.update(kw)
    CALLS.clear()
    OPENED.clear()
    READS.clear()
    IMAGES.clear()
    UPLOADS.clear()
    DOCS.clear()
    # Stored images the session already has: {session: {id: base64 of a PNG}}.
    for sid, stored in (kw.get("images") or {}).items():
        for iid, b64 in stored.items():
            data = base64.b64decode(b64)
            IMAGES.setdefault(sid, {})[iid] = (data, *png_size(data))
    SETTING_PUTS.clear()
    LOCAL.clear()
    LOCAL.update(json.loads(json.dumps(kw["local"])) if kw.get("local") else {})
    HOLD["go"].set()
    HOLD["path"] = None
    WATCH.clear()
    WATCH.update(watch=json.loads(json.dumps(kw.get("watch"))), model=kw.get("watch_model") or {"model": "gemma3:4b", "server": "http://127.0.0.1:11434", "refusal": None})
    STUB["settings"].pop("screenWatch", None)
    TASKS.clear()
    TASKS.update({k: [dict(t) for t in v] for k, v in kw.get("tasks", {}).items()})
    OUTPUT.clear()
    OUTPUT.update(kw.get("outputs", {}))
    MESSAGES.clear()
    MESSAGES.update(kw.get("messages", {}))
    APPROVALS[:] = kw.get("approvals", [])
    SESSIONS.clear()
    DIRS.clear()
    DIRS.update(kw.get("dirs", ()))
    PROJECTS[:] = kw.get("projects", [])
    RUNS.clear()
    RUNS.update({r["id"]: json.loads(json.dumps(r)) for r in kw.get("runs", [])})
    WORKFLOWS[:] = json.loads(json.dumps(kw.get("workflows", [])))
    TICKETS["projects"] = json.loads(json.dumps(kw.get("ticket_projects", [])))
    TICKETS["tickets"] = json.loads(json.dumps(kw.get("tickets", [])))
    SESSIONS["s1"] = meta("s1", kw.get("session", {}))
    for sid, extra in (kw.get("sessions") or {}).items():
        SESSIONS[sid] = meta(sid, extra)


def meta(sid, extra=None):
    m = {"id": sid, "title": "Chat " + sid, "createdAt": "2026-11-27T08:00:00Z", "updatedAt": "2026-11-27T08:00:00Z", "messageCount": 0, "origin": "chat",
         "todo": [], "planning": False, "approvedPlan": None, "model": None, "reasoningLevel": None, "project": None, "pinned": False, "imagesNoticeShown": False, "archived": False, "renamed": False}
    m.update(extra or {})
    return m


# When a model the mock's router loads is loaded (`time.time()`), by its id.
LOADED_AT = {}


def local_models(method, path, body):
    """The local models routes of the mock (S47): None when the path is not one, else (status, body). Every change is in CALLS."""
    ref_of = lambda m: m.get("ref")
    lib = LOCAL.setdefault("library", {"dir": {"path": "/home/me/models", "setting": "", "isDefault": True, "exists": False, "freeMb": 61000}, "added": [], "files": []})
    if path == "/api/local-models/library" and method == "GET":
        # A model of the router is loaded 3 s after its Load: only the page's own reads every 2 s while one loads can see it.
        for f in lib["files"]:
            r = f.get("router") or {}
            if r.get("status") == "loading" and time.time() >= LOADED_AT.get(r["id"], 0):
                r["status"] = "loaded"
        return 200, lib
    if path in ("/api/local-models/router/load", "/api/local-models/router/unload") and method == "POST":
        CALLS.append(f"{method} {path} {json.dumps(body)}")
        row = next((f for f in lib["files"] if (f.get("router") or {}).get("id") == (body or {}).get("model")), None)
        if row is None:
            return 404, {"error": {"code": "not_found", "message": "not a model of the library"}}
        if path.endswith("/load"):
            row["router"] = dict(row["router"], status="loading", failed=False, exitCode=None)
            LOADED_AT[row["router"]["id"]] = time.time() + 3
            return 202, b""
        row["router"] = dict(row["router"], status="unloaded")
        return 204, b""
    if path.startswith("/api/local-models/library/") and path.rsplit("/", 1)[1] in ("ollama", "measure"):
        kind = path.rsplit("/", 1)[1]
        CALLS.append(f"{method} {path}" + (f" {json.dumps(body)}" if body else ""))
        row = next((f for f in lib["files"] if f["path"] == (body or {}).get("path")), None)
        if kind == "ollama":
            row["ollama"] = {"registered": method == "POST", "name": "kagent/" + row["name"][:-5].lower() if method == "POST" else None}
            return (200, {"name": row["ollama"]["name"]}) if method == "POST" else (204, b"")
        row["measured"] = {"tokensPerSecond": 16.0, "memoryMb": 4096, "at": "2026-11-29"}
        return 200, row["measured"]
    if path == "/api/local-models/library/add" and method in ("POST", "DELETE"):
        CALLS.append(f"{method} {path} {json.dumps(body)}")
        if method == "POST":
            lib["added"].append(body["path"])
            return 200, {"path": body["path"], "found": 1}
        lib["added"] = [p for p in lib["added"] if p != body["path"]]
        lib["files"] = [f for f in lib["files"] if f["path"] != body["path"]]
        return 204, b""
    hub = LOCAL.setdefault("hub", {"search": {"items": [], "next": None, "direct": False}, "repos": {}, "token": False})
    if path == "/api/local-models/hub/search" and method == "GET":
        CALLS.append(f"GET {path}?{QUERY['v']}")
        return 200, hub["search"]
    if path == "/api/local-models/hub/repo" and method == "GET":
        rid = urllib.parse.parse_qs(QUERY["v"]).get("id", [""])[0]
        CALLS.append(f"GET {path}?{QUERY['v']}")
        return (200, hub["repos"][rid]) if rid in hub["repos"] else (404, {"error": {"code": "not_found", "message": "the Hub has no such repository or file"}})
    if path == "/api/local-models/hub/token":
        if method == "GET":
            return 200, {"set": hub["token"]}
        CALLS.append(f"{method} {path}")
        hub["token"] = method == "PUT"
        return (200, {"set": True}) if method == "PUT" else (204, b"")
    picks = LOCAL.setdefault("picks", [])
    if path == "/api/local-models/picks" and method == "GET":
        return 200, {"picks": picks}
    if path == "/api/local-models/picks" and method in ("POST", "PUT", "DELETE"):
        CALLS.append(f"{method} {path} {json.dumps(body)}")
        if method == "POST":
            picks.append({"repo": body["repo"], "note": "", "license": "apache-2.0", "licenseWarnings": [], "added": "2026-11-29", "sparse": False, "files": []})
        elif method == "PUT":
            next(p for p in picks if p["repo"] == body["repo"])["note"] = body["note"]
        else:
            picks[:] = [p for p in picks if p["repo"] != body["repo"]]
        return (201, {"repo": body["repo"]}) if method == "POST" else (204, b"")
    if path == "/api/local-models/picks/seed" and method == "POST":
        CALLS.append(f"POST {path}")
        new = [p for p in LOCAL.get("seed", []) if p["repo"] not in [x["repo"] for x in picks]]
        picks.extend(new)
        return 200, {"added": len(new)}
    dls = LOCAL.setdefault("downloads", [])
    if path == "/api/local-models/downloads" and method == "GET":
        return 200, {"downloads": dls}
    if path == "/api/local-models/downloads" and method == "POST":
        CALLS.append(f"POST {path} {json.dumps(body)}")
        row = {"id": "dl-" + str(len(dls) + 1), "repo": body["repo"], "file": body["file"], "dest": f"/home/me/models/{body['repo']}/{body['file']}", "sizeBytes": 5_000_000_000, "sha256": "ab" * 32, "doneBytes": 0, "state": "downloading"}
        dls.append(row)
        return 202, {"rows": [row], "linked": []}
    md = re.fullmatch(r"/api/local-models/downloads/([^/]+)(/pause|/resume)?", path)
    if md:
        CALLS.append(f"{method} {path}")
        row = next((d for d in dls if d["id"] == md.group(1)), None)
        if not row:
            return 404, {"error": {"code": "not_found", "message": "no download"}}
        if method == "DELETE":
            dls.remove(row)
        elif md.group(2) == "/pause":
            row["state"] = "paused"
        else:
            row["state"] = "downloading"
            row.pop("error", None)
        return 204, b""
    if path == "/api/local-models/library/file" and method == "DELETE":
        CALLS.append(f"DELETE {path} {json.dumps(body)}")
        lib["files"] = [f for f in lib["files"] if f["path"] != body["path"]]
        return 204, b""
    if path == "/api/local-models" and method == "GET":
        return 200, LOCAL
    if path == "/api/local-models/pull" and method == "POST":
        CALLS.append(f"POST {path} {json.dumps(body)}")
        m = next((x for x in LOCAL["recommended"] if x["id"] == body.get("id")), None)
        if not m:
            return 400, {"error": {"code": "invalid_input", "message": "not on the list"}}
        LOCAL["pulls"] = [p for p in LOCAL["pulls"] if p["id"] != m["id"]] + [{"id": m["id"], "state": "pulling", "doneMb": 0, "totalMb": m["sizeMb"]}]
        return 202, {"id": m["id"], "pulls": LOCAL["pulls"]}
    mc = re.fullmatch(r"/api/local-models/pull/(.+)", path)
    if mc and method == "DELETE":
        CALLS.append(f"DELETE {path}")
        LOCAL["pulls"] = [p for p in LOCAL["pulls"] if p["id"] != urllib.parse.unquote(mc.group(1))]
        return 204, b""
    if path == "/api/local-models/catalog" and method == "DELETE":
        # A llama entry (local-models.md section 13B.4): unloaded, then its files deleted.
        CALLS.append(f"DELETE {path} {json.dumps(body)}")
        m = next((x for x in LOCAL["recommended"] if x["id"] == body.get("id")), None)
        if not m or m.get("engine") != "llama":
            return 400, {"error": {"code": "invalid_input", "message": "not a llama.cpp model of the list"}}
        m.update(installed=False, have=0, paths=[], installedMb=0, preset=None)
        return 204, b""
    mr = re.fullmatch(r"/api/local-models/(.+)", path)
    if mr and method == "DELETE":
        CALLS.append(f"DELETE {path}")
        m = next((x for x in LOCAL["recommended"] if x["id"] == urllib.parse.unquote(mr.group(1))), None)
        if m and m["usedFor"]:
            return 409, {"error": {"code": "conflict", "message": f"{m['id']} is still set as {', '.join(m['usedFor'])} in Settings"}}
        if m:
            m.update(installed=False, installedId=None, ref=None)
        return 204, b""
    return None


def local_settings(body):
    """A `PUT /api/settings` that names a model (the "Use for ..." buttons) changes `usedFor` of the mock's view."""
    if "models" in (body or {}):
        CALLS.append(f"PUT /api/settings {json.dumps(body)}")
        LOCAL.setdefault("library", {"dir": {}, "added": [], "files": []})["dir"]["setting"] = body["models"].get("dir", "")
    for key in ("chatModel", "fastModel", "fallbackModel", "visionModel"):
        if key in (body or {}):
            CALLS.append(f"PUT /api/settings {json.dumps(body)}")
            for m in LOCAL["recommended"]:
                m["usedFor"] = [u for u in m["usedFor"] if u != key] + ([key] if m.get("ref") and m["ref"] == body[key] else [])


def run_row(r):
    """The row of GET /api/runs for a run."""
    needs = r["state"] in ("awaiting_approval", "awaiting_checks") or any(t["state"] == "needs_owner" for t in r["tasks"]) or any(q["state"] == "escalated" for q in r.get("questions", []))
    return {"id": r["id"], "title": r["title"], "workflow": r["workflow"], "project": r["project"], "state": r["state"], "reason": r.get("reason", ""),
            "done": sum(t["state"] == "done" for t in r["tasks"]), "total": len(r["tasks"]), "needsOwner": needs, "ticket": r.get("ticket"), "comparison": r.get("comparison"), "createdAt": r["createdAt"], "updatedAt": r["updatedAt"]}


# The answer of GET /api/readiness when a check sets one (the watches of the runs page).
READINESS = None


def runs_route(method, path, body):
    """The runs routes of the mock (workflows.md section 6): None when the path is not one, else (status, body). Calls are in CALLS."""
    err = lambda status, code, message: (status, {"error": {"code": code, "message": message}})
    if path == "/api/workflows" and method == "GET":
        return 200, {"workflows": WORKFLOWS, "invalid": []}
    if path == "/api/runs" and method == "GET":
        return 200, {"runs": [run_row(r) for r in RUNS.values()]}
    if path == "/api/runs" and method == "POST":
        CALLS.append(f"POST {path} {json.dumps(body)}")
        if CFG.get("run_error"):
            return err(409, "conflict", CFG["run_error"])
        n = len(RUNS) + 1
        goal = body["goal"]
        r = {"id": f"run_new{n}", "title": goal.splitlines()[0][:80], "workflow": body["workflow"], "project": body["project"], "state": "planning", "reason": "", "ticket": body.get("ticket"), "goal": goal,
             "definition": next(({"name": w["name"], "description": w["description"], "steps": w["steps"]} for w in WORKFLOWS if w["name"] == body["workflow"]), {"name": body["workflow"], "description": "", "steps": []}),
             "originSession": None, "runSession": f"rs_new{n}", "planSummary": "", "tasks": [], "questions": [], "messages": [], "plannerSession": None, "rejections": 0, "report": "",
             "createdAt": "2026-11-28T11:00:00Z", "updatedAt": "2026-11-28T11:00:00Z"}
        RUNS[r["id"]] = r
        return 201, r
    m = re.fullmatch(r"/api/runs/([^/]+)(?:/(stop|pause|continue|plan|checks/approve)|/tasks/([^/]+)/(decision|diff|continue|retry|comments)|/questions/([^/]+)/answer|/(worktrees)/cleanup)?", path)
    if m:
        r = RUNS.get(m.group(1))
        if not r:
            return err(404, "not_found", f"no run '{m.group(1)}'")
        if not m.group(2) and not m.group(3) and not m.group(5) and not m.group(6):
            return 200, r
        if m.group(3) and m.group(4) == "diff":
            CALLS.append(f"GET {path}")
            d = CFG.get("run_diffs", {}).get(f"{m.group(1)}/{m.group(3)}")
            return (200, d) if d else err(409, "conflict", "not a git repository")
        CALLS.append(f"POST {path} {json.dumps(body)}")
        if m.group(3) and m.group(4) == "comments":
            # The owner's line comments as one note to the worker (diff.md section 9): CFG["comment_via"] says which way it went.
            if CFG.get("comment_error"):
                return err(409, "conflict", CFG["comment_error"])
            return 202, {"via": CFG.get("comment_via", "steering"), "id": "st_1", "state": "queued", "comments": len(body.get("comments", []))}
        if CFG.get("run_refuse"):
            return err(409, "conflict", CFG["run_refuse"])
        what = m.group(2)
        if m.group(6):
            # The owner removes finished worktrees (workflows.md section 13.7): CFG["run_cleanup"] says which stay and why.
            kept = CFG.get("run_cleanup", {})
            removed = []
            for e in r.get("stack", []):
                if e["task"] in kept or e["worktreeState"] == "removed":
                    continue
                e["worktreeState"] = "removed"
                removed.append({"task": e["task"], "path": e["worktree"]})
            return 200, {"removed": removed, "kept": [{"task": k, "path": "", "why": w} for k, w in kept.items()]}
        if m.group(4) == "retry":
            # The owner's Retry (workflows.md section 15.3): the failed task goes back to work, its dependents wait again, a failed run reopens.
            t = next(x for x in r["tasks"] if x["id"] == m.group(3))
            if t["state"] != "failed":
                return err(409, "conflict", f"task {t['id']} is {t['state']}: only a failed task can be retried")
            t.update(state="implementing", error="")
            t.setdefault("attempts", []).append({"n": len(t["attempts"]) + 1, "startedAt": "2026-11-28T12:00:00Z", "endedAt": None, "worker": "subagent:implementer", "model": None, "auto": False,
                                                 "outcome": None, "transient": False, "reason": "", "usage": {"requests": None, "inputTokens": None, "outputTokens": None, "cost": None, "seconds": 0, "unreportedRequests": 0, "unpricedRequests": 0, "refused": 0}})
            for x in r["tasks"]:
                if x["state"] == "blocked" and not any(next(y for y in r["tasks"] if y["id"] == d)["state"] in ("failed", "blocked", "dropped", "stopped") for d in x["dependsOn"]):
                    x.update(state="waiting", error="")
            if r["state"] == "failed":
                r.update(state="working", reason="", report="")
        elif m.group(4) == "continue":
            t = next(x for x in r["tasks"] if x["id"] == m.group(3))
            if t["state"] != "parked":
                return err(409, "conflict", f"task {t['id']} is not parked")
            t["state"] = (t.get("park") or {}).get("stage", "implementing")
            t["park"] = None
            r["state"] = "working"
        elif what == "continue" and r["state"] == "parked":
            for t in r["tasks"]:
                if t["state"] == "parked":
                    t["state"], t["park"] = (t.get("park") or {}).get("stage", "implementing"), None
            r["state"] = "working"
        elif what == "checks/approve":
            # The owner approves exactly the commands the card showed (workflows.md section 16.3); the run then starts.
            shown = sorted(p["hash"] for p in r.get("pendingChecks", []))
            if r["state"] != "awaiting_checks":
                return err(409, "conflict", "the run does not wait for check commands to be approved")
            if sorted(set(body.get("hashes", []))) != shown:
                return err(409, "conflict", "the commands changed: read the card again")
            r.update(state="planning", pendingChecks=[])
        elif what == "stop":
            r["state"] = "stopped"
        elif what == "pause":
            r["state"] = "paused"
        elif what == "continue":
            r["state"] = "working"
        elif what == "plan":
            if body.get("action") == "approve":
                if body.get("tasks"):
                    keep = {t["id"]: t for t in r["tasks"]}
                    r["tasks"] = [dict(keep[t["id"]], title=t.get("title") or keep[t["id"]]["title"]) for t in body["tasks"]]
                r["state"] = "working"
            else:
                r["state"] = "planning"
        elif m.group(4) == "decision":
            t = next(x for x in r["tasks"] if x["id"] == m.group(3))
            t["state"] = {"more_round": "changes", "accept": "done", "drop": "dropped"}[body["choice"]]
        elif m.group(5):
            q = next(x for x in r["questions"] if x["id"] == m.group(5))
            q.update(state="answered", answer=body["text"], answeredBy="owner")
        return 200, r
    m = re.fullmatch(r"/api/sessions/([^/]+)/subagents", path)
    if m and method == "GET" and (m.group(1) in CFG.get("run_children", {}) or any(r["runSession"] == m.group(1) for r in RUNS.values())):
        return 200, {"children": CFG.get("run_children", {}).get(m.group(1), [])}
    return None


def ticket(key, title, state="todo", project="/home/me/code/kagent", **extra):
    """A ticket as GET /api/tickets lists it (tickets.md section 2)."""
    t = {"key": key, "project": project, "title": title, "description": "", "state": state, "priority": "none", "labels": [], "parent": None, "links": [], "assignee": None,
         "doneWhen": [], "notes": [], "history": [{"at": "2026-11-28T09:00:00Z", "by": "owner", "what": "created"}], "createdAt": "2026-11-28T09:00:00Z", "updatedAt": "2026-11-28T09:00:00Z"}
    t.update(extra)
    return t


def health_route(method, path, body):
    """The health routes of the mock (health.md section 5): CFG["health"] is the report, CFG["health_scan"] the one a scan gives, CFG["health_fix"]
    the answer of a fix (`output`, and `after`, the report once it ran). Every POST is in CALLS."""
    if path == "/api/health" and method == "GET":
        return 200, {"report": CFG.get("health"), "scanning": False}
    if path == "/api/health/scan" and method == "POST":
        CALLS.append("POST /api/health/scan")
        if CFG.get("health_scan_delay"):
            time.sleep(CFG["health_scan_delay"])
        CFG["health"] = CFG.get("health_scan") or CFG.get("health")
        return 200, {"report": CFG.get("health")}
    if path.startswith("/api/health/weekly"):
        return weekly_route(method, path, body)
    if path == "/api/ui/tools/health/call" and method == "POST":
        CALLS.append(f"POST {path} {json.dumps(body)}")
        fix = CFG.get("health_fix") or {}
        if fix.get("after"):
            CFG["health"] = fix["after"]
        return 200, {"status": fix.get("status", "ok"), "output": fix.get("output", "done"), "durationMs": 5}
    return None


WEEKLY_RANGES = {"hour": (0, 23), "crashesPerWeek": (1, 1000), "failedUnits": (1, 1000), "diskFreePercent": (1, 90), "journalErrorsPerDay": (1, 1000000)}


def weekly_route(method, path, body):
    """The weekly check's routes (health.md section 9.5): CFG["weekly"] is {weekly, task}; a PUT merges and refuses a value out of its range like the daemon; every
    change and "Run now" is in CALLS."""
    w = CFG.setdefault("weekly", {"weekly": {"enabled": False, "day": "sunday", "hour": 10, "crashesPerWeek": 3, "failedUnits": 1, "diskFreePercent": 10, "journalErrorsPerDay": 200, "cleanOwnTemp": True},
                                  "task": {"id": "task_health_weekly", "enabled": False, "nextRun": None, "lastRun": None, "lastStatus": None, "lastResult": None, "running": False}})
    if path == "/api/health/weekly" and method == "GET":
        return 200, w
    if path == "/api/health/weekly" and method == "PUT":
        CALLS.append(f"PUT {path} {json.dumps(body)}")
        for k, v in body.items():
            lo_hi = WEEKLY_RANGES.get(k)
            if lo_hi and not (lo_hi[0] <= v <= lo_hi[1]):
                return 400, {"error": {"code": "invalid_input", "message": f"invalid settings.health.weekly.{k}: must be between {lo_hi[0]} and {lo_hi[1]}, not {v}"}}
        w["weekly"].update(body)
        w["task"]["enabled"] = w["weekly"]["enabled"]
        w["task"]["nextRun"] = "2026-12-06T10:00:00+01:00" if w["weekly"]["enabled"] else None
        return 200, w
    if path == "/api/health/weekly/run" and method == "POST":
        CALLS.append(f"POST {path}")
        w["task"].update({"running": True, "lastStatus": "running"})
        return 202, w
    return None


def disk_route(method, path, body):
    """The Disk and footprint routes of the mock (health.md section 7, footprint.md): CFG["disk"] is {home, filesystems, unavailable, usage},
    a POST of the scan runs for CFG["disk_polls"] polls (default 2) and then gives CFG["disk"]["usage"]. Every POST and DELETE is in CALLS."""
    d = CFG.get("disk") or {}
    idle = {"phase": "idle", "root": "", "entries": 0, "bytes": 0, "current": "", "error": None, "result": None}
    st = CFG.setdefault("_disk_state", dict(idle))
    if path == "/api/disk" and method == "GET":
        return 200, {"home": d.get("home", "/home/me"), "filesystems": d.get("filesystems"), "unavailable": d.get("unavailable"), "scan": st}
    if path == "/api/disk/scan" and method == "GET":
        if st["phase"] == "running":
            st["_polls"] = st.get("_polls", 0) + 1
            if st["_polls"] > CFG.get("disk_polls", 2):
                st.update(phase="failed" if d.get("fail") else "done", result=None if d.get("fail") else d.get("usage"), error=d.get("fail"))
            else:
                st.update(entries=1200 * st["_polls"], bytes=3_000_000_000 * st["_polls"], current="/home/me/Videos")
        return 200, st
    if path == "/api/disk/scan" and method == "POST":
        CALLS.append(f"POST /api/disk/scan {json.dumps(body)}")
        st.clear()
        st.update(idle, phase="running", root=d.get("home", "/home/me"), result=(CFG.get("_disk_prev") or None))
        return 202, {"started": True, "root": d.get("home", "/home/me")}
    if path == "/api/disk/scan" and method == "DELETE":
        CALLS.append("DELETE /api/disk/scan")
        st.update(phase="done", result=d.get("usage"))
        return 200, st
    if path == "/api/disk/model-dupes" and CFG.get("dupes") is not None:
        # The read-only duplicate model files search (models-folder.md section 7): CFG["dupes"] = {"result": report, "polls": n}; without it the real daemon answers.
        dp = CFG.get("dupes") or {}
        ds = CFG.setdefault("_dupes_state", {"phase": "idle", "totalBytes": 0, "doneBytes": 0, "filesTotal": 0, "filesDone": 0, "current": "", "error": None, "result": None})
        if method == "GET":
            if ds["phase"] == "running" and not dp.get("hold"):
                ds["_polls"] = ds.get("_polls", 0) + 1
                if ds["_polls"] > dp.get("polls", 1):
                    ds.update(phase="done", result=dp.get("result"))
                else:
                    ds.update(totalBytes=8_000_000_000, doneBytes=2_000_000_000 * ds["_polls"], current="/models/a/Big.gguf")
            return 200, {k: v for k, v in ds.items() if k != "_polls"}
        CALLS.append(f"{method} /api/disk/model-dupes")
        if method == "POST":
            ds.update(phase="running", result=None, _polls=0, doneBytes=0)
            return 202, {"started": True}
        ds.update(phase="done", result=dp.get("partial"))
        return 200, {k: v for k, v in ds.items() if k != "_polls"}
    if path == "/api/disk/open" and method == "POST":
        CALLS.append(f"POST /api/disk/open {json.dumps(body)}")
        return 200, {"opened": body.get("path")}
    if path == "/api/footprint" and method == "GET":
        return 200, CFG.get("footprint") or {"build": "release", "daemon": {"cpuSecs": 8.2, "childrenCpuSecs": 0.4, "rssKb": 44000, "threads": 37, "openFiles": 30, "uptimeSecs": 3600}, "spawns": {"lastHour": {"journalctl": 1, "df": 12}}, "idle": False,
                                           "checks": [{"name": "idle CPU (daemon and its helpers)", "value": 0.1, "limit": 0.5, "unit": "% of a core", "ok": True}, {"name": "daemon memory (RSS)", "value": 43.0, "limit": 80, "unit": "MB", "ok": True}, {"name": "helper programs started per minute", "value": 0.2, "limit": 1, "unit": "per minute", "ok": True}]}
    if path == "/api/footprint/unit" and method == "GET":
        return 200, CFG.get("unit") or {"installed": True, "path": "/home/me/.config/systemd/user/kagentd.service", "wouldAdd": ["MemoryHigh=1G", "MemoryMax=4G", "CPUWeight=80", "TasksMax=4096"], "canUpdate": True, "note": "the unit can be updated: the limits apply at the next start of the daemon"}
    if path == "/api/footprint/unit" and method == "POST":
        CALLS.append("POST /api/footprint/unit")
        done = {"installed": True, "path": "/home/me/.config/systemd/user/kagentd.service", "wouldAdd": [], "canUpdate": False, "note": "the unit has the limits"}
        CFG["unit"] = done
        return 200, {"added": ["MemoryHigh=1G", "MemoryMax=4G", "CPUWeight=80", "TasksMax=4096"], "status": done, "note": "the limits apply at the next start of the daemon"}
    return None


def cleanup_route(method, path, body):
    """The cleanup groups of the Disk page (health.md section 7.1 to 7.3). CFG["cleanup"] maps a group id to {"list": the listing a press gives,
    "polls": polls it takes (default 1), "errors": {item id: error}, "name", "blurb"}. Every POST and DELETE is in CALLS; a removal checks the confirm."""
    import re as _re
    names = {"dev": "Developer caches", "docker": "Docker and Podman", "models": "Models", "vms": "Virtual machines", "old": "Old large files", "browsers": "Browser caches"}
    blurbs = {"vms": "Disk images of virtual machines. Listed only: remove a machine in the program that made it."}
    groups = CFG.setdefault("_cl", {g: {"phase": "idle", "list": None, "error": None, "_polls": 0} for g in names})
    def status(g):
        s = groups[g]
        return {"id": g, "name": names[g], "blurb": blurbs.get(g, names[g] + "."), "phase": s["phase"], "error": s["error"], "list": s["list"]}
    if path == "/api/disk/cleanup" and method == "GET":
        return 200, {"groups": [status(g) for g in names], "removing": False}
    m = _re.fullmatch(r"/api/disk/cleanup/([a-z]+)(/list|/remove)?", path)
    if not m or m.group(1) not in names:
        return None
    g, tail = m.group(1), m.group(2)
    s, conf = groups[g], (CFG.get("cleanup") or {}).get(g, {})
    if tail is None and method == "GET":
        if s["phase"] == "running":
            s["_polls"] += 1
            if s["_polls"] > conf.get("polls", 1):
                s.update(phase="done", list=conf.get("list"))
        return 200, status(g)
    if tail == "/list" and method == "POST":
        CALLS.append(f"POST /api/disk/cleanup/{g}/list {json.dumps(body)}")
        if s["phase"] == "running":
            return 409, {"error": {"code": "conflict", "message": "already being listed"}}
        s.update(phase="running", _polls=0, error=None)
        return 202, {"started": True}
    if tail == "/list" and method == "DELETE":
        CALLS.append(f"DELETE /api/disk/cleanup/{g}/list")
        lst = dict(conf.get("list") or {}, partial=True, partialReason="cancelled")
        s.update(phase="done", list=lst)
        return 200, status(g)
    if tail == "/remove" and method == "POST":
        CALLS.append(f"POST /api/disk/cleanup/{g}/remove {json.dumps(body)}")
        if g == "vms":
            return 400, {"error": {"code": "list_only", "message": "the virtual machines are listed only"}}
        items = {i["id"]: i for i in (s["list"] or {}).get("items", [])}
        ids = body.get("ids", [])
        total = sum(items[i]["bytes"] for i in ids if i in items)
        if any(i not in items for i in ids) or body.get("confirm") != {"count": len(ids), "bytes": total}:
            return 409, {"error": {"code": "conflict", "message": "the list changed: look again"}}
        errors = conf.get("errors", {})
        results = [{"id": i, "ok": i not in errors, "error": errors.get(i), "trashed": items[i]["how"] == "moved to the trash", "bytes": items[i]["bytes"]} for i in ids]
        gone = {r["id"] for r in results if r["ok"]}
        left = [i for i in s["list"]["items"] if i["id"] not in gone]
        before = s["list"]["totalBytes"]
        after = sum(i["bytes"] for i in left)
        lst = dict(s["list"], items=left, totalBytes=after, shown=len(left), found=len(left))
        s.update(phase="done", list=lst)
        return 200, {"results": results, "removed": len(gone), "failed": len(results) - len(gone), "freedBytes": before - after if conf.get("measure", True) else 0,
                     "trashedBytes": sum(r["bytes"] for r in results if r["ok"] and r["trashed"]), "before": before, "after": after, "list": lst}
    return None


def mock_missing(kind, project, done_when):
    """A STAND-IN of the daemon's check (factory.md section 3.1; the real one is crates/kagentd/src/tickets/kind.rs): the suite tests what
    the page does with the answer, not the rule. No kind and a note are ready."""
    if kind in (None, "note"):
        return []
    out = []
    if kind in ("project", "self") and not project:
        out.append({"item": "project", "question": "which project is it for?"})
    if not [l for l in (done_when or []) if l.strip()]:
        out.append({"item": "doneWhen", "question": "how will we know it worked? Give at least one line (done_when)."})
    return out


def ticket_out(t):
    """A ticket as the daemon sends it: `ready` and, while something is missing, `missing` (tickets.md section 4)."""
    out = dict(t)
    missing = mock_missing(t.get("kind"), t.get("project"), t.get("doneWhen"))
    out["ready"] = not missing
    out.pop("missing", None)
    if missing:
        out["missing"] = missing
    return out


def review_finding(id, title, kind="looping_subagent", session="s1", **extra):
    """A finding of the session review as GET /api/review lists it (factory.md section 9.4)."""
    f = {"id": id, "session": session, "sessionTitle": "Voice 2026-12-06", "kind": kind, "subject": "coder_run", "cause": f"{kind}:{id}", "title": title,
         "happened": "coder_run was started 4 times in one session.", "evidence": [{"message": 10, "quote": "Starting Claude Code."}, {"message": 15, "quote": "a run of claude-plan in KAgent is going on already"}],
         "ticket": {"title": "Do not start a coder run twice", "doneWhen": ["a replay of the session starts coder_run once"]}, "sure": "high", "by": "claude", "state": "proposed",
         "ticketKey": None, "createdAt": "2026-12-16T09:00:00Z", "decidedAt": None}
    f.update(extra)
    return f


def review_route(method, path, body):
    """The session review routes of the mock (factory.md section 9): CFG["review"] is the view; start, accept, drop and join change it like the
    daemon (accept makes a self ticket in the backlog with label from-review). Every POST is in CALLS."""
    view = CFG.setdefault("review", {"enabled": True, "sessionsPerDay": 10, "today": 0, "running": False, "last": None, "findings": []})
    err = lambda status, code, message: (status, {"error": {"code": code, "message": message}})
    if path == "/api/review" and method == "GET":
        if view["running"]:
            CFG["review_polls"] = CFG.get("review_polls", 1) - 1
            if CFG["review_polls"] < 0:
                view["running"] = False
                if view.get("last"):
                    view["last"]["endedAt"] = "2026-12-16T10:00:05Z"
        return 200, view
    if method != "POST":
        return None
    CALLS.append(f"POST {path} {json.dumps(body)}")
    if path == "/api/review/start":
        if not view["enabled"]:
            return err(409, "conflict", "the session review is off (review.enabled)")
        if view["running"]:
            return err(409, "conflict", "a review is going on")
        view["running"] = True
        view["last"] = {"startedAt": "2026-12-16T10:00:00Z", "endedAt": None, "sessions": [{"id": "s9", "title": "Today's chat", "outcome": "clean", "findings": 0, "dropped": 0, "reason": ""}]}
        CFG["review_polls"] = CFG.get("review_polls", 1)
        return 200, {"started": True, "sessions": 1}
    m = re.fullmatch(r"/api/review/findings/([a-z0-9-]+)/(accept|drop|join)", path)
    if not m:
        return None
    f = next((x for x in view["findings"] if x["id"] == m.group(1)), None)
    if not f:
        return err(404, "not_found", f"no finding {m.group(1)}")
    if f["state"] != "proposed":
        return err(409, "conflict", f"finding {f['id']} was decided already ({f['state']})")
    act = m.group(2)
    if act == "drop":
        f.update(state="dropped", decidedAt="2026-12-16T10:00:00Z")
        return 200, f
    if act == "join":
        if not any(t["key"] == body.get("key") for t in TICKETS["tickets"]):
            return err(404, "not_found", f"no ticket {body.get('key')}")
        f.update(state="joined", ticketKey=body["key"], decidedAt="2026-12-16T10:00:00Z")
        return 200, f
    n = max([int(t["key"].rsplit("-", 1)[1]) for t in TICKETS["tickets"] if t["key"].startswith("KA-")] + [0]) + 1
    t = ticket(f"KA-{n}", f["ticket"]["title"], "backlog", labels=["from-review", "self"], doneWhen=f["ticket"]["doneWhen"], kind="self")
    TICKETS["tickets"].append(t)
    f.update(state="accepted", ticketKey=t["key"], decidedAt="2026-12-16T10:00:00Z")
    return 200, {"finding": f, "ticket": ticket_out(t)}


def tickets_route(method, path, body):
    """The tickets routes of the mock: None when the path is not one, else (status, body). Every change is in CALLS."""
    err = lambda status, message: (status, {"error": {"code": "invalid_input" if status == 400 else "not_found", "message": message}})
    not_ready = lambda missing: (400, {"error": {"code": "not_ready", "message": "the ticket is not ready:\n" + "\n".join("- " + m["question"] for m in missing)}})
    if path == "/api/tickets" and method == "GET":
        return 200, {"projects": TICKETS["projects"], "tickets": [ticket_out(t) for t in TICKETS["tickets"]]}
    if path == "/api/tickets/check" and method == "POST":
        CALLS.append(f"POST {path} {json.dumps(body)}")
        missing = mock_missing(body.get("kind"), body.get("project"), body.get("doneWhen"))
        return 200, {"ready": not missing, "missing": missing}
    if path == "/api/tickets" and method == "POST":
        CALLS.append(f"POST {path} {json.dumps(body)}")
        title = (body.get("title") or "").strip()
        if not title or len(title) > 200:
            return err(400, f"title: 1 to 200 characters (it has {len(title)})")
        project = body.get("project")
        missing = mock_missing(body.get("kind"), project, body.get("doneWhen"))
        if missing:
            return not_ready(missing)
        info = next((p for p in TICKETS["projects"] if p["path"] == project), None)
        if project and not info and project not in DIRS and not any(x["path"] == project for x in PROJECTS):
            return err(400, f"not a directory: {project}")
        if not info:
            info = {"id": "p%d" % len(TICKETS["projects"]), "path": project, "name": project.rsplit("/", 1)[-1] if project else "Inbox", "prefix": "IN" if not project else "NW", "count": 0}
            TICKETS["projects"].append(info)
        n = max([int(t["key"].rsplit("-", 1)[1]) for t in TICKETS["tickets"] if t["key"].startswith(info["prefix"] + "-")] + [0]) + 1
        info["count"] += 1
        t = ticket(f"{info['prefix']}-{n}", title, body.get("state", "todo"), project, **{k: v for k, v in body.items() if k in ("description", "priority", "labels", "doneWhen", "kind")})
        TICKETS["tickets"].append(t)
        return 201, ticket_out(t)
    if path == "/api/tickets/signals" and method == "GET":
        CALLS.append("GET /api/tickets/signals")
        return 200, CFG.get("ticket_signals", {"signals": [], "proposals": [], "truncated": False})
    if path == "/api/tickets/signals/set-aside" and method == "POST":
        CALLS.append(f"POST {path} {json.dumps(body)}")
        sig = CFG.get("ticket_signals", {})
        if not sig.get("recordBroken"):
            return err(409, "the record of the signals can be read: nothing was set aside")
        sig["recordBroken"] = False
        return 200, {"ok": True, "setAside": "ticket-signals.json.damaged-20261216T090000.000000Z"}
    if path == "/api/tickets/proposals" and method == "POST":
        CALLS.append(f"POST {path} {json.dumps(body)}")
        sig = CFG.get("ticket_signals", {})
        if not any(p["id"] == body.get("id") for p in sig.get("proposals", [])):
            return err(404, f"no proposal {body.get('id')}")
        sig["proposals"] = [p for p in sig["proposals"] if p["id"] != body.get("id")]
        return 200, {"ok": True}
    m = re.fullmatch(r"/api/tickets/([A-Za-z0-9]+-\d+)/align", path)
    if m and method == "POST":
        CALLS.append(f"POST {path} {json.dumps(body)}")
        t = next((x for x in TICKETS["tickets"] if x["key"] == m.group(1)), None)
        mark = next((x for x in (t or {}).get("outOfLine", []) if x["id"] == body.get("mark")), None)
        if not mark:
            return err(404, f"{m.group(1)} has no mark {body.get('mark')}")
        t["outOfLine"].remove(mark)
        if body.get("action") == "accept":
            t["notes"].append({"at": "2026-11-28T10:00:00Z", "by": "owner", "text": f"Aligned with {mark['source']}: {mark['what']}."})
        return 200, t
    # The desk of a ticket (factory.md section 5): CFG["ticket_desk"] maps a key to its view; Plan, Go, Ask for changes and Drop change it.
    m = re.fullmatch(r"/api/tickets/([A-Za-z0-9]+-\d+)/desk(?:/(plan|go|changes|drop|build))?", path)
    if m:
        view = CFG.setdefault("ticket_desk", {}).get(m.group(1))
        if view is None:
            return err(404, f"no ticket {m.group(1)}")
        if method == "GET" and not m.group(2):
            CALLS.append(f"GET {path}")
            return 200, view
        if method != "POST" or not m.group(2):
            return err(400, "no such route")
        CALLS.append(f"POST {path} {json.dumps(body)}")
        act = m.group(2)
        if act == "go":
            if body.get("planHash") != view.get("planHash") or view.get("stale"):
                return 409, {"error": {"code": "stale", "message": "the ticket or the plan changed after you read it: read it again"}}
            view.update(phase="building", buildRun="run_b1", canGo=False, canPlan=False, reason="")
        elif act in ("plan", "changes"):
            view.update(phase="planning", round=view["round"] + 1, canGo=False, canPlan=False, reason="", stale=False)
        elif act == "drop":
            view.update(phase="dropped", canGo=False, canPlan=False, reason="Dropped at the desk.")
        elif act == "build":
            # Who builds it, kept on the ticket (factory.md section 10.6).
            if body.get("build") not in ("single", "team"):
                return err(400, "expected {build: single | team}")
            view.update(ticketBuild=body["build"])
        return 200, view
    # The Jira mirror's view of a ticket (tickets.md section 16.3): off unless a suite's own route says otherwise (test-tickets-jira-web.py).
    m = re.fullmatch(r"/api/tickets/([A-Za-z0-9]+-\d+)/jira", path)
    if m and method == "GET":
        t = next((x for x in TICKETS["tickets"] if x["key"] == m.group(1)), None)
        if not t:
            return err(404, f"no ticket {m.group(1)}")
        return 200, {"enabled": False, "project": "", "issueType": "Task", "site": "", "backend": None, "canWrite": False, "why": "no Jira backend is connected: Settings -> Time tracker -> Jira",
                     "preview": {"summary": t["title"], "description": t.get("description", ""), "digest": "0000000000000000", "removed": False}, "jira": None}
    m = re.fullmatch(r"/api/tickets/([A-Za-z0-9]+-\d+)/comments", path)
    if m and method == "POST":
        # The owner's line comments on a ticket's diff become one note of the ticket (diff.md section 10).
        CALLS.append(f"POST {path} {json.dumps(body)}")
        t = next((x for x in TICKETS["tickets"] if x["key"] == m.group(1)), None)
        if not t:
            return err(404, f"no ticket {m.group(1)}")
        if CFG.get("comment_error"):
            return err(409, CFG["comment_error"])
        t["notes"].append({"at": "2026-11-28T10:00:00Z", "by": "owner", "text": "Review comments from the owner on the changes of this ticket"})
        return 202, {"via": "ticket", "state": "noted", "comments": len(body.get("comments", [])), "notes": len(t["notes"])}
    m = re.fullmatch(r"/api/tickets/([A-Za-z0-9]+-\d+)/related", path)
    if m and method == "GET":
        CALLS.append(f"GET {path}")
        return 200, CFG.get("ticket_related", {}).get(m.group(1), {"key": m.group(1), "related": [], "truncated": False})
    m = re.fullmatch(r"/api/tickets/([A-Za-z0-9]+-\d+)", path)
    if m:
        t = next((x for x in TICKETS["tickets"] if x["key"] == m.group(1)), None)
        if not t:
            return err(404, f"no ticket {m.group(1)}")
        if method == "DELETE":
            CALLS.append(f"DELETE {path}")
            TICKETS["tickets"].remove(t)
            return 204, b""
        if method == "PUT":
            CALLS.append(f"PUT {path} {json.dumps(body)}")
            if "title" in body and not (1 <= len(body["title"].strip()) <= 200):
                return err(400, f"title: 1 to 200 characters (it has {len(body['title'].strip())})")
            said = []
            # the daemon's rule: a ticket that is not ready may rest, it may not be put to work (factory.md section 3.3)
            kind, state = body.get("kind", t.get("kind")), body.get("state", t["state"])
            lacks = mock_missing(kind, t.get("project"), body.get("doneWhen", t.get("doneWhen")))
            was = mock_missing(t.get("kind"), t.get("project"), t.get("doneWhen"))
            if lacks and state in ("todo", "in_progress", "in_review") and (state != t["state"] or kind != t.get("kind") or not was):
                return not_ready(lacks)
            if body.get("kind") and body["kind"] != t.get("kind"):
                t["kind"] = body["kind"]
                said.append(f"kind: {body['kind']}")
            for field in ("title", "description", "state", "priority", "labels", "parent", "links", "assignee", "doneWhen"):
                if field in body and body[field] != t[field]:
                    t[field] = body[field]
                    said.append(f"{field}: {body[field]}" if field in ("state", "priority") else field)
            if body.get("note"):
                t["notes"].append({"at": "2026-11-28T10:00:00Z", "by": "owner", "text": body["note"]})
                said.append("note added")
            t["history"] += [{"at": "2026-11-28T10:00:00Z", "by": "owner", "what": w} for w in said]
            return 200, ticket_out(t)
    return None


def diff_route(method, path, body):
    """The diff and change routes of the mock (diff.md): None when the path is not one, else (status, body). Calls are in CALLS.
    `reset(changes=[...], change_diffs={id: {...}}, repo_diff={...}, diff_error="message")` fills them."""
    err = lambda status, code, message: (status, {"error": {"code": code, "message": message}})
    if path == "/api/changes" and method == "GET":
        return 200, CFG.get("changes", [])
    m = re.fullmatch(r"/api/changes/([^/]+)/diff", path)
    if m and method == "GET":
        CALLS.append(f"GET {path}")
        d = CFG.get("change_diffs", {}).get(m.group(1))
        return (200, d) if d else err(409, "conflict", "this change has no stored copy of the file: only an edit_file or write_file change keeps one")
    m = re.fullmatch(r"/api/changes/([^/]+)/comments", path)
    if m and method == "POST":
        # The owner's line comments on a journal change go to the conversation that made it (diff.md section 10).
        CALLS.append(f"POST {path} {json.dumps(body)}")
        if CFG.get("comment_error"):
            return err(409, "conflict", CFG["comment_error"])
        return 202, {"via": "conversation", "state": CFG.get("comment_state", "started"), "comments": len(body.get("comments", []))}
    m = re.fullmatch(r"/api/changes/([^/]+)/undo", path)
    if m and method == "POST":
        CALLS.append(f"POST {path}")
        return 200, {"status": "ok", "output": "restored", "change": {}}
    if path == "/api/diff" and method == "POST":
        CALLS.append(f"POST {path} {json.dumps(body)}")
        if CFG.get("diff_error"):
            return err(400, "invalid_input", CFG["diff_error"])
        return 200, {"project": body["project"], "from": body["from"], "to": body.get("to"), "diff": CFG["repo_diff"]}
    if path == "/api/ui/tools/open_in_editor/call" and method == "POST":
        CALLS.append(f"POST {path} {json.dumps(body)}")
        return 200, {"status": "ok", "output": "opened", "durationMs": 1}
    return None


def set_run(id, fields=None, tasks=None):
    """Change a run of the mock while the page runs: its own fields and fields of some tasks ({task id: {...}})."""
    urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{PORT}/__run", data=json.dumps({"id": id, "fields": fields or {}, "tasks": tasks or {}}).encode(), method="POST", headers={"Content-Type": "application/json"})).read()


def set_detail(child, **fields):
    """Change the detail the mock answers for a worker while the page runs (steering.md)."""
    urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{PORT}/__detail", data=json.dumps({"child": child, "fields": fields}).encode(), method="POST", headers={"Content-Type": "application/json"})).read()


def folder_refusal(path):
    """The 400 message of the daemon for a folder it would refuse (sidebar.md section 3)."""
    if not (path.startswith("/") or path.startswith("~/")):
        return "path must be absolute, or start with ~/"
    if path not in DIRS:
        return f"not a directory: {path}"
    return None


# KAGENT_TEST_STUB=1: no test daemon at all, the routes that are not mocked are answered by a small in-memory stand-in (state and settings
# only; everything else is 404). By default a test daemon runs on its own port and home, whether the owner's daemon runs or not.
STUB = {"on": False, "settings": json.loads('{"schemaVersion":1,"chatModel":"","fastModel":"","knownToolGroups":[],"fallbackModel":"","liveModel":"","liveVoice":"Kore","permissionMode":"ask","rules":[],"toolOverrides":{},"toolGroups":["system","kernel","services","files","shell","hardware","skills","change","desktop","security","trace","tasks","agent","memory","web"],"mcpToolGroups":[],"privilege":"sudo","maxIterations":40,"approvalTimeoutSec":600,"options":{"reasoningLevel":null,"maxOutputTokens":null,"temperature":null},"persona":{"name":"KAgent","address":"","language":"auto"},"startup":{"autostart":true,"greeting":{"enabled":true,"text":""}}}')}

# The stand-in's settings as they start: a section a suite changes or adds differs from this.
STUB_BASE = json.loads(json.dumps(STUB["settings"]))


def suite_settings():
    """The sections of the settings a suite set in `STUB["settings"]` (the tracker on, a market watch, a Telegram bot...): the stand-in
    answers them as they are, and with a test daemon they are laid over its `GET /api/state`, so a suite sees the same page whether the
    stand-in answers or a test daemon (a test daemon starts with every such section at its default, the tracker off)."""
    return {k: v for k, v in STUB["settings"].items() if STUB_BASE.get(k, object()) != v}


def merge(into, patch):
    for k, v in patch.items():
        if isinstance(v, dict) and isinstance(into.get(k), dict):
            merge(into[k], v)
        else:
            into[k] = v


def stub(method, path, body):
    j = lambda status, v: (status, json.dumps(v).encode(), "application/json")
    if path == "/api/state" and method == "GET":
        return j(200, {"version": "stub", "settings": STUB["settings"], "pendingApprovals": [], "running": [], "chatModelValid": True, "privHelper": "absent", "alertsOpen": 0, "voice": {"thinkMedianMs": None}})
    if path == "/api/settings" and method == "PUT":
        merge(STUB["settings"], body or {})
        return j(200, STUB["settings"])
    if path == "/api/settings" and method == "GET":
        return j(200, STUB["settings"])
    if path == "/api/skills" and method == "GET":
        return j(200, {"skills": []})
    if path == "/api/sessions" and method == "GET":
        return j(200, {"sessions": []})
    if path == "/api/models" and method == "GET":
        return j(200, {"chat": [], "fast": [], "vision": [], "live": []})
    if path == "/api/providers/templates":
        return j(200, {"templates": []})
    if path.startswith("/api/alerts") and method == "GET":
        return j(200, [])
    if path == "/api/tasks" and method == "GET":
        return j(200, {"tasks": []})
    if path == "/api/tasks/templates" and method == "GET":
        return j(200, {"templates": []})
    if path == "/api/ui/report":
        return j(200, {"ok": True})
    if path == "/api/socket-ticket" and method == "POST":
        # The page asks a ticket before it opens a socket (token-guard.md section 4.2); the stand-in's socket is faked in the page.
        return j(200, {"ticket": "0" * 64, "expiresInSecs": 30})
    # What views and settings pages read when they open: the stand-in has nothing, which is an empty answer, not a 404 (the browser logs a 404 as a console error).
    if method == "GET" and path == "/api/readiness":
        # Watching pull requests (pr-readiness.md): off with no watch, unless a check sets READINESS (runs_readiness_web.py).
        return j(200, READINESS or {"enabled": False, "ghStatus": {"state": "missing"}, "calls": {"used": 0, "cap": 120, "resetsAt": None}, "watches": []})
    if method == "GET" and path == "/api/agents":
        return j(200, {"agents": [], "invalid": []})
    if method == "GET" and path == "/api/tools":
        return j(200, {"tools": []})
    if method == "GET" and path == "/api/usage":
        return j(200, {"providers": [], "speech": []})
    if method == "GET" and path == "/api/routes":
        return j(200, {"routes": []})
    if method == "GET" and path == "/api/voice/providers":
        # The card "Speech" of Settings -> Voice reads this when the page opens (voice-providers.md section 8).
        return j(200, {"providers": [], "stt": {"provider": "", "model": "", "url": "", "missing": "No speech-to-text provider is set: pick one in Settings -> Voice (Speech)."},
                       "tts": {"provider": "", "model": "", "voice": "", "url": "", "missing": "No text-to-speech provider is set: pick one in Settings -> Voice (Speech)."}, "engine": "live", "usage": []})
    if method == "GET" and path == "/api/screen-watch":
        return j(200, None)
    if method == "GET" and path == "/api/sentinel":
        return j(200, {"honeytokens": [], "baseline": False})
    if method == "GET" and path == "/api/root":
        return j(200, ROOT_VIEW)
    if method == "GET" and path == "/api/doctor":
        return j(200, {"score": 100, "checks": []})
    if method == "GET" and path == "/api/net":
        return j(200, {"configured": False, "config": {"host": "", "user": "kagent-ro", "fingerprint": "", "flowPort": 2055, "honeypotIp": "", "trapUser": "", "https": True}, "router": {"ok": False}})
    if method == "GET" and path == "/api/system":
        return j(200, {"hostname": "stub", "distro": "Linux", "kernel": "0", "arch": "x86_64", "user": "me", "uptimeHours": 1, "loadAvg": ["0", "0", "0"], "cpu": {"model": "stub", "logicalCores": 1},
                       "memoryMiB": {"total": 1, "available": 1, "swapTotal": 0, "swapFree": 0}, "temperatures": [], "battery": None})
    if method == "GET" and path == "/api/local-models":
        return j(200, {"ollama": {"reachable": False, "version": None, "baseUrl": "http://127.0.0.1:11434"}, "gpu": None, "ramTotalMb": 0, "installed": [], "recommended": [], "pulls": []})
    if method == "GET" and path == "/api/local-models/hub/token":
        return j(200, {"set": False})
    return j(404, {"error": {"code": "not_found", "message": f"{path} (stub)"}})


def routes_route(method, path, body):
    """The routes, credentials and usage-report routes of the mock (routes.md, usage.md section 13): None when the path is not one.
    `reset(routes={name: {"job", "entries"}}, route_states={"<model>|<credential>": {"state", "why", "until"}}, credentials={provider: [{"name", "hasKey"}]},
    report=[rows of GET /api/usage/report], report_delay=seconds, report_fail_first=n answers that fail, report_error="message", credential_refusal="message")` fill them; the page's changes are in CALLS."""
    err = lambda status, code, message: (status, {"error": {"code": code, "message": message}})
    routes = CFG.setdefault("routes", {})
    if path == "/api/routes" and method == "GET":
        out = []
        for name, r in routes.items():
            entries = []
            for e in r["entries"]:
                st = CFG.get("route_states", {}).get(f"{e['model']}|{e.get('credential') or ''}", {})
                provider, mid = e["model"].split("::", 1)
                entries.append({"model": e["model"], "credential": e.get("credential"), "providerName": provider.capitalize(), "modelName": mid.replace("models/", ""),
                                "state": st.get("state", "ready"), "why": st.get("why", ""), "until": st.get("until")})
            out.append({"name": name, "ref": f"route::{name}", "job": r["job"], "entries": entries})
        return 200, {"routes": out}
    m = re.fullmatch(r"/api/providers/([^/]+)/credentials(?:/([^/]+))?", path)
    if m:
        creds = CFG.setdefault("credentials", {}).setdefault(m.group(1), [])
        if method == "POST":
            CALLS.append(f"POST {path} <name {body.get('name')}>")
            if CFG.get("credential_refusal"):
                return err(400, "invalid_input", CFG["credential_refusal"])
            if any(c["name"] == body.get("name") for c in creds):
                return err(400, "invalid_input", "that name is held")
            creds.append({"name": body["name"], "hasKey": bool(body.get("apiKey"))})
            CFG.setdefault("seen_keys", []).append(body.get("apiKey"))
            return 200, {"credentials": creds}
        if method == "DELETE" and m.group(2):
            CALLS.append(f"DELETE {path}")
            used = [n for n, r in routes.items() if any(e.get("credential") == urllib.parse.unquote(m.group(2)) and e["model"].startswith(m.group(1) + "::") for e in r["entries"])]
            if used:
                return err(409, "conflict", f"{m.group(2)} is used by the routes {', '.join(used)}: take it out of them first")
            creds[:] = [c for c in creds if c["name"] != urllib.parse.unquote(m.group(2))]
            return 200, {"credentials": creds}
        return 200, {"credentials": creds}
    if path.split("?")[0] == "/api/usage/spend" and method == "GET":
        # Nothing was spent (spend.md): the card of Settings -> Usage.
        return 200, {"currency": "EUR", "caps": {"askPerRequest": "", "perConversationPerDay": "", "perDay": ""}, "today": 0, "days": [], "conversations": []}
    if path == "/api/usage/report" and method == "GET":
        q = urllib.parse.parse_qs(urllib.parse.urlparse(PATHQ["v"]).query)
        lo, hi = q.get("from", [""])[0], q.get("to", [""])[0]
        CALLS.append(f"GET /api/usage/report {lo} {hi}")
        time.sleep(CFG.get("report_delay", 0))
        if CFG.get("report_fail_first", 0) > 0:
            CFG["report_fail_first"] -= 1
            return err(500, "internal", "the usage counters are busy")
        if CFG.get("report_error"):
            return err(500, "internal", CFG["report_error"])
        return 200, {"from": lo, "to": hi, "rows": [r for r in CFG.get("report", []) if lo <= r["day"] <= hi]}
    return None


def routes_listed():
    """The `routes` of GET /api/models."""
    return [{"ref": f"route::{n}", "name": n, "job": r["job"], "entries": [{"model": e["model"], "credential": e.get("credential")} for e in r["entries"]]} for n, r in CFG.setdefault("routes", {}).items()]


def routing_put(body):
    """A `PUT /api/settings {"routing": ...}`: the routes of the mock change (a null removes one)."""
    routes = CFG.setdefault("routes", {})
    for name, r in (body.get("routing") or {}).get("routes", {}).items():
        if r is None:
            routes.pop(name, None)
        else:
            routes[name] = r


PATHQ = {"v": ""}


def port_busy(port):
    import socket
    with socket.socket() as c:
        c.settimeout(0.5)
        return c.connect_ex(("127.0.0.1", port)) == 0


def use_stub():
    """Whether the stand-in answers instead of a test daemon (KAGENT_TEST_STUB=1)."""
    return os.environ.get("KAGENT_TEST_STUB") == "1"


def start_daemon(home, log_name="daemon.log"):
    """A test daemon on DAEMON_PORT under `home` (guarded: never 7878, never a home outside a temporary folder); None with the stand-in."""
    env = daemon_lib.test_env(home, DAEMON_PORT)
    STUB["on"] = use_stub()
    if STUB["on"]:
        print("NOTE: KAGENT_TEST_STUB=1: the daemon routes the mock does not answer come from a stand-in", file=sys.stderr)
        return None
    if port_busy(DAEMON_PORT):
        raise daemon_lib.Refused(f"port {DAEMON_PORT} is taken: set KAGENT_TEST_DAEMON_PORT to a free one")
    return subprocess.Popen([f"{ROOT}/target/debug/kagentd", "serve"], env=env, stdout=subprocess.DEVNULL, stderr=open(f"{home}/{log_name}", "wb"))


def daemon(method, path, body=None):
    if STUB["on"]:
        return stub(method, path, body)
    req = urllib.request.Request(DAEMON + path, method=method, data=json.dumps(body).encode() if body is not None else None,
                                 headers={"Authorization": f"Bearer {TOKEN['v']}", "Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(req, timeout=10) as r:
            return r.status, r.read(), r.headers.get("Content-Type", "application/json")
    except urllib.error.HTTPError as e:
        return e.code, e.read(), e.headers.get("Content-Type", "application/json")


def png_size(data):
    """(width, height) of a PNG, from its IHDR."""
    import struct
    return struct.unpack(">II", data[16:24]) if data[:8] == b"\x89PNG\r\n\x1a\n" else (1, 1)


def image_upload(sid, ctype, raw):
    """The answer of `POST /api/sessions/:id/images` for a multipart body with the field `file`: the ImageRef, as the daemon makes it."""
    boundary = re.search(r"boundary=(.+)", ctype).group(1).strip('"').encode()
    for part in raw.split(b"--" + boundary):
        head, _, data = part.partition(b"\r\n\r\n")
        if b'name="file"' in head:
            data = data.rsplit(b"\r\n", 1)[0]
            w, h = png_size(data)
            iid = f"im{len(UPLOADS)}"
            UPLOADS.append([sid, len(data)])
            IMAGES.setdefault(sid, {})[iid] = (data, w, h)
            return 200, json.dumps({"id": iid, "mime": "image/png", "width": w, "height": h, "bytes": len(data)}).encode(), "application/json"
    return 400, json.dumps({"error": {"code": "invalid_input", "message": "no file"}}).encode(), "application/json"


DOCS = []  # PDFs uploaded as artifacts: [session, name, size], in order (the PDF on a message, ocr.md section 12.8)


def document_upload(sid, ctype, raw):
    """The answer of `POST /api/sessions/:id/artifacts` for a PDF in the multipart field `file`: the artifact, as the daemon makes it."""
    boundary = re.search(r"boundary=(.+)", ctype).group(1).strip('"').encode()
    for part in raw.split(b"--" + boundary):
        head, _, data = part.partition(b"\r\n\r\n")
        if b'name="file"' in head:
            data = data.rsplit(b"\r\n", 1)[0]
            name = re.search(rb'filename="([^"]*)"', head).group(1).decode()
            DOCS.append([sid, name, len(data)])
            aid = f"doc{len(DOCS)}"
            return 200, json.dumps({"id": aid, "kind": "document", "mime": "application/pdf", "bytes": len(data), "madeBy": {"provider": "", "model": ""}, "at": "2026-12-05T09:00:00Z", "name": name}).encode(), "application/json"
    return 400, json.dumps({"error": {"code": "invalid_input", "message": "no file"}}).encode(), "application/json"


def uploads():
    return json.loads(urllib.request.urlopen(f"http://127.0.0.1:{PORT}/__uploads").read())["uploads"]


class Quiet(ThreadingHTTPServer):
    def handle_error(self, request, client_address):
        pass  # a reset connection of a page that went away


class Mock(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def send(self, status, body, ctype="application/json", held=False):
        body = body if isinstance(body, bytes) else json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        if held:
            self.send_header("Cache-Control", "no-store")
        self.end_headers()
        if held:
            self.wfile.flush()
            HOLD["arrived"].set()
            HOLD["go"].wait(30)
        try:
            self.wfile.write(body)
        except (BrokenPipeError, ConnectionResetError):
            pass  # the page navigated away

    def handle_any(self, method):
        path = self.path.split("?")[0]
        QUERY["v"] = self.path.partition("?")[2]
        n = int(self.headers.get("Content-Length", 0) or 0)
        raw = self.rfile.read(n) if n else b""
        ctype = self.headers.get("Content-Type", "")
        body = json.loads(raw) if raw and not ctype.startswith("multipart/") else None
        PATHQ["v"] = self.path
        if path == "/__cfg":
            reset(**(body or {}))
            return self.send(200, {"ok": True})
        if path == "/__seenkeys":
            return self.send(200, {"keys": CFG.get("seen_keys", [])})
        if path == "/__calls":
            return self.send(200, {"calls": CALLS})
        if path == "/__output":
            # A task changes while the page runs: its output and/or its status (S43).
            for ts in TASKS.values():
                for t in ts:
                    if t["id"] == body["id"]:
                        t.update({k: v for k, v in body.items() if k in ("status", "exitCode", "seconds")})
            if "text" in body:
                OUTPUT[body["id"]] = body["text"]
            return self.send(200, {"ok": True})
        if path == "/__detail":
            CFG.setdefault("details", {}).setdefault(body["child"], {}).update(body["fields"])
            return self.send(200, {"ok": True})
        if path == "/__usage":
            # The limits change while the page runs (usage.md): the view of GET /api/usage the mock answers.
            CFG["usage"] = body
            return self.send(200, {"ok": True})
        if path == "/api/usage" and method == "GET":
            return self.send(200, CFG.get("usage") or {"providers": []})
        if path == "/api/usage/refresh" and method == "POST":
            # The owner's Refresh of a quota endpoint (usage.md section 15.6): `usage_refresh_wait` seconds says "too soon".
            CALLS.append(f"POST /api/usage/refresh {(body or {}).get('provider')}")
            wait = CFG.get("usage_refresh_wait")
            return self.send(200, {"asked": False, "waitSeconds": wait} if wait else {"asked": True})
        if path == "/api/ticket/redeem" and method == "POST":
            # The window's one-time ticket (shell.md section 10.4): any ticket gives the suites' token, one that starts with
            # "used" is refused as the daemon refuses a used or expired one.
            if str((body or {}).get("ticket", "")).startswith("used"):
                return self.send(401, {"error": {"code": "ticket_refused", "message": "This window's ticket is used or expired. Open KAgent again from the tray."}})
            return self.send(200, {"token": "abc123"})
        for extra in ROUTES:
            out = extra(method, path, body)
            if out:
                # A route may name its own content type as a third element (a file: bytes).
                return self.send(out[0], out[1], out[2] if len(out) > 2 else "application/json")
        # The root helper's routes never reach the test daemon (api.md section 29): the mock answers them.
        if path == "/api/root" and method == "GET":
            return self.send(200, ROOT_VIEW)
        if path == "/api/package/stop" and method == "POST":
            CALLS.append("POST /api/package/stop")
            return self.send(200, {"ok": True, "message": "stop requested: it stops only while nothing is being installed"})
        if path == "/api/ocr" and method == "GET":
            # The OCR card of the Local models page (ocr.md section 10.4): by default nothing is installed, Tesseract is not either.
            return self.send(200, {"engine": "auto", "images": "picture", "canRead": False,
                                   "ocria": {"state": "notInstalled", "installed": False, "step": None, "progress": None, "error": None, "sizeMb": None, "licence": None, "licenceSummary": "OCRia-nano-1 has its own licence.", "licenceUrl": "https://huggingface.co/llamaindex/OCRia-nano-1", "name": "ocria-nano"},
                                   "tesseract": {"installed": False, "version": None, "slv": False, "slvInSystem": False, "tessdata": {"state": "notInstalled", "progress": None, "error": None, "installed": False, "sizeMb": 21}}})
        if path == "/__settingputs":
            return self.send(200, {"puts": SETTING_PUTS})
        if path == "/api/settings" and method == "PUT" and any(k in (body or {}) for k in ("chatModel", "fallbackModel", "fastModel", "visionModel", "imageModel", "usage", "routing")):
            SETTING_PUTS.append(json.dumps(body))
            if "routing" in (body or {}):
                routing_put(body)
                # The mock's routes name models and keys the test daemon does not have, so the daemon refuses them (400) and the page keeps
                # the old order: the answer is the daemon's settings with the routes as the mock holds them.
                status, data, _ = daemon("GET", "/api/state")
                settings = json.loads(data)["settings"]
                settings["routing"] = {"routes": CFG.get("routes", {})}
                return self.send(200, settings)
        if path == "/__uploads":
            return self.send(200, {"uploads": UPLOADS})
        if path == "/__reads":
            return self.send(200, {"reads": READS})
        if path == "/__opened":
            return self.send(200, {"opened": OPENED})
        if path == "/__watch":
            # The watch changes while the page runs (a look was made, the screen got locked): merged into the one the mock reports.
            WATCH["watch"] = dict(WATCH["watch"] or {}, **body) if body else None
            return self.send(200, {"ok": True})
        if path == "/api/screen-watch" and method == "GET":
            return self.send(200, WATCH.get("watch"))
        if path == "/api/screen-watch" and method == "DELETE":
            CALLS.append("DELETE /api/screen-watch")
            ended, WATCH["watch"] = WATCH.get("watch"), None
            return self.send(200, dict(ended, state="stopped")) if ended else self.send(404, {"error": {"code": "not_found", "message": "no screen watch is running"}})
        if path == "/api/screen-watch/model" and method == "GET":
            return self.send(200, WATCH["model"])
        if path.startswith("/api/skills") and "skills" in CFG:
            # The skills of the Skills page (skills.md section 13): `reset(skills=[SkillView])`; Make general clears a project.
            parts = [urllib.parse.unquote(p) for p in path.split("/")[3:]]
            found = next((x for x in CFG["skills"] if parts and x["name"] == parts[0]), None)
            if not parts and method == "GET":
                return self.send(200, {"skills": [{k: v for k, v in x.items() if k != "body"} for x in CFG["skills"]]})
            if len(parts) == 1 and method == "GET":
                return self.send(200, found) if found else self.send(404, {"error": {"code": "not_found", "message": "unknown skill"}})
            if len(parts) == 2 and parts[1] == "project" and method == "DELETE":
                CALLS.append(f"DELETE /api/skills/{parts[0]}/project")
                if not found:
                    return self.send(404, {"error": {"code": "not_found", "message": "unknown skill"}})
                found.pop("project", None)
                return self.send(200, {"skill": found})
        if path == "/api/project-rules/view" and method == "GET":
            # The page of a project's provider rule (routes.md section 12.8): `reset(rule_views={folder: view})`.
            folder = urllib.parse.parse_qs(QUERY["v"]).get("folder", [""])[0]
            v = CFG.get("rule_views", {}).get(folder)
            return self.send(200, v) if v else self.send(400, {"error": {"code": "invalid_input", "message": f"no view of {folder}"}})
        if path == "/api/settings" and method == "PUT" and "projectRules" in (body or {}):
            CALLS.append(f"PUT /api/settings {json.dumps(body)}")
            for folder, rule in body["projectRules"].get("rules", {}).items():
                if folder in CFG.get("rule_views", {}):
                    CFG["rule_views"][folder]["rule"] = rule
            # The mock's folders do not exist on this machine (the test daemon would refuse them): the answer is the settings with the rule.
            status, data, _ = daemon("GET", "/api/state")
            settings = json.loads(data)["settings"]
            settings["projectRules"] = {"rules": {f: r for f, r in body["projectRules"].get("rules", {}).items() if r is not None}}
            return self.send(200, settings)
        if path == "/api/settings" and method == "PUT" and "screenWatch" in (body or {}):
            CALLS.append(f"PUT /api/settings {json.dumps(body)}")
        if path == "/__hold":
            HOLD["arrived"].clear()
            HOLD["go"].clear()
            HOLD["path"] = body["path"]
            return self.send(200, {"ok": True})
        if path == "/__held":
            return self.send(200, {"held": HOLD["arrived"].wait(15)})
        if path == "/__release":
            HOLD["go"].set()
            return self.send(200, {"ok": True})
        if path == "/__local":
            # The mock's view changes while the page runs (a download makes progress): merged into the view.
            LOCAL.update(body)
            return self.send(200, {"ok": True})
        if LOCAL and path.startswith("/api/local-models"):
            held = method == "GET" and path == HOLD["path"]
            if held:
                HOLD["path"] = None
            out = local_models(method, path, body)
            if out:
                return self.send(out[0], out[1], "application/json", held)
        if READINESS is not None and method == "GET" and path == "/api/readiness":
            # A check set the watches (runs_readiness_web.py): the mock answers them, not the test daemon (whose setting is off).
            return self.send(200, READINESS)
        if LOCAL and path == "/api/settings" and method == "PUT":
            local_settings(body)
        if path.startswith(("/api/changes", "/api/diff", "/api/ui/tools/open_in_editor")):
            out = diff_route(method, path, body)
            if out:
                return self.send(out[0], out[1], "application/json")
        if path.startswith(("/api/workflows", "/api/runs")) or (RUNS and path.endswith("/subagents")):
            out = runs_route(method, path, body)
            if out:
                return self.send(out[0], out[1], "application/json")
        if path == "/__run":
            # A run changes while the page runs (a task moved on): merged into it, then the page is told `runUpdated`.
            r = RUNS[body["id"]]
            for k, v in body.get("fields", {}).items():
                r[k] = v
            for tid, fields in body.get("tasks", {}).items():
                next(t for t in r["tasks"] if t["id"] == tid).update(fields)
            return self.send(200, {"ok": True})
        if path.startswith(("/api/health", "/api/ui/tools/health/")):
            out = health_route(method, path, body)
            if out:
                return self.send(out[0], out[1], "application/json")
        if path.startswith("/api/disk/cleanup"):
            out = cleanup_route(method, path, body)
            if out:
                return self.send(out[0], out[1], "application/json")
        if path.startswith(("/api/disk", "/api/footprint")):
            out = disk_route(method, path, body)
            if out:
                return self.send(out[0], out[1], "application/json")
        if path.startswith("/api/review"):
            out = review_route(method, path, body)
            if out:
                return self.send(out[0], out[1], "application/json")
        if path.startswith("/api/tickets"):
            out = tickets_route(method, path, body)
            if out:
                return self.send(out[0], out[1], "application/json")
        if path == "/api/state":
            status, data, _ = daemon("GET", "/api/state")
            state = json.loads(data)
            if not STUB["on"]:
                state["settings"].update(suite_settings())
            state["chatModelValid"] = CFG["valid"]
            state["settings"]["chatModel"] = CFG["default"]
            state["settings"]["liveModel"] = "gemini::live"
            state["settings"]["visionModel"] = CFG.get("vision", "")
            state["settings"]["imageModel"] = CFG.get("image", "")
            state["running"] = CFG.get("running", [])
            state["pendingApprovals"] = APPROVALS
            state["alertsOpen"] = CFG.get("alerts", 0)
            # The real daemon says where it is and whether the root helper is installed; a suite may pretend otherwise.
            state["privHelper"] = CFG.get("priv", state.get("privHelper"))
            state["daemonPath"] = CFG.get("daemon_path", state.get("daemonPath"))
            return self.send(200, state)
        # The children the window reads when a session opens (agents.md section 6): the
        # tests feed them by events, so the list is empty here.
        mt = re.fullmatch(r"/api/sessions/([^/]+)/subagents", path)
        if mt and method == "GET":
            return self.send(200, {"children": []})
        mt = re.fullmatch(r"/api/sessions/([^/]+)/(background|todo|plan)", path)
        if mt and mt.group(1) in SESSIONS:
            m = SESSIONS[mt.group(1)]
            if mt.group(2) == "background" and method == "GET":
                return self.send(200, {"tasks": TASKS.get(m["id"], [])})
            if mt.group(2) == "todo" and method == "PUT":
                CALLS.append(f"PUT {path} {json.dumps(body)}")
                m["todo"] = body["items"]
                return self.send(200, {"items": m["todo"]})
            if mt.group(2) == "plan" and method == "POST":
                CALLS.append(f"POST {path} {json.dumps(body)}")
                m["planning"] = bool(body["active"])
                return self.send(200, {"planning": m["planning"]})
        # The task file of a conversation (agent-loop.md E.5): none, unless a suite's own route says otherwise (ROUTES come first).
        if method == "GET" and re.fullmatch(r"/api/sessions/[^/]+/task", path):
            return self.send(200, {"text": "", "goal": "", "updatedAt": None})
        mb = re.fullmatch(r"/api/background/([^/]+)/(output|stop)", path)
        if mb:
            found = next((t for ts in TASKS.values() for t in ts if t["id"] == mb.group(1)), None)
            if not found:
                return self.send(404, {"error": {"code": "not_found", "message": f"no background task '{mb.group(1)}'"}})
            if mb.group(2) == "stop" and method == "POST":
                CALLS.append(f"POST {path}")
                if found["status"] != "running":
                    return self.send(409, {"error": {"code": "conflict", "message": f"the task already ended ({found['status']})"}})
                found["status"] = "killed"
                return self.send(200, found)
            if mb.group(2) == "output" and method == "GET":
                tail = int(re.search(r"tail=(\d+)", self.path).group(1)) if "tail=" in self.path else 4000
                READS.append([found["id"], tail])
                return self.send(200, {"task": found, "output": OUTPUT.get(found["id"], "")[-tail:]})
        mi = re.fullmatch(r"/api/sessions/([^/]+)/images(?:/([^/]+))?", path)
        if mi and mi.group(1) in SESSIONS:
            if method == "POST" and not mi.group(2):
                return self.send(*image_upload(mi.group(1), ctype, raw))
            if method == "GET" and mi.group(2) in IMAGES.get(mi.group(1), {}):
                return self.send(200, IMAGES[mi.group(1)][mi.group(2)][0], "image/png")
        ma = re.fullmatch(r"/api/sessions/([^/]+)/artifacts", path)
        if ma and method == "POST" and ma.group(1) in SESSIONS:
            return self.send(*document_upload(ma.group(1), ctype, raw))
        mp = re.fullmatch(r"/api/sessions/([^/]+)/messages", path)
        if mp and method == "POST" and mp.group(1) in SESSIONS:
            CALLS.append(f"POST {path} {json.dumps(body)}")
            if CFG.get("refuse"):
                return self.send(409, {"error": {"code": "refused", "message": CFG["refuse"]}})
            return self.send(200, {"status": "started", "turnId": "t1"})
        mt = re.fullmatch(r"/api/agents/([^/]+)/message", path)
        if mt and method == "POST":
            # The owner's message to a worker (steering.md section 3); `reset(tell_error=(status, message))` makes it refuse.
            CALLS.append(f"POST {path} {json.dumps(body)}")
            if CFG.get("tell_error"):
                status, message = CFG["tell_error"]
                return self.send(status, {"error": {"code": "conflict", "message": message}})
            return self.send(202, {"id": f"st_{len([c for c in CALLS if '/message' in c])}", "state": "queued"})
        md = re.fullmatch(r"/api/sessions/([^/]+)/subagents/([^/]+)", path)
        if md and method == "GET":
            # What the worker pane draws (steering.md section 2): `reset(details={child id: {...}})`; the calls are in CALLS.
            CALLS.append(f"GET {path}")
            d = (CFG.get("details") or {}).get(md.group(2))
            m = SESSIONS.get(md.group(2))
            if not d and m and m.get("origin") == "subagent" and m.get("parent") == md.group(1):
                # A worker the test did not describe: its job and nothing else.
                d = {"child": {"id": m["id"], "title": m["title"], "profile": "general", "status": "running"}, "job": m["title"], "todo": [], "transcript": []}
            return self.send(200, d) if d else self.send(404, {"error": {"code": "not_found", "message": f"no subagent '{md.group(2)}' belongs to session {md.group(1)}"}})
        ms = re.fullmatch(r"/api/sessions/([^/]+)/subagents/([^/]+)/stop", path)
        if ms and method == "POST":
            CALLS.append(f"POST {path}")
            return self.send(200, {"status": "cancelled"})
        out = routes_route(method, path, body)
        if out:
            return self.send(out[0], out[1], "application/json")
        if path == "/api/models":
            return self.send(200, {"chat": CFG["models"], "fast": CFG["models"], "vision": [], "live": [], "routes": routes_listed()})
        if path == "/api/providers":
            def row(m, enabled=True):
                return {"id": m["id"], "name": m["id"], "enabled": enabled, "roles": ["chat"], "smart": True, "config": {}, "inherited": m["config"], "effective": m["config"]}
            gone = dict(model("anthropic", "Anthropic", "gone-model"))
            providers = []
            for pid, pname in (("anthropic", "Anthropic"), ("gemini", "Google Gemini"), *CFG.get("extraProviders", ())):
                base = "http://127.0.0.1:11434/v1" if pid in CFG.get("localProviders", ()) else CFG.get("baseUrls", {}).get(pid, "https://x.example/v1")
                rows = [row(m) for m in CFG["models"] if m["providerId"] == pid] + ([row(gone, False)] if pid == "anthropic" else [])
                providers.append({"id": pid, "name": pname, "templateId": pid, "enabled": True, "api": {"type": "openai-chat-completions", "baseUrl": base, "headers": {}},
                                  "apiKeyMasked": "sk-...abcd", "hasKey": True, "credentials": CFG.get("credentials", {}).get(pid, []), "models": rows, "modelsFetchedAt": None, "lastError": "",
                                  "local": pid in CFG.get("localProviders", ()),
                                  "tightestLimit": next((u.get("tightest") for u in (CFG.get("usage") or {}).get("providers", []) if u["id"] == pid), None)})
            return self.send(200, {"providers": providers})
        if path == "/api/projects" and method == "GET":
            added = CFG.get("added")
            return self.send(200, {"roots": ["/home/me/code"], "projects": PROJECTS, "available": [p for p in PROJECTS if not any(a["path"] == p["path"] for a in added or [])], **({"added": added} if added is not None else {})})
        mh = re.fullmatch(r"/api/projects/([^/]+)", path)
        if mh and method == "PATCH":
            # The registry's hide route (sidebar.md section 12.1): `reset(added=[...])` holds the entries.
            CALLS.append(f"PATCH {path} {json.dumps(body)}")
            name = urllib.parse.unquote(mh.group(1))
            entry = next((p for p in CFG.get("added") or [] if p["name"].lower() == name.lower()), None)
            if not entry:
                return self.send(404, {"error": {"code": "not_found", "message": f"no project called {name}"}})
            entry["hidden"] = bool((body or {}).get("hidden"))
            return self.send(200, entry)
        if path == "/api/sessions" and method == "GET":
            return self.send(200, {"sessions": list(SESSIONS.values())})
        mctx = re.fullmatch(r"/api/sessions/([^/]+)/context", path)
        if mctx and method == "GET":
            # What the last request of a conversation carried (context.md section 2): none was made yet.
            return self.send(200, {"sessionId": mctx.group(1), "model": "", "window": 0, "compactAt": 0, "used": 0, "measured": False, "parts": [], "tools": 0, "messages": 0,
                                   "last": None, "total": {"requests": 0, "input": 0, "cached": 0, "written": 0, "output": 0, "reasoning": 0, "costUsd": None}, "at": "2026-12-15T17:00:00Z"})
        if path == "/api/sessions" and method == "POST":
            CALLS.append(f"POST {path} {json.dumps(body)}")
            extra = {k: v for k, v in (body or {}).items() if k in ("model", "reasoningLevel")}
            if (body or {}).get("project"):
                refusal = folder_refusal(body["project"])
                if refusal:
                    return self.send(400, {"error": {"code": "invalid_input", "message": refusal}})
                extra["project"] = body["project"]
            nxt = max(int(k[1:]) for k in SESSIONS if k[1:].isdigit()) + 1 if SESSIONS else 1
            m = meta(f"s{nxt}", {**extra, "title": (body or {}).get("title", "")})
            m["updatedAt"] = m["createdAt"] = CFG.get("now", m["createdAt"])
            SESSIONS[m["id"]] = m
            return self.send(201, m)
        mm = re.fullmatch(r"/api/sessions/([^/]+)(/model|/project|/pin|/images-notice|/title|/archive|/recording)?", path)
        if mm and mm.group(1) in SESSIONS:
            m = SESSIONS[mm.group(1)]
            if method == "DELETE" and not mm.group(2):
                CALLS.append(f"DELETE {path}")
                # The daemon refuses a running conversation (shell.md section 5); `reset(deny_delete=[ids])` makes the mock refuse the others too.
                if m["id"] in CFG.get("running", []) or m["id"] in CFG.get("deny_delete", []):
                    return self.send(409, {"error": {"code": "conflict", "message": "the conversation is running: stop it first"}})
                del SESSIONS[m["id"]]
                return self.send(204, b"", "application/json")
            if mm.group(2) == "/title" and method == "PUT":
                CALLS.append(f"PUT {path} {json.dumps(body)}")
                title = " ".join(str((body or {}).get("title", "")).split())
                if not 1 <= len(title) <= 120:
                    return self.send(400, {"error": {"code": "invalid_input", "message": "the title is empty" if not title else "the title is too long"}})
                m["title"], m["renamed"] = title, True
                return self.send(200, m)
            if mm.group(2) == "/archive" and method == "PUT":
                CALLS.append(f"PUT {path} {json.dumps(body)}")
                if body.get("archived") and m["id"] in CFG.get("running", []):
                    return self.send(409, {"error": {"code": "conflict", "message": "the conversation is running: stop it first"}})
                m["archived"] = bool(body["archived"])
                return self.send(200, m)
            if mm.group(2) == "/project" and method == "PUT":
                CALLS.append(f"PUT {path} {json.dumps(body)}")
                value = (body or {}).get("path")
                if value:
                    refusal = folder_refusal(value)
                    if refusal:
                        return self.send(400, {"error": {"code": "invalid_input", "message": refusal}})
                m["project"] = value or None
                return self.send(200, m)
            if mm.group(2) == "/images-notice" and method == "PUT":
                CALLS.append(f"PUT {path}")
                m["imagesNoticeShown"] = True
                return self.send(200, m)
            if mm.group(2) == "/recording" and method == "PUT":
                CALLS.append(f"PUT {path} {json.dumps(body)}")
                m["recordForTests"] = bool(body["on"])
                m["_recorded"] = True
                return self.send(200, {k: v for k, v in m.items() if not k.startswith("_")})
            if mm.group(2) == "/recording" and method == "GET":
                CALLS.append(f"GET {self.path}")
                if not m.get("_recorded"):
                    return self.send(404, {"error": {"code": "not_found", "message": "nothing was recorded in this conversation: switch on \"Record for tests\" first"}})
                return self.send(200, {"format": "kagent-recording", "version": 1, "title": m.get("title", ""), "origin": "chat", "turns": [], "tools": [], "steps": []})
            if mm.group(2) == "/pin" and method == "PUT":
                CALLS.append(f"PUT {path} {json.dumps(body)}")
                m["pinned"] = bool(body["pinned"])
                return self.send(200, m)
            if mm.group(2) == "/model" and method == "PUT":
                CALLS.append(f"PUT {path} {json.dumps(body)}")
                for key in ("model", "reasoningLevel"):
                    if key in body:
                        m[key] = body[key] or None
                if "model" in body and "reasoningLevel" not in body:
                    levels = next((x["config"]["reasoningLevels"] for x in MODELS if x["ref"] == m["model"]), [])
                    if m["reasoningLevel"] not in levels:
                        m["reasoningLevel"] = None
                return self.send(200, m)
            if method == "GET":
                OPENED.append(m["id"])
                return self.send(200, {"meta": m, "messages": MESSAGES.get(m["id"], [])})
        if path.startswith("/api/"):
            status, data, ctype = daemon(method, path, body)
            return self.send(status, data, ctype)
        if path in ("/ws", "/live"):
            return self.send(404, b"no")
        file = DIST + path
        if not os.path.isfile(file):
            file = DIST + "/index.html"
        types = {".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".woff2": "font/woff2", ".html": "text/html"}
        return self.send(200, open(file, "rb").read(), types.get(os.path.splitext(file)[1], "application/octet-stream"))

    do_GET = lambda self: self.handle_any("GET")
    do_POST = lambda self: self.handle_any("POST")
    do_PUT = lambda self: self.handle_any("PUT")
    do_DELETE = lambda self: self.handle_any("DELETE")
    do_PATCH = lambda self: self.handle_any("PATCH")


class Page:
    def __init__(self, ws):
        self.ws, self.n, self.waiting, self.errors = ws, 0, {}, []

    async def reader(self):
        async for raw in self.ws:
            m = json.loads(raw)
            if "id" in m and m["id"] in self.waiting:
                self.waiting.pop(m["id"]).set_result(m)
            elif m.get("method") == "Runtime.exceptionThrown":
                self.errors.append(m["params"]["exceptionDetails"].get("text", "") + str(m["params"]["exceptionDetails"].get("exception", {}).get("description", "")))
            elif m.get("method") == "Log.entryAdded" and m["params"]["entry"]["level"] == "error":
                e = m["params"]["entry"]
                if "WebSocket" not in e["text"] and "/ws" not in e.get("url", "") and "/live" not in e.get("url", ""):
                    self.errors.append(e["text"] + " " + e.get("url", ""))

    async def send(self, method, **params):
        self.n += 1
        fut = asyncio.get_event_loop().create_future()
        self.waiting[self.n] = fut
        await self.ws.send(json.dumps({"id": self.n, "method": method, "params": params}))
        m = await asyncio.wait_for(fut, 20)
        if "error" in m:
            raise RuntimeError(f"{method}: {m['error']}")
        return m.get("result", {})

    async def js(self, expr):
        r = await self.send("Runtime.evaluate", expression=expr, returnByValue=True, awaitPromise=True)
        if "exceptionDetails" in r:
            raise RuntimeError(str(r["exceptionDetails"]))
        return r["result"].get("value")

    async def until(self, expr, what, seconds=10):
        end = time.time() + seconds
        while time.time() < end:
            if await self.js(expr):
                return
            await asyncio.sleep(0.1)
        body = await self.js("document.body.innerText.slice(0, 500) + ' | ' + location.href")
        await self.shot("timeout")
        raise RuntimeError(f"timeout: {what}: {body!r}; errors: {self.errors[:4]}")

    async def shot(self, name):
        r = await self.send("Page.captureScreenshot", format="png")
        open(f"{SHOTS}/{name}.png", "wb").write(base64.b64decode(r["data"]))

    async def key(self, key, code, vk, mods=0, text=None):
        base = dict(key=key, code=code, windowsVirtualKeyCode=vk, nativeVirtualKeyCode=vk, modifiers=mods)
        await self.send("Input.dispatchKeyEvent", type="keyDown", **base, **({"text": text} if text else {}))
        await self.send("Input.dispatchKeyEvent", type="keyUp", **base)
        await asyncio.sleep(0.12)

    async def click_when(self, sel, what, seconds=10, enabled=True, drawn=True):
        """Wait until the element `sel` itself exists, is drawn (`drawn`) and not disabled (`enabled`), then click it. A wait on a container
        is not enough: its child may render a moment later, and under load the click then found null (markets suite, 2026-12-23).
        `drawn=False` is for an element that is in the page but not shown (the run list while a run's page is open): only its existence is awaited."""
        q = json.dumps(sel)
        gate = "!e.disabled && " if enabled else ""
        shown = " && e.getClientRects().length > 0" if drawn else ""
        await self.until(f"(() => {{ const e = document.querySelector({q}); return !!e && {gate}true{shown}; }})()", what, seconds)
        await self.js(f"document.querySelector({q}).click()")

    async def click_text_when(self, scope_sel, tag, text, what, seconds=10, enabled=True):
        """The same for the first `tag` element inside any `scope_sel` (a CSS selector, "" for the whole page) whose text is exactly `text`."""
        sel = f"{scope_sel} {tag}" if scope_sel else tag
        find = f"[...document.querySelectorAll({json.dumps(sel)})].find(b => b.textContent === {json.dumps(text)})"
        gate = "&& !e.disabled " if enabled else ""
        await self.until(f"(() => {{ const e = {find}; return !!e {gate}&& e.getClientRects().length > 0; }})()", what, seconds)
        await self.js(f"{find}.click()")

    async def click(self, sel):
        """Wait for the element, click it, and let the page settle (the old contract: the shell suite opens a menu again at once after Back
        closed one, and Back then found no menu to close)."""
        await self.click_when(sel, sel)
        await asyncio.sleep(0.15)

    async def ctrl_m(self):
        await self.key("m", "KeyM", 77, 2)

    async def mouse(self, kind, x, y):
        await self.send("Input.dispatchMouseEvent", type=kind, x=x, y=y, button="left", clickCount=1)

    async def center(self, sel):
        r = await self.js(f"(() => {{ const r = document.querySelector({json.dumps(sel)}).getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; }})()")
        return r


async def dd_open(page, trigger_sel):
    """Open the list of a Dropdown (the themed select of the settings screen) with a real click on its trigger."""
    # The page may still be moving when this is called (a save just re-rendered the card, a toast came in): a click at
    # coordinates read a moment ago then misses the trigger. So: wait until the trigger stands still, click, and when
    # the list did not open, read the place again and click again (the screen-watch suite failed every other run).
    where = f"(() => {{ const r = document.querySelector({json.dumps(trigger_sel)}).getBoundingClientRect(); return Math.round(r.x) + ',' + Math.round(r.y); }})()"
    for attempt in range(4):
        await page.js(f"document.querySelector({json.dumps(trigger_sel)}).scrollIntoView({{block: 'center'}})")
        before = await page.js(where)
        await asyncio.sleep(0.12)
        if await page.js(where) != before:
            continue
        x, y = await page.center(trigger_sel)
        await page.send("Input.dispatchMouseEvent", type="mousePressed", x=x, y=y, button="left", clickCount=1)
        await page.send("Input.dispatchMouseEvent", type="mouseReleased", x=x, y=y, button="left", clickCount=1)
        try:
            await page.until("!!document.querySelector('.dd-list')", f"the list of {trigger_sel}", seconds=2)
            return
        except RuntimeError:
            if attempt == 3:
                raise
    await page.until("!!document.querySelector('.dd-list')", f"the list of {trigger_sel}")


async def dd_set(page, trigger_sel, value):
    """Choose the option whose value is `value` in the Dropdown of `trigger_sel`."""
    await dd_open(page, trigger_sel)
    await page.js(f"[...document.querySelectorAll('.dd-list [role=option]')].find(o => o.dataset.value === {json.dumps(value)}).click()")
    await page.until("!document.querySelector('.dd-list')", "the list closed by the pick")


async def dd_values(page, trigger_sel):
    """The values of the options of a Dropdown (its list is opened and closed)."""
    await dd_open(page, trigger_sel)
    values = await page.js("[...document.querySelectorAll('.dd-list [role=option]')].map(o => o.dataset.value)")
    await page.key("Escape", "Escape", 27)
    await page.until("!document.querySelector('.dd-list')", "the list closed")
    return values


def set_task(**body):
    """Change a task of the mock while the page runs: `id`, and `text` (its output), `status`, `exitCode`."""
    urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{PORT}/__output", data=json.dumps(body).encode(), method="POST", headers={"Content-Type": "application/json"})).read()


def reads():
    return json.loads(urllib.request.urlopen(f"http://127.0.0.1:{PORT}/__reads").read())["reads"]


def local(**body):
    """Change the local models view of the mock while the page runs (S47)."""
    urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{PORT}/__local", data=json.dumps(body).encode(), method="POST", headers={"Content-Type": "application/json"})).read()


def hold(path):
    """The next GET of this local models route waits until `release()` (S47)."""
    urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{PORT}/__hold", data=json.dumps({"path": path}).encode(), method="POST", headers={"Content-Type": "application/json"})).read()


async def held():
    """True once the held request has arrived (waits up to 15 s for it)."""
    return json.loads((await asyncio.to_thread(lambda: urllib.request.urlopen(f"http://127.0.0.1:{PORT}/__held", timeout=30).read())))["held"]


def release():
    urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{PORT}/__release", data=b"{}", method="POST", headers={"Content-Type": "application/json"})).read()


def watch(**body):
    """Change the screen watch of the mock while the page runs (S48); no arguments: it ended."""
    urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{PORT}/__watch", data=json.dumps(body).encode(), method="POST", headers={"Content-Type": "application/json"})).read()


def usage_set(view):
    """Change the view of GET /api/usage the mock answers, while the page runs."""
    urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{PORT}/__usage", data=json.dumps(view).encode(), method="POST", headers={"Content-Type": "application/json"})).read()


def setting_puts():
    return json.loads(urllib.request.urlopen(f"http://127.0.0.1:{PORT}/__settingputs").read())["puts"]


def calls():
    return json.loads(urllib.request.urlopen(f"http://127.0.0.1:{PORT}/__calls").read())["calls"]


def opened():
    return json.loads(urllib.request.urlopen(f"http://127.0.0.1:{PORT}/__opened").read())["opened"]


def configure(**kw):
    urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{PORT}/__cfg", data=json.dumps(kw).encode(), method="POST", headers={"Content-Type": "application/json"})).read()




class Env:
    """A real kagentd on a temporary KAGENT_HOME behind the mock, and a headless Chrome page (S42: the start of test-picker-web.py as one helper)."""

    def __init__(self, prefix, shots):
        global SHOTS
        SHOTS = shots
        os.makedirs(SHOTS, exist_ok=True)
        for f in os.listdir(SHOTS):
            os.remove(f"{SHOTS}/{f}")
        self.prefix, self.home, self.proc, self.chrome, self.page, self.reader = prefix, None, None, None, None, None

    async def __aenter__(self):
        reset()
        self.home = tempfile.mkdtemp(prefix=f"{self.prefix}-web-")
        self.proc = start_daemon(self.home)
        for _ in range(0 if STUB["on"] else 100):
            if os.path.exists(f"{self.home}/config/token"):
                TOKEN["v"] = open(f"{self.home}/config/token").read().strip()
                try:
                    if daemon("GET", "/api/state")[0] == 200:
                        break
                except Exception:
                    pass
            time.sleep(0.2)
        server = Quiet(("127.0.0.1", PORT), Mock)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        profile = self.profile = tempfile.mkdtemp(prefix=f"{self.prefix}-chrome-")
        self.chrome = subprocess.Popen(["google-chrome", "--headless=new", "--mute-audio", f"--remote-debugging-port={CDP}", f"--user-data-dir={profile}", "--use-fake-device-for-media-stream",
                                        "--use-fake-ui-for-media-stream", "--no-first-run", "--disable-gpu", "--hide-scrollbars", "--window-size=1200,820", "about:blank"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        tabs = []
        for _ in range(100):
            try:
                tabs = json.loads(urllib.request.urlopen(f"http://127.0.0.1:{CDP}/json").read())
                if any(t["type"] == "page" for t in tabs):
                    break
            except Exception:
                time.sleep(0.2)
        tab = next(t for t in tabs if t["type"] == "page")
        self.ws = await websockets.connect(tab["webSocketDebuggerUrl"], max_size=2**26)
        self.page = Page(self.ws)
        self.reader = asyncio.create_task(self.page.reader())
        for domain in ("Page", "Runtime", "Log"):
            await self.page.send(f"{domain}.enable")
        return self

    async def open(self, theme, query="", ready=None, init="", hash="", path="", **cfg):
        """Load the window in `theme` (kagent.theme) with the mock reset to `cfg`; `init` runs before the page's own scripts.
        The stored state of the window (localStorage) is cleared on each call except the theme; `/ws` is the fake of FAKE_WS."""
        reset(**cfg)
        page = self.page
        await page.send("Page.navigate", url="about:blank")
        if getattr(self, "_init", None):
            await page.send("Page.removeScriptToEvaluateOnNewDocument", identifier=self._init)
        self._n = getattr(self, "_n", 0) + 1
        source = (f"try {{ if (sessionStorage.getItem('open') !== '{self._n}') {{ sessionStorage.setItem('open', '{self._n}'); localStorage.clear(); localStorage.setItem('kagent.theme','{theme}'); }} }} catch (e) {{}} "
                  f"{FAKE_WS} {init}")
        self._init = (await page.send("Page.addScriptToEvaluateOnNewDocument", source=source))["identifier"]
        await page.send("Page.navigate", url=f"http://127.0.0.1:{PORT}/{path}{query}#ticket=abc123{hash}")
        ready = ready or (".widget-status" if "overlay" in query or "compact" in query else "#sidebar-toggle")
        await page.until(f"!!document.querySelector('{ready}') && !document.body.innerText.includes('No token')", f"the page ({theme}, {query})")
        await asyncio.sleep(0.5)

    async def size(self, w, h):
        await self.page.send("Emulation.setDeviceMetricsOverride", width=w, height=h, deviceScaleFactor=1, mobile=False)

    async def __aexit__(self, *exc):
        if self.reader:
            self.reader.cancel()
        await self.ws.close()
        for p in (self.chrome, self.proc):
            if p:
                p.terminate()
        # The browser's profile is about 170 MB, and /tmp is memory on many machines: every run of every suite left
        # one behind until /tmp was full (561 of them, 29 GB). Wait for the browser to go, then remove it.
        if self.chrome:
            try:
                self.chrome.wait(timeout=10)
            except subprocess.TimeoutExpired:
                self.chrome.kill()
                self.chrome.wait(timeout=5)
        remove_profile(getattr(self, "profile", ""))
        shutil.rmtree(self.home, ignore_errors=True)


def remove_profile(path):
    """Remove a test browser's profile. Its helper processes may still write for a moment after the browser ended and
    bring the folder back, so: remove, look again, a few times."""
    if not path:
        return
    for _ in range(10):
        shutil.rmtree(path, ignore_errors=True)
        time.sleep(0.3)
        if not os.path.exists(path):
            return


def report(results):
    """Print every check and the summary line; the exit code of the script."""
    bad = [k for k, v in results.items() if not v]
    for k, v in results.items():
        print("PASS" if v else "FAIL", k)
    print(f"WEB {'OK' if not bad else 'FAILED'}: {len(results) - len(bad)}/{len(results)} checks")
    return 0 if not bad else 1
