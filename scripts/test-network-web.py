#!/usr/bin/env python3
"""The Network view and Settings -> Network (network-guard.md sections 14 and 21, ui-settings.md section 23; stages N4 and N6), in headless Chrome against a mock.

The mock and the page driver are picker_web_lib.py; this suite adds the `/api/net` and `/api/netguard` routes (its `ROUTES` hook) and runs with the
stand-in for the daemon (KAGENT_TEST_STUB=1), so no daemon, no router and no network are touched. Three states of the router (not set up, unreachable,
reachable), plain text, a cut table, 5000 rows, refresh that stops, the router form and its old links. Dark and light at 1200x820 and 360x740;
the owner's buttons, the confirm sheet, undo and the switch (N6) are in `actions`, the Lockdown and DNS cards (N8, N9) in network_guard_web.py, the capture card (N10) in network_capture_web.py; screenshots go to /tmp/kagent-n6-shots/ (or $KAGENT_SHOTS). Run from the repo root with KAGENT_DIST set to a build of web/ and the port variables:
  KAGENT_TEST_STUB=1 KAGENT_TEST_PORT=18861 KAGENT_TEST_CDP=9361 python3 scripts/test-network-web.py"""
import asyncio, json, os, sys, time, urllib.parse
os.environ.setdefault("KAGENT_TEST_STUB", "1")
import picker_web_lib as lib
from picker_web_lib import Env, calls, report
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


lib.ROUTES.append(route)
ng.reset()
DEVICES = [dev(5, EVIL), dev(6, "laptop"), dev(7, "")]
ALERTS = [alert(1, "guard-mining-port", "Mining on " + EVIL), alert(2, "flow-upload", "Big upload", "review"), alert(3, "tripwire-x", "Not a network rule")]
RATES = [{"name": "ether1", "type": "ether", "running": True, "rxBytes": 9e9, "txBytes": 2e9, "rxBps": 12_500_000, "txBps": 900_000}, {"name": "wlan1", "type": "wlan", "running": False, "rxBytes": 0, "txBytes": 0, "rxBps": None, "txBps": None}]
BLOCKS = [{"id": "b1", "list": "kagent-block", "target": "203.0.113.9", "reason": "kagent: " + EVIL, "by": "click", "created": NOW - 60, "expires": NOW + 3600, "secondsLeft": 3600}]
LISTS = {"trusted": [{"value": "192.168.88.2", "note": "nas"}], "neverBlock": [{"value": "192.168.88.1", "note": "the router"}], "neverQuarantine": []}
CARDS = ("status", "threats", "devices", "connections", "interfaces", "blocks", "lists")


async def open_net(env, theme, w=1200, h=820, poll=None, **state):
    fresh(**state)
    await env.page.send("Page.navigate", url="about:blank")  # the old page's last request lands before the new calls are counted
    await asyncio.sleep(0.5)
    await env.size(w, h)
    init = f"window.__kagentNetPoll = {poll};" if poll else ""
    await env.open(theme, hash=HASH, init=init)
    await env.page.until("!!document.querySelector('.network [data-card=status]')", "the Network view")
    await asyncio.sleep(0.6)


def text_of(card):
    return f"document.querySelector('.network [data-card={card}]').innerText"


async def no_overflow(page):
    return await page.js("document.documentElement.scrollWidth <= innerWidth && [...document.querySelectorAll('.network .card')].every(c => c.scrollWidth <= c.clientWidth + 1) && document.querySelector('.network').scrollWidth <= document.querySelector('.network').clientWidth + 1")


async def states(env, results, theme):
    page = env.page
    for w, h in ((1200, 820), (360, 740)):
        t = f"{theme} {w}x{h}"
        # --- not set up
        await open_net(env, theme, w, h, configured=False, ok=False, cfg={**CFG, "host": ""}, devices=[], alerts=[])
        results[f"{t} not set up: Status says so, with a way to Settings"] = await page.js("(() => { const s = document.querySelector('[data-card=status] [data-state=not-set-up]'); return !!s && s.innerText.includes('not set up') && !!s.querySelector('button'); })()")
        results[f"{t} not set up: no card reads like 'no devices' or 'no threats'; each says the router is not set up"] = await page.js("""(() => { const body = document.querySelector('.network').innerText; return !/No devices?|No threats|No active block/i.test(body) && ['threats','devices','connections','interfaces','blocks','lockdown','lists','dns'].every(c => document.querySelector(`[data-card=${c}] [data-state=not-set-up]`)); })()""")
        await page.until("!!document.querySelector('[data-card=capture] [aria-label=\"Capture kind\"]')", "the capture card")
        results[f"{t} not set up: the capture card works without the router"] = await page.js("!document.querySelector('[data-card=capture] [data-state=not-set-up]')")
        # The capture card is about this PC, not the router (network-guard.md section 24.6): its route is the only one asked.
        results[f"{t} not set up: nothing is asked of the router's guard routes, Read connections is disabled"] = not [c for c in calls() if "/api/netguard" in c and "/api/netguard/capture" not in c] and await page.js("document.querySelector('[data-card=connections] .primary').disabled")
        results[f"{t} not set up: no horizontal overflow"] = await no_overflow(page)
        await page.shot(f"unset-{theme}-{w}")
        # --- unreachable
        await open_net(env, theme, w, h, ok=False, error="request timed out after 10 s: 192.168.88.1", devices=DEVICES, alerts=ALERTS[:1])
        results[f"{t} unreachable: Status says the router does not answer and shows its sentence"] = await page.js("(() => { const s = document.querySelector('[data-card=status] [data-state=unreachable]'); return !!s && s.innerText.includes('does not answer') && s.innerText.includes('timed out after 10 s'); })()")
        results[f"{t} unreachable: devices are marked last seen, interfaces and connections need the router, nothing says 'no devices'"] = await page.js("""(() => { const body = document.querySelector('.network').innerText; return !/No devices?\\b|No threats/i.test(body) && document.querySelector('[data-card=devices] [data-state=unreachable]').innerText.includes('last seen') && !!document.querySelector('[data-card=interfaces] [data-state=unreachable]') && !!document.querySelector('[data-card=connections] [data-state=unreachable]') && document.querySelectorAll('[data-card=devices] [role=row]').length === 4; })()""")
        results[f"{t} unreachable: rates and connections are never read"] = not [c for c in calls() if "rates" in c or "connections" in c]
        results[f"{t} unreachable: no horizontal overflow"] = await no_overflow(page)
        await page.shot(f"down-{theme}-{w}")


async def reachable(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h} reachable"
    await open_net(env, theme, w, h, devices=DEVICES, alerts=ALERTS, rates=RATES, blocks=BLOCKS, lists=LISTS, conns=conns(5000, cut=True))
    await page.until("document.querySelectorAll('[data-card=interfaces] [role=row]').length === 3", "the interfaces")
    results[f"{t}: every card is there in order"] = await page.js("[...document.querySelectorAll('.network [data-card]')].map(c => c.dataset.card).join() === 'status,blocking,threats,devices,connections,interfaces,blocks,lockdown,lists,dns,capture,top'")
    results[f"{t}: Status shows router, blocking, containment, caps, pause"] = await page.js("""(() => { const s = document.querySelector('[data-card=status]').innerText; return s.includes('reachable') && s.includes('RB5009') && s.includes('kill switch') && s.includes('ready') && s.includes('1 of 200') && s.includes('Pause'); })()""")
    results[f"{t}: Threats lists the network rules only, with their evidence"] = await page.js("""(() => { const c = document.querySelector('[data-card=threats]'); return c.querySelectorAll('li').length === 2 && c.innerText.includes('Big upload') && !c.innerText.includes('Not a network rule') && c.innerText.includes('203.0.113.9:3333'); })()""")
    results[f"{t}: a host name, an alert title and a block reason with markdown, HTML and a link are plain text"] = await page.js("""(() => { const ok = (card) => { const c = document.querySelector(`[data-card=${card}]`); return !c.querySelector('a, b, strong, em, img, code') && c.innerText.includes('**bold** <b>x</b> [click](http://evil.example/x)'); }; return ok('devices') && ok('threats') && ok('blocks') && !window.__xss; })()""")
    results[f"{t}: Interfaces show rates, a down interface and an unknown rate"] = await page.js("(() => { const c = document.querySelector('[data-card=interfaces]').innerText; return c.includes('12.5 Mbit/s') && c.includes('wlan1 (down)') && c.includes('n/a'); })()")
    results[f"{t}: Blocks and Lists are listed, and opening the page changed nothing"] = await page.js("""(() => { const l = document.querySelector('[data-card=lists]'); return l.innerText.includes('192.168.88.2') && l.innerText.includes('empty') && document.querySelector('[data-card=blocks]').innerText.includes('203.0.113.9'); })()""") and not S["writes"]
    results[f"{t}: no connection is read until the button is pressed"] = not [c for c in calls() if "connections" in c]
    # --- the read of 5000 rows
    start = time.time()
    await page.js("document.querySelector('[data-card=connections] .primary').click()")
    await page.until("document.querySelectorAll('.cn-scroll .cn-row').length > 0", "the rows")
    took = time.time() - start
    n = await page.js("document.querySelectorAll('.cn-scroll .cn-row').length")
    results[f"{t}: one read is one request, and 5000 rows draw {n} nodes in {took:.2f} s"] = len([c for c in calls() if "connections" in c]) == 1 and 0 < n <= 90 and took < 3
    results[f"{t}: a cut table says it was cut, with the numbers"] = await page.js("""(() => { const s = document.querySelector('[data-state=cut]'); return !!s && s.innerText.includes('cut') && s.innerText.includes('5,000') && s.innerText.includes('6,000'); })()""")
    await page.js("document.querySelector('.cn-scroll').scrollTop = 1e9")
    await page.until("[...document.querySelectorAll('.cn-scroll .cn-row')].some(r => r.getAttribute('aria-rowindex') === '5001')", "the last row after a scroll")
    m = await page.js("document.querySelectorAll('.cn-scroll .cn-row').length")
    results[f"{t}: scrolling to the end draws the last row and still only {m} nodes"] = m <= 90
    results[f"{t}: the connection cells are plain text"] = await page.js("!document.querySelector('.cn-scroll').querySelector('a, b, img')")
    results[f"{t}: no horizontal overflow"] = await no_overflow(page)
    await page.js("document.querySelector('.cn-scroll').scrollTop = 0")
    await page.shot(f"reachable-{theme}-{w}")
    await page.js("document.querySelector('[data-card=top]').scrollIntoView()")
    await page.shot(f"reachable-bottom-{theme}-{w}")


async def refresh_and_errors(env, results, theme):
    page = env.page
    t = f"{theme} refresh"
    await open_net(env, theme, poll=150, devices=DEVICES, alerts=ALERTS, rates=RATES, blocks=BLOCKS, lists=LISTS, conns=conns(10))
    n0 = len([c for c in calls() if c == "GET /api/netguard"])
    await asyncio.sleep(0.9)
    n1 = len([c for c in calls() if c == "GET /api/netguard"])
    results[f"{t}: the cards read again while the view is shown (150 ms test interval)"] = n1 >= n0 + 3
    await page.js("Object.defineProperty(document, 'hidden', {configurable: true, get: () => true})")
    await asyncio.sleep(0.4)
    h0 = len([c for c in calls() if c == "GET /api/netguard"])
    await asyncio.sleep(0.8)
    h1 = len([c for c in calls() if c == "GET /api/netguard"])
    results[f"{t}: a hidden page reads nothing"] = h1 == h0
    await page.js("delete document.hidden")
    await asyncio.sleep(0.6)
    results[f"{t}: and reads again when shown"] = len([c for c in calls() if c == "GET /api/netguard"]) > h1
    await page.js("[...document.querySelectorAll('.sb-nav-item')].find(b => b.textContent.includes('Alerts')).click()")
    await page.until("!document.querySelector('.network')", "leaving the view")
    await asyncio.sleep(0.4)
    a0 = len(calls())
    await asyncio.sleep(0.8)
    results[f"{t}: another view stops every request of the Network view"] = not [c for c in calls()[a0:] if "/api/net" in c]
    results[f"{t}: connections were never read on their own"] = not [c for c in calls() if "connections" in c]
    # --- a refusal and an empty answer
    await open_net(env, theme, devices=DEVICES, rates=RATES, conns=conns(0))
    await page.js("document.querySelector('[data-card=connections] .primary').click()")
    await page.until("!!document.querySelector('[data-card=connections] [data-state=none]')", "no row")
    results[f"{t}: an empty read says no connection matches"] = await page.js("document.querySelector('[data-card=connections] [data-state=none]').innerText.includes('No connection matches')")
    S["conn_error"] = "the router did not answer within 20 s; nothing was shown"
    await page.js("document.querySelector('[data-card=connections] .primary').click()")
    await page.until("!!document.querySelector('[data-card=connections] [data-state=error]')", "the refusal")
    results[f"{t}: a router that does not answer in time shows the daemon's sentence"] = await page.js("document.querySelector('[data-card=connections] [data-state=error]').innerText.includes('did not answer within 20 s')")


async def settings(env, results, theme):
    page = env.page
    t = f"{theme} settings"
    fresh(configured=True)
    await env.size(1200, 820)
    await env.open(theme, hash="&view=settings&section=network")
    await page.until("!!document.querySelector('.net-form')", "the router form")
    results[f"{t}: the router form is Settings -> Network, filled from the daemon, the password empty"] = await page.js("""(() => { const i = [...document.querySelectorAll('.net-form input')]; return i[0].value === '192.168.88.1' && i[1].value === 'kagent-ro' && i[2].type === 'password' && i[2].value === '' && document.body.innerText.includes('AB:CD:EF'); })()""")
    results[f"{t}: Settings lists Network in the side menu"] = await page.js("[...document.querySelectorAll('.settings-menu *, nav *')].some(e => e.children.length === 0 && e.textContent.trim() === 'Network')")
    await page.js("""(() => { const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; const i = document.querySelector('.net-form input[type=password]'); set.call(i, '%s'); i.dispatchEvent(new Event('input', {bubbles: true})); })()""" % SECRET)
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent.includes('Save and connect')).click()")
    await page.until("document.body.innerText.includes('Router connected')", "the save")
    results[f"{t}: Save sends the password once, and the field is empty again"] = len(S["saved"]) == 1 and S["saved"][0].get("password") == SECRET and await page.js("document.querySelector('.net-form input[type=password]').value === ''")
    results[f"{t}: the password is nowhere in the page or in what the daemon answers"] = await page.js("!document.documentElement.outerHTML.includes('%s')" % SECRET) and SECRET not in json.dumps(route("GET", "/api/net", None))
    # a save without a typed password does not send one
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent.includes('Save and connect')).click()")
    await asyncio.sleep(0.5)
    results[f"{t}: a save with the field empty sends no password key"] = len(S["saved"]) == 2 and "password" not in S["saved"][1]
    # Spoken network alerts (network-guard.md section 13.3): the themed dropdown, saved as netguard.spoken; Off disables the cap.
    spoken = ".dd-trigger[aria-label='Spoken network alerts']"
    choices = await lib.dd_values(page, spoken)
    await lib.dd_set(page, spoken, "off")
    await asyncio.sleep(0.5)
    saved_off = lib.STUB["settings"].get("netguard", {}).get("spoken") == "off"
    cap_off = await page.js("document.querySelector(\".dd-trigger[aria-label='Spoken network alerts in 10 minutes']\").disabled")
    await lib.dd_set(page, spoken, "high")
    await asyncio.sleep(0.5)
    results[f"{t}: spoken network alerts are a dropdown (off, high, review), saved as netguard.spoken, and Off disables the cap"] = (
        choices == ["off", "high", "review"] and saved_off and cap_off and lib.STUB["settings"]["netguard"]["spoken"] == "high")
    await page.shot(f"settings-{theme}")
    await env.size(360, 740)
    await asyncio.sleep(0.3)
    results[f"{t} 360: the form has no horizontal overflow"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"settings-{theme}-360")
    await env.size(1200, 820)
    # old links
    for path, hash_ in (("security/router", ""), ("security/network", ""), ("", "&view=security&section=network"), ("", "&view=security&section=router")):
        fresh(configured=True)
        await env.open(theme, path=path, hash=hash_)
        await page.until("!!document.querySelector('.net-form')", f"the form from {path or hash_}")
        results[f"{t}: the old link {path or hash_} opens Settings -> Network"] = await page.js("location.pathname === '/settings/network'")
    # Security keeps the tripwires and points to Network
    fresh(configured=True)
    await env.open(theme, hash="&view=security")
    await page.until("document.body.innerText.includes('Tripwires on this PC')", "Security")
    results[f"{t}: Security keeps the tripwires, has no router form, and points to Network"] = await page.js("""(() => { const b = document.body.innerText; return b.includes('Tripwires on this PC') && !b.includes('Save and connect') && !document.querySelector('input[type=password]') && b.includes('Open Network'); })()""")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Open Network').click()")
    await page.until("!!document.querySelector('.network')", "Network from Security")
    results[f"{t}: the sidebar reaches Network, its address is /network"] = await page.js("location.pathname === '/network' && !![...document.querySelectorAll('.sb-nav-item')].find(b => b.textContent.includes('Network') && b.classList.contains('active'))")


SETV = """(sel, v) => { const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; const i = document.querySelector(sel); set.call(i, v); i.dispatchEvent(new Event('input', {bubbles: true})); }"""


async def click(page, sel):
    await page.js(f"document.querySelector({json.dumps(sel)}).click()")
    await asyncio.sleep(0.35)


async def sheet(page, kind):
    await page.until(f"!!document.querySelector('[data-sheet={kind}]')", f"the {kind} sheet")
    await asyncio.sleep(0.3)


def writes():
    return [w for w in S["writes"] if not w.startswith("dry ")]


async def actions(env, results, theme, w, h):
    """The owner's buttons (network-guard.md section 21): each opens a sheet that says what, to whom, until when and how to undo; nothing is
    written before the one confirm button; undo removes that entry; the switch asks; a refusal and an unreachable router are said."""
    page = env.page
    t = f"{theme} {w}x{h} actions"
    targets = {"a1": {"device": "192.168.88.5", "remote": "203.0.113.9", "deviceName": EVIL, "rule": "guard-mining-port"}, "a2": {"device": None, "remote": None, "deviceName": None, "rule": "flow-upload"},
               "a4": {"device": "192.168.88.6", "remote": "203.0.113.12", "deviceName": "laptop", "rule": "guard-pool-dns"}, "a5": {"device": "192.168.88.6", "remote": "203.0.113.9", "deviceName": "laptop", "rule": "guard-mining-port"}}
    await open_net(env, theme, w, h, devices=DEVICES, alerts=[dict(a) for a in ALERTS] + [alert(4, "guard-pool-dns", "Pool traffic"), alert(5, "guard-mining-port", "Second miner")], rates=RATES, blocks=[dict(b, state="active", kind="block") for b in BLOCKS] + [
        {"id": "e1", "state": "ended", "kind": "block", "list": "kagent-block", "target": "203.0.113.20", "reason": "kagent: old", "by": "click", "created": NOW - 7200, "expires": NOW - 10, "secondsLeft": 0, "ended": NOW - 60, "endReason": "gone"},
        {"id": "*7", "state": "unknown", "kind": "block", "list": "kagent-block", "target": "203.0.113.77", "reason": "<b>by hand</b>", "by": "not made by KAgent", "created": 0, "expires": 0, "secondsLeft": 0}], lists=LISTS, targets=targets)
    results[f"{t}: a threat has Block 1 hour, Block 1 day, Quarantine 1 hour, Trust and Ignore"] = await page.js("""(() => { const a = document.querySelector('[data-actions=a1]'); return [...a.querySelectorAll('button')].map(b => b.textContent).join('|') === 'Block 1 hour|Block 1 day|Quarantine 1 hour|Trust|Ignore'; })()""")
    results[f"{t}: Blocks shows an ended row as 'ended: gone' and a hand-made entry as 'not made by KAgent', each with no Undo"] = await page.js("""(() => { const b = document.querySelector('[data-card=blocks]'); const e = b.querySelector('[data-state=ended]'); const u = b.querySelector('[data-state=unknown]'); return !!e && e.innerText.includes('ended: gone') && !e.querySelector('button') && !!u && u.innerText.includes('not made by KAgent') && u.innerText.includes('<b>by hand</b>') && !u.querySelector('button, b') && b.querySelectorAll('[data-act=undo]').length === 1; })()""")
    results[f"{t}: opening the page wrote nothing"] = not S["writes"]
    await page.js("document.querySelector('[data-card=threats]').scrollIntoView()")
    await page.shot(f"threats-{theme}-{w}")
    await page.js("document.querySelector('[data-card=devices]').scrollIntoView()")
    await page.shot(f"devices-{theme}-{w}")
    await page.js("document.querySelector('[data-card=blocks]').scrollIntoView()")
    await page.shot(f"blocks-before-{theme}-{w}")
    await page.js("window.scrollTo(0, 0); document.querySelector('.network').parentElement.scrollTop = 0")
    # --- Block 1 hour from the alert: the sheet, cancel, then confirm
    await click(page, "[data-actions=a1] [data-act=block-1h]")
    await sheet(page, "block")
    body = await page.js("document.querySelector('[data-sheet=block]').innerText")
    results[f"{t}: the sheet says what happens, to whom, until when and how to undo, in words"] = all(x in body for x in ("What happens", "drop all traffic to and from 203.0.113.9", "To whom", "Until when", "ends it by itself", "How to undo", "Undo"))
    results[f"{t}: the hostile host name is text in the sheet"] = await page.js("""(() => { const s = document.querySelector('[data-sheet=block]'); return s.innerText.includes('**bold** <b>x</b> [click](http://evil.example/x)') && !s.querySelector('a, b, strong, em, img, code') && !window.__xss; })()""")
    results[f"{t}: the daemon's checks ran first (a dry run) and nothing was written"] = "dry block 203.0.113.9" in S["writes"] and not writes()
    await page.shot(f"sheet-block-{theme}-{w}")
    results[f"{t}: the sheet has no horizontal overflow"] = await page.js("(() => { const d = document.querySelector('.ui-dialog'); return d.scrollWidth <= d.clientWidth + 1 && document.documentElement.scrollWidth <= innerWidth; })()")
    await page.js("[...document.querySelectorAll('.ui-dialog button')].find(b => b.textContent === 'Cancel').click()")
    await asyncio.sleep(0.3)
    results[f"{t}: Cancel writes nothing and closes the sheet"] = not writes() and await page.js("!document.querySelector('.ui-dialog')")
    await click(page, "[data-actions=a1] [data-act=block-1h]")
    await sheet(page, "block")
    await click(page, "[data-act=confirm]")
    await page.until("!!document.querySelector('[data-state=done]')", "the done line")
    results[f"{t}: Confirm sends exactly one block of 60 minutes with the alert, and the alert is acknowledged"] = writes() == ["block 203.0.113.9 60 a1", "ack a1"]
    await page.until("document.querySelectorAll('[data-card=blocks] [data-act=undo]').length === 2", "the new block")
    results[f"{t}: the new block is on the Blocks card with Undo"] = await page.js("document.querySelector('[data-card=blocks]').innerText.includes('203.0.113.9')")
    await page.js("document.querySelector('[data-card=blocks]').scrollIntoView()")
    await page.shot(f"blocks-{theme}-{w}")
    # --- undo removes exactly that entry
    await page.js("[...document.querySelectorAll('[data-card=blocks] [data-block=\"203.0.113.9\"]')].find(r => r.innerText.includes('from the Network view')).querySelector('[data-act=undo]').click()")
    await asyncio.sleep(0.35)
    await page.until("document.querySelectorAll('[data-card=blocks] [data-act=undo]').length === 1", "the undo")
    results[f"{t}: Undo sends one delete for that block and the other block stays"] = len([x for x in writes() if x.startswith("undo n")]) == 1 and await page.js("document.querySelector('[data-card=blocks]').innerText.includes('203.0.113.9')")
    # --- a refusal is shown before the confirm and the confirm is disabled
    n = len(writes())
    S["refuse"] = "203.0.113.9 is or holds 203.0.113.53, a DNS server of the router: it is never blocked"
    await click(page, "[data-actions=a4] [data-act=block-1d]")
    await sheet(page, "block")
    await page.until("!!document.querySelector('[data-state=refused]')", "the refusal")
    results[f"{t}: a refusal shows the daemon's reason, disables Confirm and writes nothing"] = await page.js("document.querySelector('[data-state=refused]').innerText.includes('never blocked') && document.querySelector('[data-act=confirm]').disabled") and len(writes()) == n
    await page.shot(f"sheet-refused-{theme}-{w}")
    await page.js("[...document.querySelectorAll('.ui-dialog button')].find(b => b.textContent === 'Cancel').click()")
    S["refuse"] = None
    # --- an unreachable router is said, and nothing is done
    S["ok"] = False
    await click(page, "[data-actions=a4] [data-act=block-1h]")
    await sheet(page, "block")
    await page.until("!!document.querySelector('[data-state=refused]')", "the unreachable answer")
    results[f"{t}: an unreachable router is said on the sheet, Confirm is disabled, nothing is recorded as done"] = await page.js("document.querySelector('[data-state=refused]').innerText.includes('could not read the router') && document.querySelector('[data-act=confirm]').disabled") and len(writes()) == n
    await page.js("[...document.querySelectorAll('.ui-dialog button')].find(b => b.textContent === 'Cancel').click()")
    S["ok"] = True
    # --- a threat without an address says so
    await click(page, "[data-actions=a2] [data-act=block-1h]")
    results[f"{t}: an alert that names no address says so, with no sheet"] = await page.js("!!document.querySelector('[data-actions=a2] [data-state=no-target]') && !document.querySelector('.ui-dialog')")
    # --- quarantine from a device row
    await click(page, "[data-device='192.168.88.6'] [data-act=quarantine-1h]")
    await sheet(page, "quarantine")
    q = await page.js("document.querySelector('[data-sheet=quarantine]').innerText")
    results[f"{t}: the quarantine sheet names the device and what it can still reach"] = "laptop (192.168.88.6)" in q and "still reach the router" in q and "Release" in q
    await page.shot(f"sheet-quarantine-{theme}-{w}")
    await click(page, "[data-act=confirm]")
    await page.until("!!document.querySelector('[data-state=done]') && document.querySelector('[data-state=done]').innerText.includes('Quarantined')", "the quarantine")
    results[f"{t}: Confirm quarantines that device for 60 minutes"] = writes()[-1] == "quarantine 192.168.88.6 60 None"
    results[f"{t}: a quarantine shows Release on the Blocks card"] = await page.js("document.querySelector('[data-card=blocks] [data-block=\"192.168.88.6\"] [data-act=undo]').textContent === 'Release'")
    # --- trust asks, and a conflict is said
    S["unblock_first"] = "203.0.113.9"
    await click(page, "[data-actions=a5] [data-act=trust]")
    await sheet(page, "trust")
    await click(page, "[data-act=confirm]")
    await page.until("!!document.querySelector('[data-state=failed]')", "the conflict")
    results[f"{t}: Trust on an address with an active block asks to unblock first"] = await page.js("document.querySelector('[data-state=failed]').innerText.includes('unblock it first')") and not [x for x in writes() if x.startswith("list")]
    await page.js("[...document.querySelectorAll('.ui-dialog button')].find(b => b.textContent === 'Cancel').click()")
    S["unblock_first"] = None
    # --- ignore is one click and changes nothing on the router
    before = len(writes())
    await click(page, "[data-actions=a2] [data-act=ignore]")
    await asyncio.sleep(0.5)
    results[f"{t}: Ignore acknowledges the alert and writes nothing to the router"] = writes()[before:] == ["ack a2"]
    # --- the lists
    await page.js(f"({SETV})('[data-list=Trusted] input', '203.0.113.50')")
    await page.js("document.querySelector('[data-list=Trusted] button[type=submit]').click()")
    await sheet(page, "listAdd")
    await click(page, "[data-act=confirm]")
    await page.until("!!document.querySelector('[data-state=done]') && document.querySelector('[data-state=done]').innerText.includes('203.0.113.50')", "the list add")
    results[f"{t}: a list value is added after its sheet, and removed after its sheet"] = "list POST trusted 203.0.113.50" in S["writes"]
    await click(page, "[data-list=Trusted] [aria-label='Remove 203.0.113.50']")
    await sheet(page, "listRemove")
    await click(page, "[data-act=confirm]")
    await page.until("document.querySelector('[data-state=done]').innerText.includes('removed')", "the list remove")
    results[f"{t}: the removal was sent"] = "list DELETE trusted 203.0.113.50" in S["writes"]
    # --- a device name
    await click(page, "[data-device='192.168.88.7'] [data-act=name]")
    await page.js(f"({SETV})('[data-device=\"192.168.88.7\"] input', 'kitchen tv')")
    await click(page, "[data-device='192.168.88.7'] [data-act=name-save]")
    await page.until("document.querySelector('[data-device=\"192.168.88.7\"]').innerText.includes('kitchen tv')", "the name")
    results[f"{t}: naming a device sends the name for its MAC and shows it"] = "name AA:BB:CC:00:00:07 kitchen tv" in S["writes"]
    # --- the switch
    results[f"{t}: Blocking says it is off, what the rules on the router are, and the caps"] = await page.js("""(() => { const c = document.querySelector('[data-card=blocking]').innerText; return c.includes('off') && c.includes('Block rule on the router') && c.includes('found') && c.includes('missing: a quarantine would cut nothing') && c.includes('200 at a time'); })()""")
    await click(page, "[data-card=blocking] [data-act=switch]")
    await sheet(page, "switch")
    sw = await page.js("document.querySelector('[data-sheet=switch]').innerText")
    results[f"{t}: the switch sheet says what it does, the caps, and that KAgent never pastes the lines"] = all(x in sw for x in ("kagent-block", "Caps: 200 entries", "never blocks by itself", "KAgent never pastes them", "Switch it off here"))
    await page.shot(f"sheet-switch-{theme}-{w}")
    await click(page, "[data-act=confirm]")
    await page.until("document.querySelector('[data-card=blocking]').innerText.includes('Switch') && document.querySelector('[data-card=blocking] [data-act=switch]').textContent === 'Switch blocking off'", "the switch on")
    results[f"{t}: confirming turns blocking on through the settings, and the button becomes 'Switch blocking off'"] = lib.STUB["settings"]["netguard"]["blocking"]["enabled"] is True
    await click(page, "[data-card=blocking] [data-act=show-setup]")
    await page.until("!!document.querySelector('[data-state=setup]')", "the setup lines")
    results[f"{t}: the setup lines are shown for the owner to paste, with the sentence that KAgent never pastes them"] = await page.js("(() => { const s = document.querySelector('[data-state=setup]'); return s.innerText.includes('/export file=before-kagent') && s.innerText.includes('KAgent never pastes them'); })()")
    await click(page, "[data-card=blocking] [data-act=pause]")
    await page.until("!!document.querySelector('[data-card=blocking] [data-act=resume]')", "the pause")
    results[f"{t}: Pause detection sends the pause and offers Resume"] = "pause 60" in S["writes"]
    await page.js("document.querySelector('[data-card=blocking]').scrollIntoView()")
    await page.shot(f"blocking-{theme}-{w}")
    results[f"{t}: no horizontal overflow after the actions"] = await no_overflow(page)
    # --- a live connection has Block 1 h for a public far end
    await open_net(env, theme, w, h, devices=DEVICES, alerts=[], conns=conns(5))
    await page.js("document.querySelector('[data-card=connections] .primary').click()")
    await page.until("document.querySelectorAll('.cn-scroll .cn-row').length > 0", "rows")
    await click(page, ".cn-scroll .cn-row [data-act=block-1h]")
    await sheet(page, "block")
    results[f"{t}: a live connection to a public address has Block 1 h and opens the same sheet"] = await page.js("document.querySelector('[data-sheet=block]').innerText.includes('203.0.113.0')")


async def main():
    results = {}
    async with Env("kagent-network", os.environ.get("KAGENT_SHOTS", "/tmp/kagent-n6-shots")) as env:
        for theme in ("dark", "light"):
            await states(env, results, theme)
            await reachable(env, results, theme, 1200, 820)
            await reachable(env, results, theme, 360, 740)
            await actions(env, results, theme, 1200, 820)
            await actions(env, results, theme, 360, 740)
            for w, h in ((1200, 820), (360, 740)):
                await ng.cards(env, results, theme, w, h, open_net, no_overflow, DEVICES)
                ng.reset()
                await nc.cards(env, results, theme, w, h, open_net, no_overflow)
            await refresh_and_errors(env, results, theme)
            await settings(env, results, theme)
        errors = [e for e in env.page.errors if "502" not in e and not ("/api/netguard/" in e and ("400 (Bad" in e or "409" in e))]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:6])
    return report(results)


sys.exit(asyncio.run(main()))
