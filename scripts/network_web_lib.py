"""Shared state, builders, the mock routes and page helpers of the Network suites (moved from test-network-web.py)."""
import time, urllib.parse
import picker_web_lib as lib
import network_guard_web as ng  # the Lockdown and DNS cards (N8, N9)
import network_capture_web as nc  # the capture card (N10)

HASH = "&view=network"
SECRET = "hunter2-very-secret"
NOW = int(time.time())
EVIL = "**bold** <b>x</b> [click](http://evil.example/x) <img src=x onerror=\"window.__xss=1\">"
CFG = {"host": "192.168.88.1", "user": "kagent-ro", "fingerprint": "AB:CD:EF", "flowPort": 2055, "honeypotIp": "", "trapUser": "", "https": True}
S = {}


def fresh(**kw):
    S.clear()
    S.update(configured=True, ok=True, error="", devices=[], alerts=[], rates=[], blocks=[], lists={"trusted": [], "neverBlock": [], "neverQuarantine": []}, conns=None, conn_error=None, saved=[], cfg=dict(CFG),
             refuse=None, unblock_first=None, targets={}, writes=[], rules={"block": True, "quarantine": False}, paused=None)
    lib.STUB["settings"].setdefault("netguard", {})["blocking"] = {"enabled": False}
    S.update(kw)


def dev(i, name=""):
    return {"ip": f"192.168.88.{i}", "mac": f"AA:BB:CC:00:00:{i:02X}", "hostname": name, "firstSeen": NOW - 86400 * 9, "lastSeen": NOW - 120 * i}


def alert(i, rule, title, sev="high"):
    ts = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(NOW - 3600 * i))
    return {"id": f"a{i}", "ts": ts, "lastSeen": ts, "count": 2, "rule": rule, "severity": sev, "status": "open", "title": title, "cause": "", "evidence": [{"kind": "text", "text": "device 192.168.88.5 to 203.0.113.9:3333"}], "proposal": ""}


def conns(n, cut=False):
    rows = [{"src": "192.168.88.5", "sport": 40000 + i % 20000, "dst": f"203.0.113.{i % 250}", "dport": 443, "proto": "tcp", "origBytes": 1000 + i, "replBytes": 5000 + i, "state": "established", "name": f"host{i}.example", "process": {"pid": 4242, "name": "firefox"} if i % 7 == 0 else None} for i in range(n)]
    return {"rows": rows, "total": n + (1000 if cut else 0), "cut": cut, "max": 5000, "unreadable": 0, "thisPc": True, "processNote": "programs of other users are not visible without root"}


def netguard_writes(method, path, body):
    """The owner's routes of N6 (network-guard.md section 21.1) in the mock: a dry run, a block, a quarantine, an undo, the lists, a name, the pause."""
    if not path.startswith("/api/netguard"):
        return None
    if path == "/api/netguard/setup" and method == "GET":
        return 200, {"pc": "192.168.88.10", "lines": ["# From documentation, not verified on the router.", "/export file=before-kagent", "/ip firewall raw add chain=prerouting src-address-list=kagent-block action=drop comment=kagent:block-in"]}
    if path.startswith("/api/netguard/alerts/") and path.endswith("/targets") and method == "GET":
        return 200, S["targets"].get(path.split("/")[4], {"device": None, "remote": None, "deviceName": None, "rule": ""})
    if path in ("/api/netguard/blocks", "/api/netguard/quarantine") and method == "POST":
        if S["ok"] is False:
            return 502, {"error": {"code": "router", "message": "could not read the router's own addresses (error sending request); nothing was sent"}}
        if S["refuse"]:
            return 400, {"error": {"code": "refused", "message": S["refuse"]}}
        kind = "quarantine" if path.endswith("quarantine") else "block"
        target = body.get("target") or body.get("device")
        if body.get("dryRun"):
            S["writes"].append(f"dry {kind} {target}")
            return 200, {"ok": True, "target": target, "timeout": f"{body['minutes']}m", "until": NOW + body["minutes"] * 60, "comment": "kagent: x", "containment": S["rules"][kind]}
        S["writes"].append(f"{kind} {target} {body['minutes']} {body.get('alertId')}")
        S["blocks"].append({"id": f"n{len(S['blocks'])}", "state": "active", "kind": kind, "list": f"kagent-{kind}", "target": target, "reason": "kagent: from the Network view", "by": "click", "created": NOW, "expires": NOW + body["minutes"] * 60, "secondsLeft": body["minutes"] * 60})
        return 200, {"ok": True, "blockId": S["blocks"][-1]["id"], "until": NOW + body["minutes"] * 60, "containment": S["rules"][kind]}
    if path.startswith("/api/netguard/blocks/") and method == "DELETE":
        bid = path.split("/")[4]
        S["writes"].append(f"undo {bid}")
        S["blocks"][:] = [b for b in S["blocks"] if b["id"] != bid]
        return 200, {"ok": True, "removed": 1, "text": "removed 1 block entries"}
    if path.startswith("/api/netguard/lists/") and method in ("POST", "DELETE"):
        kind = path.split("/")[4]
        value = body.get("value") if method == "POST" else urllib.parse.parse_qs(lib.QUERY["v"]).get("value", [""])[0]
        if method == "POST" and S["unblock_first"]:
            return 409, {"error": {"code": "unblock_first", "message": f"{S['unblock_first']} has an active block or quarantine: unblock it first, then change the list", "targets": [S["unblock_first"]]}}
        key = {"trusted": "trusted", "never_block": "neverBlock", "never_quarantine": "neverQuarantine"}[kind]
        S["writes"].append(f"list {method} {kind} {value}")
        S["lists"][key] = [e for e in S["lists"][key] if e["value"] != value] + ([{"value": value, "note": body.get("note", "")}] if method == "POST" else [])
        return 200, {"ok": True}
    if path.startswith("/api/netguard/devices/") and path.endswith("/name") and method == "PUT":
        mac = urllib.parse.unquote(path.split("/")[4])
        S["writes"].append(f"name {mac} {body['name']}")
        for d in S["devices"]:
            if d["mac"] == mac:
                d["name"] = body["name"]
        return 200, {"ok": True, "name": body["name"]}
    if path == "/api/netguard/pause" and method in ("POST", "DELETE"):
        S["writes"].append(f"pause {body.get('minutes') if body else 0}")
        S["paused"] = NOW + 3600 if method == "POST" else None
        return 200, {"ok": True}
    return None


def route(method, path, body):
    q = lib.QUERY["v"]
    if path == "/api/net" and method == "GET":
        lib.CALLS.append("GET /api/net")
        return 200, {"configured": S["configured"], "config": S["cfg"], "router": {"ok": S["ok"], "error": S["error"], "resource": {"board-name": "RB5009", "version": "7.16"} if S["ok"] else None}}
    if path == "/api/net/router" and method == "PUT":
        lib.CALLS.append("PUT /api/net/router")
        S["saved"].append(body)
        S["configured"] = True
        S["cfg"] = {k: v for k, v in body.items() if k != "password"}
        return 200, {"config": S["cfg"], "router": {"ok": True}}
    if path == "/api/net/top" and method == "GET":
        return 200, [] if not S["configured"] else [{"device": "192.168.88.5", "remote": "203.0.113.9", "port": 443, "proto": 6, "bytes": 5_000_000}]
    if path == "/api/alerts" and method == "GET":
        return 200, S["alerts"]
    captured = nc.route(method, path, body)
    if captured is not None:
        return captured
    guarded = ng.route(method, path, body, S["ok"])
    if guarded is not None:
        return guarded
    mine = netguard_writes(method, path, body)
    if mine is not None:
        return mine
    if path.startswith("/api/alerts/") and path.endswith("/ack") and method == "POST":
        aid = path.split("/")[3]
        S["writes"].append(f"ack {aid}")
        for a in S["alerts"]:
            if a["id"] == aid:
                a["status"] = "acked"
        return 200, {}
    if path.startswith("/api/netguard") and method == "GET":
        lib.CALLS.append(f"GET {path}{'?' + q if q else ''}")
        if path == "/api/netguard":
            return 200, {"containment": {**S["rules"]}, "blocking": {"enabled": bool(lib.STUB["settings"].get("netguard", {}).get("blocking", {}).get("enabled")), "caps": {"entries": 200, "perMinute": 5, "perHour": 30}, "used": {"entries": 1, "lastMinute": 0, "lastHour": 1}}, "router": {"ok": S["ok"]},
                         "containmentReady": True if S["ok"] else None, "pauseUntil": S["paused"], "counts": {"devices": len(S["devices"]), "names": 3, "openGuardAlerts": len(S["alerts"]), "openHighGuardAlerts": 1}}
        if path == "/api/netguard/devices":
            return 200, S["devices"]
        if path == "/api/netguard/rates":
            return 200, S["rates"]
        if path == "/api/netguard/blocks":
            return 200, S["blocks"]
        if path == "/api/netguard/lists":
            return 200, S["lists"]
        if path == "/api/netguard/connections":
            if S["conn_error"]:
                return 502, {"error": {"code": "router", "message": S["conn_error"]}}
            return 200, S["conns"]
        return 404, {"error": {"code": "not_found", "message": path}}
    return None


DEVICES = [dev(5, EVIL), dev(6, "laptop"), dev(7, "")]
ALERTS = [alert(1, "guard-mining-port", "Mining on " + EVIL), alert(2, "flow-upload", "Big upload", "review"), alert(3, "tripwire-x", "Not a network rule")]
RATES = [{"name": "ether1", "type": "ether", "running": True, "rxBytes": 9e9, "txBytes": 2e9, "rxBps": 12_500_000, "txBps": 900_000}, {"name": "wlan1", "type": "wlan", "running": False, "rxBytes": 0, "txBytes": 0, "rxBps": None, "txBps": None}]
BLOCKS = [{"id": "b1", "list": "kagent-block", "target": "203.0.113.9", "reason": "kagent: " + EVIL, "by": "click", "created": NOW - 60, "expires": NOW + 3600, "secondsLeft": 3600}]
LISTS = {"trusted": [{"value": "192.168.88.2", "note": "nas"}], "neverBlock": [{"value": "192.168.88.1", "note": "the router"}], "neverQuarantine": []}
CARDS = ("status", "threats", "devices", "connections", "interfaces", "blocks", "lists")


async def open_net(env, theme, w=1200, h=820, poll=None, **state):
    fresh(**state)
    await env.page.send("Page.navigate", url="about:blank")  # the old page's last request lands before the new calls are counted
    await env.page.settle(0.5)
    await env.size(w, h)
    init = f"window.__kagentNetPoll = {poll};" if poll else ""
    await env.open(theme, hash=HASH, init=init)
    await env.page.until("!!document.querySelector('.network [data-card=status]')", "the Network view")
    await env.page.settle(0.6)


def text_of(card):
    return f"document.querySelector('.network [data-card={card}]').innerText"


NO_OVERFLOW = "document.documentElement.scrollWidth <= innerWidth && [...document.querySelectorAll('.network .card')].every(c => c.scrollWidth <= c.clientWidth + 1) && document.querySelector('.network').scrollWidth <= document.querySelector('.network').clientWidth + 1"


async def no_overflow(page, results, name):
    """No sideways scroll of the page, the view or a card, in both themes (`name` holds the word dark)."""
    await lib.in_themes(page, results, name, NO_OVERFLOW)
