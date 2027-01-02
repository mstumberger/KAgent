"""The mock API, the CDP page driver and the helpers of test-runs-web.py (workflow runs), test-picker-web.py (S41), test-sidebar-web.py (S42), test-work-web.py (S43), test-vision-web.py (S46), test-local-models-web.py (S47) and test-screen-watch-web.py (S48)."""
import daemon_lib
import asyncio, base64, json, os, re, urllib.parse, shutil, subprocess, sys, tempfile, threading, time, urllib.request, urllib.error
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import websockets
from picker_fixtures_web_lib import PORT, CDP, model, MODELS, CFG, CALLS, DIRS, PROJECTS, TICKETS, LOCAL, QUERY, meta, LOADED_AT, local_models, local_settings, ticket, mock_missing, ticket_out, review_finding, set_run, set_detail, folder_refusal, STUB, STUB_BASE, suite_settings, merge, PATHQ
from picker_ticket_routes_web_lib import review_route, tickets_route
from picker_routes_web_lib import health_route, WEEKLY_RANGES, weekly_route, disk_route, cleanup_route, diff_route, routes_route, routes_listed, routing_put
from picker_page_web_lib import png_size, uploads, THEMES, by_theme, in_themes, measured, dd_open, dd_set, dd_values, set_task, reads, local, hold, held, release, watch, usage_set, setting_puts, calls, opened, configure

ROOT = os.getcwd()
# KAGENT_DIST: a build of the window somewhere else (the owner's daemon serves web/dist, which a test must not replace).
DIST = os.environ.get("KAGENT_DIST") or f"{ROOT}/web/dist"
SHOTS = tempfile.gettempdir() + "/kagent-s41-shots"
# The test daemon's own port, never the owner's 7878 (daemon_lib.guard); the page talks only to the mock on PORT, which forwards what it
# does not answer to this address.
DAEMON_PORT = int(os.environ.get("KAGENT_TEST_DAEMON_PORT") or daemon_lib.free_port())
DAEMON = f"http://127.0.0.1:{DAEMON_PORT}"
TOKEN = {"v": ""}


SESSIONS = {}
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
# One GET of the local models routes whose body the mock holds until the suite releases it (`hold`, `held`, `release`): a read of the
# page that started before an action answers, with what was true when it was asked, after the action's own read, the order a loaded
# machine gives. The headers go out at once with no-store, so the browser does not make a second read of the same address wait for it.
HOLD = {"path": None, "arrived": threading.Event(), "go": threading.Event()}
# Settings -> General -> Root (api.md section 29): the mock answers it itself, never the test daemon, so no suite reaches a
# root helper; a suite changes it in place.
ROOT_VIEW = {"helper": "missing", "privilege": "sudo", "info": None, "expectedApi": 2, "daemonVersion": "test", "older": False, "rootShell": "unknown",
             "note": "the root helper is not installed", "commands": {"reinstall": ["# must print nothing: the agent can write this folder, so build the helper only from committed code you have read", "git -C /src/KAgent status --porcelain crates/kagent-priv Cargo.lock", "# the commit the helper is built from: read its changes to crates/kagent-priv first", "git -C /src/KAgent log -1 --format=%H -- crates/kagent-priv", "cd /src/KAgent", "cargo build --release -p kagent-priv", "sudo install -o root -g root -m 0755 target/release/kagent-priv /usr/local/libexec/kagent-priv"],
             "enable": ["sudo mkdir -p /etc/kagent && sudo touch /etc/kagent/allow-root-shell"], "disable": ["sudo rm -f /etc/kagent/allow-root-shell"]}}
# What `GET /api/resources` answers when a suite has no route of its own: nothing held but the daemon.
RESOURCES = {"gpus": [], "memory": {"availableMb": 20000, "swapUsedMb": 0, "swapTotalMb": 8000}, "others": {"gpuMb": None, "swapMb": 0},
             "held": [{"id": "daemon", "kind": "daemon", "name": "KAgent's daemon", "state": "running", "busy": False, "gpuMb": None, "ramMb": 90, "swapMb": 0, "freeable": False, "why": "the daemon itself"}]}
# Routes a suite adds to the mock: callables (method, path, body) -> (status, body) or None; checked before the daemon routes.
ROUTES = []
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


def run_row(r):
    """The row of GET /api/runs for a run."""
    needs = r["state"] in ("awaiting_approval", "awaiting_checks") or any(t["state"] == "needs_owner" for t in r["tasks"]) or any(q["state"] == "escalated" for q in r.get("questions", []))
    return {"id": r["id"], "title": r["title"], "workflow": r["workflow"], "project": r["project"], "state": r["state"], "reason": r.get("reason", ""),
            "done": sum(t["state"] == "done" for t in r["tasks"]), "total": len(r["tasks"]), "needsOwner": needs, "ticket": r.get("ticket"), "originSession": r.get("originSession"), "comparison": r.get("comparison"), "createdAt": r["createdAt"], "updatedAt": r["updatedAt"]}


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
             "originSession": body.get("session"), "runSession": f"rs_new{n}", "planSummary": "", "tasks": [], "questions": [], "messages": [], "plannerSession": None, "rejections": 0, "report": "",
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
        # A text sent as it is (the secret of secret-request.md) stays a string.
        body = raw.decode() if ctype.startswith("text/plain") else json.loads(raw) if raw and not ctype.startswith("multipart/") else None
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
        # Deep research of a session (api.md section 36): the mock's sessions are not the daemon's, which would answer 404.
        if method == "GET" and re.fullmatch(r"/api/sessions/[^/]+/research", path):
            return self.send(200, {"research": [], "new": {"depth": "normal", "depths": [], "model": None, "reader": None, "refusal": "no model", "priced": False, "currency": "USD"}})
        # The root helper's routes never reach the test daemon (api.md section 29): the mock answers them.
        if path == "/api/root" and method == "GET":
            return self.send(200, ROOT_VIEW)
        if path == "/api/resources" and method == "GET":
            # The card "GPU and memory" of System, Overview (resources.md): never the test daemon, which would read this machine.
            return self.send(200, RESOURCES)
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
        mt = re.fullmatch(r"/api/sessions/([^/]+)/(background|todo|plan|workflow)", path)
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
            if mt.group(2) == "workflow" and method == "POST":
                # The chosen workflow of a conversation (flows.md section 1.1).
                CALLS.append(f"POST {path} {json.dumps(body)}")
                if body["name"] is not None and body["name"] not in [w["name"] for w in WORKFLOWS]:
                    return self.send(404, {"error": {"code": "not_found", "message": f"no workflow '{body['name']}'"}})
                m["workflow"] = body["name"]
                return self.send(200, {"workflow": m["workflow"]})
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


# Resolves when nothing in the document changed for 100 ms and no animation with an end is running, or after the given milliseconds (Page.settle).
AT_REST = """new Promise((done) => { const t0 = performance.now(); let last = t0; const seen = new MutationObserver(() => { last = performance.now(); });
  seen.observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
  const moving = () => document.getAnimations().some((a) => a.playState === 'running' && a.effect && a.effect.getComputedTiming().endTime !== Infinity);
  const look = () => { const now = performance.now(); if (now - t0 >= %d || (now - last >= 100 && !moving())) { seen.disconnect(); done(true); } else setTimeout(look, 15); }; look(); })"""


class Page:
    def __init__(self, ws):
        self.ws, self.n, self.waiting, self.errors = ws, 0, {}, []
        self.step = 0.1  # the pause between two looks of `until`
        self.inflight = None  # the ids of the requests on their way, once `settle` switched the network events on

    async def reader(self):
        async for raw in self.ws:
            m = json.loads(raw)
            if "id" in m and m["id"] in self.waiting:
                self.waiting.pop(m["id"]).set_result(m)
            elif m.get("method") == "Network.requestWillBeSent":
                if m["params"].get("type") == "Document":
                    self.inflight.clear()  # a new document: what the old one asked for no longer counts
                self.inflight.add(m["params"]["requestId"])
            elif m.get("method") in ("Network.loadingFinished", "Network.loadingFailed"):
                self.inflight.discard(m["params"]["requestId"])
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
            await asyncio.sleep(self.step)
        body = await self.js("document.body.innerText.slice(0, 500) + ' | ' + location.href")
        await self.shot("timeout")
        raise RuntimeError(f"timeout: {what}: {body!r}; errors: {self.errors[:4]}")

    async def settle(self, most=0.5):
        """Wait until the page is at rest: no request on its way, no animation running that ends, and no change of the document for 100 ms; at most
        `most` seconds (then it goes on, as the fixed pause it replaces did). Not for a check that something does NOT happen later: that one
        needs its fixed time."""
        end = time.monotonic() + most
        if self.inflight is None:
            self.inflight = set()
            await self.send("Network.enable")
        while (left := end - time.monotonic()) > 0:
            try:
                await self.js(AT_REST % (left * 1000))
            except RuntimeError:  # the document was replaced meanwhile: look at the new one
                await asyncio.sleep(0.05)
                continue
            if not self.inflight:
                return
            await asyncio.sleep(0.02)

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
        # Found and clicked in ONE evaluation: between two, the element can be gone again (a dropdown's list closes on a scroll or a
        # resize), and the click then found nothing (remote suite under load, 2027-01-02).
        ready = f"!!e && {gate}true{shown}"
        await self.until(f"(() => {{ const e = document.querySelector({q}); if (!({ready})) return false; e.click(); return true; }})()", what, seconds)

    async def click_text_when(self, scope_sel, tag, text, what, seconds=10, enabled=True):
        """The same for the first `tag` element inside any `scope_sel` (a CSS selector, "" for the whole page) whose text is exactly `text`."""
        sel = f"{scope_sel} {tag}" if scope_sel else tag
        find = f"[...document.querySelectorAll({json.dumps(sel)})].find(b => b.textContent === {json.dumps(text)})"
        gate = "&& !e.disabled " if enabled else ""
        ready = f"!!e {gate}&& e.getClientRects().length > 0"
        await self.until(f"(() => {{ const e = {find}; if (!({ready})) return false; e.click(); return true; }})()", what, seconds)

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


def launch_chrome(cdp, profile):
    """The headless Chrome of a suite: muted, a fake microphone and camera, its DevTools on `cdp`, its profile in `profile`."""
    return subprocess.Popen(["google-chrome", "--headless=new", "--mute-audio", f"--remote-debugging-port={cdp}", f"--user-data-dir={profile}", "--use-fake-device-for-media-stream",
                             "--use-fake-ui-for-media-stream", "--no-first-run", "--disable-gpu", "--hide-scrollbars", "--window-size=1200,820", "about:blank"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


async def open_page(cdp):
    """The first tab of the Chrome on `cdp` as a Page: (websocket, page, the task that reads it)."""
    tabs = []
    for _ in range(100):
        try:
            tabs = json.loads(urllib.request.urlopen(f"http://127.0.0.1:{cdp}/json").read())
            if any(t["type"] == "page" for t in tabs):
                break
        except Exception:
            time.sleep(0.2)
    tab = next(t for t in tabs if t["type"] == "page")
    ws = await websockets.connect(tab["webSocketDebuggerUrl"], max_size=2**26)
    page = Page(ws)
    reader = asyncio.create_task(page.reader())
    for domain in ("Page", "Runtime", "Log"):
        await page.send(f"{domain}.enable")
    return ws, page, reader


class Env:
    """A real kagentd on a temporary KAGENT_HOME behind the mock, and a headless Chrome page (S42: the start of test-picker-web.py as one helper)."""

    def __init__(self, prefix, shots, settle=False):
        """`settle`: `open` ends when the page is at rest (Page.settle) and not after a fixed half second, and `until` looks more often."""
        global SHOTS
        self.settle = settle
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
        self.chrome = launch_chrome(CDP, profile)
        self.ws, self.page, self.reader = await open_page(CDP)
        if self.settle:
            self.page.step = 0.03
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
        await (page.settle(0.5) if self.settle else asyncio.sleep(0.5))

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


async def model_menu(page, model, item="Edit"):
    """A model row of Settings -> Models: open its "..." menu and pick `item` (Edit, Usage or Delete)."""
    await page.click_when(f"button[aria-label='More for {model}']", f"the menu button of {model}")
    await page.click_text_when(".menu", "[role=menuitem]", item, f"{item} in the menu of {model}")


def report(results):
    """Print every check and the summary line; the exit code of the script."""
    bad = [k for k, v in results.items() if not v]
    for k, v in results.items():
        print("PASS" if v else "FAIL", k)
    print(f"WEB {'OK' if not bad else 'FAILED'}: {len(results) - len(bad)}/{len(results)} checks")
    return 0 if not bad else 1
