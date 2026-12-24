"""Route builders of the mock API that read no name a suite rebinds: health, the weekly check, disk, cleanup, diff, routes and usage report.
Moved from scripts/picker_web_lib.py, which imports every name back by name."""
import json, re, time, urllib.parse
from picker_fixtures_web_lib import CALLS, CFG, PATHQ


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
