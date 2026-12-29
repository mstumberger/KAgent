"""Shared data, the mock routes and page helpers of the time tracker suites (moved from test-tracker-web.py)."""
import asyncio, json, time
import picker_web_lib as lib

HASH = "&view=settings&section=time-tracker"
HOURS, BREAKS, EVIDENCE = (f"&view=settings&section=tracker-{p}" for p in ("hours", "breaks", "evidence"))
NOW = int(time.time())
SUPPORT = {"reader": "x11", "note": None}


def view(**kw):
    v = {"enabled": True, "state": "recording", "reason": None, "pausedUntil": None, "byHand": False, "support": SUPPORT, "currentTicket": None, "question": None}
    v.update(kw)
    return v


def act(i, start, end, kind="work", app="jetbrains-idea", title="kagent – main.rs", project="kagent", branch="KA-31-tracker"):
    return {"id": i, "start": start, "end": end, "kind": kind, "app": app if kind == "work" else "", "title": title if kind == "work" else "", "project": project if kind == "work" else "", "folder": "", "branch": branch if kind == "work" else "", "url": ""}


def day():
    a = [act(1, NOW - 7200, NOW - 5400), act(2, NOW - 5400, NOW - 4800, app="konsole", title="cargo test - Konsole")]
    b = [act(3, NOW - 3000, NOW - 2400, kind="outside")]
    return {"date": "2026-11-30", "workSeconds": 2400, "blocks": [
        {"start": a[0]["start"], "end": a[1]["end"], "seconds": 2400, "kind": "work", "project": "kagent", "folder": "", "branch": "KA-31-tracker", "ticket": "KA-31", "source": "branch", "notWork": False, "activities": a},
        {"start": b[0]["start"], "end": b[0]["end"], "seconds": 600, "kind": "outside", "project": "", "folder": "", "branch": "", "ticket": None, "source": None, "notWork": False, "activities": b}]}


STATE = {"view": view(), "day": day()}


READS = {"git": "commits", "shell": "commands", "ide": "projects", "browser": "pages", "agents": "sessions", "huddles": "huddles", "gh": "pull requests", "microphone": "calls"}
RUNS = {"git": ("ok", "", 3), "shell": ("ok", "", 12), "gh": ("notAvailable", "gh is not installed", None), "browser": ("notAvailable", "no Brave, Chrome, Chromium or Edge profile with a history was found under ~/.config", None)}


def evidence_day():
    """The day's evidence as the daemon reports it: a collector is on when its switch is, and a run shows only for one that is on."""
    on = (lib.STUB["settings"].get("tracker") or {}).get("evidence") or {}
    cols = []
    for name, reads in READS.items():
        status, note, count = RUNS.get(name, ("ok", "", 0)) if on.get(name) else ("off", "", None)
        cols.append({"name": name, "reads": reads, "on": bool(on.get(name)), "status": status, "note": note, "at": NOW if on.get(name) else None, "count": count, "truncated": False})
    item = {"id": 1, "source": "git", "kind": "commit", "start": NOW - 3000, "end": NOW - 3000, "title": "Fix the parser", "detail": "abc12345", "folder": ""}
    return {"date": "2026-11-30", "collectors": cols, "blocks": [{"start": NOW - 7200, "end": NOW - 4800, "project": "kagent", "folder": "", "ticket": "KA-31", "items": [item]}], "unplaced": []}


def route(method, path, body):
    if path == "/api/time/jira" and method == "GET":
        return 200, {"backend": {"chosen": None, "why": "none is available", "available": {"mcp": False, "acli": False, "rest": False}, "setting": "auto"}, "kind": "cloud", "address": "", "email": "", "mcpServer": "", "hasCredential": False, "state": "notConfigured", "lastTest": None}
    if path == "/api/time/evidence" and method == "GET":
        return 200, evidence_day()
    if path == "/api/time/evidence/collect" and method == "POST":
        lib.CALLS.append(f"POST {path}")
        return 200, evidence_day()
    if path == "/api/tracker" and method == "GET":
        return 200, STATE["view"]
    if path == "/api/tracker/pause" and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body, sort_keys=True)}")
        STATE["view"] = view(state="paused", pausedUntil=NOW + 900 if body.get("minutes") else "resumed")
        return 200, STATE["view"]
    if path == "/api/tracker/resume" and method == "POST":
        lib.CALLS.append(f"POST {path}")
        STATE["view"] = view()
        return 200, STATE["view"]
    if path == "/api/tracker/record-now" and method == "POST":
        lib.CALLS.append(f"POST {path}")
        STATE["view"] = view(byHand=True)
        return 200, STATE["view"]
    if path == "/api/tracker/forget" and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body, sort_keys=True)}")
        return 200, {"deleted": 2, "cut": 1}
    if path == "/api/tracker/today" and method == "GET":
        return 200, STATE["day"]
    if path.startswith("/api/tracker/activities/") and method == "DELETE":
        lib.CALLS.append(f"DELETE {path}")
        gone = int(path.rsplit("/", 1)[1])
        for blk in STATE["day"]["blocks"]:
            blk["activities"] = [x for x in blk["activities"] if x["id"] != gone]
        STATE["day"]["blocks"] = [blk for blk in STATE["day"]["blocks"] if blk["activities"]]
        return 200, {"deleted": gone}
    if path == "/api/tracker/activities" and method == "DELETE":
        lib.CALLS.append("DELETE /api/tracker/activities?confirm=true")
        STATE["day"] = {"date": "2026-11-30", "workSeconds": 0, "blocks": []}
        return 200, {"deleted": 3}
    if path == "/api/tracker/current" and method == "PUT":
        lib.CALLS.append(f"PUT {path} {json.dumps(body, sort_keys=True)}")
        key = (body or {}).get("ticket")
        if key and "-" not in key:
            return 400, {"error": {"code": "invalid_input", "message": "a ticket key looks like KA-31 or CYB-1234"}}
        STATE["view"] = view(currentTicket={"key": key.upper(), "since": NOW} if key else None)
        return 200, STATE["view"]
    if path == "/api/tracker/answer" and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body, sort_keys=True)}")
        return 200, {"answered": body["id"]}
    if path == "/api/tracker/reminder" and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body, sort_keys=True)}")
        return 200, {"rule": body["rule"], "answered": body["answer"]}
    if path.startswith("/api/tracker/ticket/") and method == "GET":
        return 200, {"key": path.rsplit("/", 1)[1], "date": "2026-11-30", "seconds": 3900, "blocks": []}
    if path == "/api/settings" and method == "PUT" and "tracker" in (body or {}):
        lib.CALLS.append(f"PUT /api/settings {json.dumps(body, sort_keys=True)}")
        lib.merge(lib.STUB["settings"].setdefault("tracker", {}), body["tracker"])
        if "enabled" in body["tracker"]:
            STATE["view"] = view() if body["tracker"]["enabled"] else view(enabled=False, state="off")
        return 200, lib.STUB["settings"]
    return None

CHIP, POP, LABEL = ".tracker-chip", ".tracker-pop", "document.querySelector('.tracker-label').textContent"


def button(label):
    return f"[...document.querySelectorAll('button')].find(b => b.textContent.trim() === {json.dumps(label)})"


async def emit(page, ev):
    await page.js(f"window.__emit({json.dumps(ev)})")
    await asyncio.sleep(0.3)


async def open_page(env, theme, w, h, query="", hash="", ready=None, settings=None, cfg=None, **view_kw):
    STATE["view"], STATE["day"] = view(**view_kw), day()
    lib.STUB["settings"].pop("tracker", None)
    if settings is not None:
        lib.STUB["settings"]["tracker"] = settings
    await env.size(w, h)
    await env.open(theme, query=query, hash=hash, ready=ready, **(cfg or {}))
