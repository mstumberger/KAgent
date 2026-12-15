#!/usr/bin/env python3
"""The Network view and Settings -> Network (network-guard.md section 14, ui-settings.md section 23; stage N4), in headless Chrome against a mock.

The mock and the page driver are picker_web_lib.py; this suite adds the `/api/net` and `/api/netguard` routes (its `ROUTES` hook) and runs with the
stand-in for the daemon (KAGENT_TEST_STUB=1), so no daemon, no router and no network are touched. Three states of the router (not set up, unreachable,
reachable), plain text, a cut table, 5000 rows, refresh that stops, the router form and its old links. Dark and light at 1200x820 and 360x740;
screenshots go to /tmp/kagent-v003-network-shots/. Run from the repo root with KAGENT_DIST set to a build of web/ and the port variables:
  KAGENT_TEST_STUB=1 KAGENT_TEST_PORT=18861 KAGENT_TEST_CDP=9361 python3 scripts/test-network-web.py"""
import asyncio, json, os, sys, time
os.environ.setdefault("KAGENT_TEST_STUB", "1")
import picker_web_lib as lib
from picker_web_lib import Env, calls, report

HASH = "&view=network"
SECRET = "hunter2-very-secret"
NOW = int(time.time())
EVIL = "**bold** <b>x</b> [click](http://evil.example/x) <img src=x onerror=\"window.__xss=1\">"
CFG = {"host": "192.168.88.1", "user": "kagent-ro", "fingerprint": "AB:CD:EF", "flowPort": 2055, "honeypotIp": "", "trapUser": "", "https": True}
S = {}


def fresh(**kw):
    S.clear()
    S.update(configured=True, ok=True, error="", devices=[], alerts=[], rates=[], blocks=[], lists={"trusted": [], "neverBlock": [], "neverQuarantine": []}, conns=None, conn_error=None, saved=[], cfg=dict(CFG))
    S.update(kw)


def dev(i, name=""):
    return {"ip": f"192.168.88.{i}", "mac": f"AA:BB:CC:00:00:{i:02X}", "hostname": name, "firstSeen": NOW - 86400 * 9, "lastSeen": NOW - 120 * i}


def alert(i, rule, title, sev="high"):
    ts = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(NOW - 3600 * i))
    return {"id": f"a{i}", "ts": ts, "lastSeen": ts, "count": 2, "rule": rule, "severity": sev, "status": "open", "title": title, "cause": "", "evidence": [{"kind": "text", "text": "device 192.168.88.5 to 203.0.113.9:3333"}], "proposal": ""}


def conns(n, cut=False):
    rows = [{"src": "192.168.88.5", "sport": 40000 + i % 20000, "dst": f"203.0.113.{i % 250}", "dport": 443, "proto": "tcp", "origBytes": 1000 + i, "replBytes": 5000 + i, "state": "established", "name": f"host{i}.example", "process": {"pid": 4242, "name": "firefox"} if i % 7 == 0 else None} for i in range(n)]
    return {"rows": rows, "total": n + (1000 if cut else 0), "cut": cut, "max": 5000, "unreadable": 0, "thisPc": True, "processNote": "programs of other users are not visible without root"}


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
    if path.startswith("/api/netguard") and method == "GET":
        lib.CALLS.append(f"GET {path}{'?' + q if q else ''}")
        if path == "/api/netguard":
            return 200, {"blocking": {"enabled": False, "caps": {"entries": 200, "perMinute": 5, "perHour": 30}, "used": {"entries": 1, "lastMinute": 0, "lastHour": 1}}, "router": {"ok": S["ok"]},
                         "containmentReady": True if S["ok"] else None, "pauseUntil": None, "counts": {"devices": len(S["devices"]), "names": 3, "openGuardAlerts": len(S["alerts"]), "openHighGuardAlerts": 1}}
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
        results[f"{t} not set up: no card reads like 'no devices' or 'no threats'; each says the router is not set up"] = await page.js("""(() => { const body = document.querySelector('.network').innerText; return !/No devices?|No threats|No active block/i.test(body) && ['threats','devices','connections','interfaces','blocks','lists'].every(c => document.querySelector(`[data-card=${c}] [data-state=not-set-up]`)); })()""")
        results[f"{t} not set up: nothing is asked of the guard routes, Read connections is disabled"] = not [c for c in calls() if "/api/netguard" in c] and await page.js("document.querySelector('[data-card=connections] .primary').disabled")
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
    results[f"{t}: every card is there in order"] = await page.js("[...document.querySelectorAll('.network [data-card]')].map(c => c.dataset.card).join() === 'status,threats,devices,connections,interfaces,blocks,lists,top'")
    results[f"{t}: Status shows router, blocking, containment, caps, pause"] = await page.js("""(() => { const s = document.querySelector('[data-card=status]').innerText; return s.includes('reachable') && s.includes('RB5009') && s.includes('kill switch') && s.includes('ready') && s.includes('1 of 200') && s.includes('Pause'); })()""")
    results[f"{t}: Threats lists the network rules only, with their evidence"] = await page.js("""(() => { const c = document.querySelector('[data-card=threats]'); return c.querySelectorAll('li').length === 2 && c.innerText.includes('Big upload') && !c.innerText.includes('Not a network rule') && c.innerText.includes('203.0.113.9:3333'); })()""")
    results[f"{t}: a host name, an alert title and a block reason with markdown, HTML and a link are plain text"] = await page.js("""(() => { const ok = (card) => { const c = document.querySelector(`[data-card=${card}]`); return !c.querySelector('a, b, strong, em, img, code') && c.innerText.includes('**bold** <b>x</b> [click](http://evil.example/x)'); }; return ok('devices') && ok('threats') && ok('blocks') && !window.__xss; })()""")
    results[f"{t}: Interfaces show rates, a down interface and an unknown rate"] = await page.js("(() => { const c = document.querySelector('[data-card=interfaces]').innerText; return c.includes('12.5 Mbit/s') && c.includes('wlan1 (down)') && c.includes('n/a'); })()")
    results[f"{t}: Blocks and Lists are listed with no button that changes them"] = await page.js("""(() => { const l = document.querySelector('[data-card=lists]'); return l.innerText.includes('192.168.88.2') && l.innerText.includes('empty') && document.querySelector('[data-card=blocks]').innerText.includes('203.0.113.9') && ['blocks','lists','devices','threats','interfaces'].every(c => !document.querySelector(`[data-card=${c}] button`)); })()""")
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


async def main():
    results = {}
    async with Env("kagent-network", "/tmp/kagent-v003-network-shots") as env:
        for theme in ("dark", "light"):
            await states(env, results, theme)
            await reachable(env, results, theme, 1200, 820)
            await reachable(env, results, theme, 360, 740)
            await refresh_and_errors(env, results, theme)
            await settings(env, results, theme)
        errors = [e for e in env.page.errors if "502" not in e]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:6])
    return report(results)


sys.exit(asyncio.run(main()))
