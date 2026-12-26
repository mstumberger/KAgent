"""The tickets and session review routes of the mock API (tickets.md, factory.md section 9): None when the path is not one, else (status, body).
Moved from scripts/picker_web_lib.py, which imports every name back by name."""
import json, re
from picker_fixtures_web_lib import CALLS, CFG, DIRS, PROJECTS, TICKETS, mock_missing, ticket, ticket_out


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
