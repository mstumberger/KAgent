"""The mock of `/api/footprint/growth` and `/api/footprint/sweep` (footprint.md section 7.6), added to picker_web_lib's `ROUTES`. test-footprint-web.py
drives it; any other suite that opens System, Overview imports this file so the card's request is answered (a 404 is a console error)."""
import copy
import picker_web_lib as lib

CONSUMERS = [("periodic", "temperatures, failed units, disk", "every 4 times as long, at most 10 minutes"), ("quota", "the providers' quota poll", "every 4 times as long, at most 10 minutes"),
             ("markets", "market feeds and prices", "every 4 times as long, at most 10 minutes"), ("screen_watch", "the screen watch's looks", "twice as far apart, at most 60 seconds"),
             ("scan", "the setuid walks", "postponed until mains"), ("weekly_check", "the weekly health check", "postponed until mains"),
             ("sweep", "the growth sweep", "postponed until mains, at most 3 days"), ("local_models", "local models kept loaded", "kept 30 seconds, a llama-server stops after 1 minute idle")]
MB = 1024 * 1024


def growth(battery=False, saver=True, sweep="default", over=False):
    on = battery and saver
    last = {"at": 1796000000, "trimmed": [{"store": "screenshots", "files": 12, "bytes": 3 * MB}, {"store": "logs", "files": 2, "bytes": 90 * 1024}],
            "skipped": [{"store": "app-profile cache", "why": "app-profile is in use (20 MB over the cap): its cache is left"}], "errors": []}
    return {"power": {"onBattery": on, "since": 1796000000 if battery else 0, "enabled": saver, "reading": {"onBattery": battery, "batteryPresent": True, "percent": 63},
                      "consumers": [{"consumer": c, "what": w, "onBattery": r, "slowed": on} for c, w, r in CONSUMERS]},
            "stores": [{"id": "logs", "path": "/d/logs", "bytes": 60 * MB if over else 4 * MB, "cap": 50 * MB, "over": over, "trims": "the oldest file first", "never": "a file of the last 24 hours"},
                       {"id": "screenshots", "path": "/d/screenshots", "bytes": 7 * MB, "cap": 500 * MB, "over": False, "trims": "older than screenshotDays", "never": "a file of the last hour"},
                       {"id": "audit", "path": "/d/audit*.jsonl", "bytes": 300 * 1024, "cap": None, "over": False, "trims": "sealed at auditRotateMb, never deleted", "never": "all of it"}],
            "sweep": None if sweep is None else last, "running": False,
            "models": {"keepAliveMinutes": 10, "unloadIdle": True, "tracked": [{"model": "qwen2.5:7b", "base": "http://127.0.0.1:11434", "lastUse": 1796000100, "keepAlive": 600}],
                       "notes": [{"at": 1796000200, "model": "gemma3:4b", "what": "unloaded (nobody else asked since)"}]}}


STATE = {"g": growth(), "slow": False}


def route(method, path, body):
    if path == "/api/ui/ready" and method == "POST":
        # The app window's page says it painted (shell.md section 10.8).
        return 200, {"ok": True}
    if path == "/api/footprint/growth" and method == "GET":
        if STATE.get("fail"):
            return 500, {"error": {"code": "internal", "message": "x"}}
        return 200, STATE["g"]
    if path == "/api/footprint/sweep" and method == "POST":
        lib.CALLS.append("POST /api/footprint/sweep")
        g = copy.deepcopy(STATE["g"])
        g["sweep"] = {"at": 1796100000, "trimmed": [], "skipped": [], "errors": []}
        STATE["g"] = g
        return 200, g["sweep"]
    return None


lib.ROUTES.append(route)
