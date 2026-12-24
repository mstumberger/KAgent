"""The fixtures of the mock API (models, sessions, tickets, review findings, the local models routes, the stand-in's settings) and the
state of the mock they and the route builders read: the same objects as in picker_web_lib.py, changed in place only, never rebound.
Moved from scripts/picker_web_lib.py, which imports every name back by name."""
import json, os, re, time, urllib.parse, urllib.request


# Two checkouts can run their suites at the same time when each sets its own pair of ports.
PORT, CDP = int(os.environ.get("KAGENT_TEST_PORT", "18802")), int(os.environ.get("KAGENT_TEST_CDP", "9334"))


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
# The folders of the mock file system and the projects `GET /api/projects` lists (S42; set with `reset`).
DIRS = set()
PROJECTS = []
# The tickets of the mock (tickets.md): {"projects": [...], "tickets": [...]}; `reset(tickets=..., ticket_projects=...)` fills them.
TICKETS = {"projects": [], "tickets": []}


# The local models page (S47; set with `reset(local=<the view of GET /api/local-models>)`): the view the mock answers and changes
# as the page downloads, cancels, removes and sets a model. Empty: the routes fall through to the daemon.
LOCAL = {}


# The query string of the request a route is answering (a route gets the path alone): `QUERY["v"]`.
QUERY = {"v": ""}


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


def ticket(key, title, state="todo", project="/home/me/code/kagent", **extra):
    """A ticket as GET /api/tickets lists it (tickets.md section 2)."""
    t = {"key": key, "project": project, "title": title, "description": "", "state": state, "priority": "none", "labels": [], "parent": None, "links": [], "assignee": None,
         "doneWhen": [], "notes": [], "history": [{"at": "2026-11-28T09:00:00Z", "by": "owner", "what": "created"}], "createdAt": "2026-11-28T09:00:00Z", "updatedAt": "2026-11-28T09:00:00Z"}
    t.update(extra)
    return t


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


PATHQ = {"v": ""}
