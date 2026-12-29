"""The Lockdown and DNS cards of the Network view (network-guard.md sections 22 and 23; stages N8 and N9) for scripts/test-network-web.py.

The mock routes of `/api/netguard/lockdown` and `/api/netguard/dns*` and the checks in headless Chrome: each card's sheet says what it does in
plain words, nothing is written before the one confirm button, the countdown runs from the daemon's remaining time, End now and Stop send
one request, a refusal disables the button, every DNS name is plain text. No daemon, router or network is touched."""
import asyncio, json, time

import picker_web_lib as lib

NOW = int(time.time())
EVIL = "**bold** <b>x</b> [click](http://evil.example/x) <img src=x onerror=\"window.__xss=1\">"
L = {}


def lock(**kw):
    """The daemon's lockdown status: none on, both rules found, blocking on; `kw` changes it (`rule6`, `on6` for the IPv6 half). The
    halves' `cut` and the headline's `cut` are derived at each read (`derived`), as the daemon does."""
    half = lambda: {"active": False, "secondsLeft": None, "until": None, "blockId": None, "madeByKAgent": None}
    v6 = {**half(), "rule": kw.pop("rule6", True), "active": kw.pop("on6", False)}
    st = {"active": False, "secondsLeft": None, "until": None, "blockId": None, "madeByKAgent": None, "rule": True, "routerOk": True, "blockingEnabled": True, "minutes": {"min": 5, "max": 60, "default": 10}, **kw}
    st["ipv4"] = {**half(), "rule": st["rule"], "active": st["active"]}
    st["ipv6"] = v6
    return st


def derived(st):
    """`cut` of each half (its entry on and its rule there) and of the whole, and `active` from both entries."""
    out = {**st, "ipv4": {**st["ipv4"]}, "ipv6": {**st["ipv6"]}}
    for h in (out["ipv4"], out["ipv6"]):
        h["cut"] = None if h["rule"] is None else bool(h["active"] and h["rule"])
    c4, c6 = out["ipv4"]["cut"], out["ipv6"]["cut"]
    out["cut"] = None if c4 is None or c6 is None else {(True, True): "all", (True, False): "ipv4", (False, True): "ipv6", (False, False): "none"}[(c4, c6)]
    out["active"] = out["ipv4"]["active"] or out["ipv6"]["active"]
    return out


def reset(**kw):
    L.clear()
    L.update(lock=lock(), lock_refuse=None, running=False, device="", until=None, rows=[], writes=[], stuck=False)
    lib.STUB["settings"].setdefault("netguard", {})["dns"] = {"enabled": False}
    L.update(kw)


def session():
    left = max(0, L["until"] - int(time.time())) if L["running"] else None
    return {"enabled": bool(lib.STUB["settings"].get("netguard", {}).get("dns", {}).get("enabled")), "running": L["running"], "device": L["device"], "until": L["until"] if L["running"] else None,
            "secondsLeft": left, "received": 12 if L["running"] else 0, "dropped": 0, "foreign": 1 if L["running"] else 0, "sessionMinutes": 10,
            "lastError": "router 500: Internal Server Error" if L["stuck"] else "", "stuck": L["stuck"]}


def route(method, path, body, router_ok=True):
    """The routes of N8 and N9 in the mock; None for any other path."""
    body = body or {}
    if path == "/api/netguard/lockdown":
        lib.CALLS.append(f"{method} {path}")
        if method == "GET":
            return 200, {**derived(L["lock"]), "routerOk": router_ok and L["lock"]["routerOk"]}
        if method == "POST":
            if L["lock_refuse"]:
                return 400, {"error": {"code": "refused", "message": L["lock_refuse"]}}
            m = body.get("minutes", 10)
            if body.get("dryRun"):
                L["writes"].append(f"dry lockdown {m}")
                return 200, {"ok": True, "minutes": m, "timeout": f"{m}m", "until": int(time.time()) + m * 60, "ipv6": L["lock"]["ipv6"]["rule"]}
            L["writes"].append(f"lockdown {m}")
            L["lock"].update(active=True, secondsLeft=m * 60, until=int(time.time()) + m * 60, blockId="L1", madeByKAgent=True)
            L["lock"]["ipv4"].update(active=True, secondsLeft=m * 60, madeByKAgent=True)
            if L["lock"]["ipv6"]["rule"]:
                L["lock"]["ipv6"].update(active=True, secondsLeft=m * 60, madeByKAgent=True)
            return 200, {"ok": True, "blockId": "L1", "until": int(time.time()) + m * 60, "text": "done"}
        if method == "DELETE":
            L["writes"].append("lockdown end")
            L["lock"].update(active=False, secondsLeft=None, until=None, blockId=None, madeByKAgent=None)
            L["lock"]["ipv4"].update(active=False, secondsLeft=None, madeByKAgent=None)
            L["lock"]["ipv6"].update(active=False, secondsLeft=None, madeByKAgent=None)
            return 200, {"ok": True, "removed": 1, "text": "removed 1 lockdown entries"}
    if path == "/api/netguard/dns/session":
        lib.CALLS.append(f"{method} {path}")
        if method == "GET":
            return 200, session()
        if method == "POST":
            m = body.get("minutes", 10)
            if body.get("dryRun"):
                L["writes"].append(f"dry dns {body.get('device')} {m}")
                return 200, {"ok": True, "device": body.get("device"), "minutes": m, "until": int(time.time()) + m * 60}
            L["writes"].append(f"dns {body.get('device')} {m}")
            L.update(running=True, device=body.get("device"), until=int(time.time()) + m * 60)
            return 200, {"ok": True, "device": L["device"], "until": L["until"], "text": "watching"}
        if method == "DELETE":
            L["writes"].append("dns stop")
            L.update(running=False, stuck=False)
            return 200, {"ok": True, "text": "the router's sniffer is stopped"}
    if path == "/api/netguard/dns" and method == "GET":
        lib.CALLS.append(f"GET {path}")
        return 200, {"device": L["device"] or "192.168.88.5", "rows": L["rows"], "total": len(L["rows"]), "session": session()}
    return None


def writes():
    return [w for w in L["writes"] if not w.startswith("dry ")]


async def click(page, sel):
    await page.click_when(sel, sel)


# The headline of a running lockdown: (name, the daemon's two halves, what is cut, the words, the hint).
CASES = [
    ("both cut", dict(active=True, on6=True), "all", "The house is off the internet.", None),
    ("IPv6 rule missing", dict(active=True, on6=True, rule6=False), "ipv4", "over IPv4 only", ("ipv6-not-cut", "no enabled IPv6 lockdown rule")),
    ("IPv6 entry gone", dict(active=True, on6=False), "ipv4", "over IPv4 only", ("ipv6-not-cut", "IPv6 entry is not on")),
    ("IPv4 rule disabled", dict(active=True, on6=True, rule=False), "ipv6", "over IPv6 only", ("ipv4-not-cut", "no enabled IPv4 lockdown rule")),
    ("IPv4 entry gone (End now removed it, the IPv6 delete failed)", dict(active=False, on6=True), "ipv6", "over IPv6 only", ("ipv4-not-cut", "IPv4 entry is not on")),
    ("no rule at all", dict(active=True, on6=True, rule=False, rule6=False), "none", "not cut off", ("nothing-cut", "nothing is cut")),
]


async def cards(env, results, theme, w, h, open_net, no_overflow, devices):
    """Lockdown and DNS at one size and theme. `open_net(env, theme, w, h, **state)` opens the view with the main suite's state."""
    page = env.page
    t = f"{theme} {w}x{h}"
    # --- Lockdown: the button, the sheet, the countdown, End now
    reset()
    await open_net(env, theme, w, h, devices=devices)
    await page.until("!!document.querySelector('[data-card=lockdown] [data-act=lockdown]')", "the lockdown button")
    results[f"{t} lockdown: a red button with the minutes (10 chosen) and the rule found"] = await page.js("""(() => { const c = document.querySelector('[data-card=lockdown]'); const b = c.querySelector('[data-act=lockdown]'); return b.classList.contains('danger') && !b.disabled && c.querySelector(".dd-trigger[aria-label='Lockdown minutes']").innerText.includes('10 minutes') && c.innerText.includes('found'); })()""")
    await lib.dd_set(page, ".dd-trigger[aria-label='Lockdown minutes']", "15")
    await click(page, "[data-card=lockdown] [data-act=lockdown]")
    await page.until("!!document.querySelector('[data-sheet=lockdown]')", "the lockdown sheet")
    await page.settle(0.3)
    body = await page.js("document.querySelector('[data-sheet=lockdown]').innerText")
    results[f"{t} lockdown: the sheet says what stops (KAgent's cloud models and Telegram too), what keeps working, that the router ends it and End now"] = all(x in body for x in (
        "What stops", "loses the internet", "KAgent's own cloud models and the Telegram bot stop too", "What keeps working", "network inside your house", "The router", "KAgent's window", "ends it by itself", "End now"))
    results[f"{t} lockdown: with both rules the sheet says IPv4 and IPv6 are cut"] = "over IPv4 and IPv6" in body and "NOT cut" not in body
    results[f"{t} lockdown: the daemon's checks ran first (a dry run of 15 minutes) and nothing was written"] = "dry lockdown 15" in L["writes"] and not writes()
    await lib.in_themes(page, results, f"{t} lockdown: the sheet has no horizontal overflow", "(() => { const d = document.querySelector('.ui-dialog'); return d.scrollWidth <= d.clientWidth + 1 && document.documentElement.scrollWidth <= innerWidth; })()")
    await page.shot(f"sheet-lockdown-{theme}-{w}")
    await click(page, "[data-act=confirm]")
    await page.until("!!document.querySelector('[data-card=lockdown] [data-state=locked]')", "the lockdown on")
    results[f"{t} lockdown: Confirm sends exactly one lockdown of 15 minutes"] = writes() == ["lockdown 15"]
    results[f"{t} lockdown: with both halves on the card makes no IPv6 warning"] = await page.js("!document.querySelector('[data-state=ipv6-not-cut]') && !document.querySelector('[data-state=locked]').innerText.includes('over IPv4')")
    first = await page.js("document.querySelector('[data-countdown]').innerText")
    await asyncio.sleep(1.4)  # the test itself: the countdown moves by a second
    second = await page.js("document.querySelector('[data-countdown]').innerText")
    results[f"{t} lockdown: the countdown runs ({first.split(' ')[0]} then {second.split(' ')[0]}) and End now is offered"] = first != second and first.startswith("1") and await page.js("!!document.querySelector('[data-act=lockdown-end]')")
    await page.js("document.querySelector('[data-card=lockdown]').scrollIntoView()")
    await page.shot(f"lockdown-on-{theme}-{w}")
    await click(page, "[data-act=lockdown-end]")
    await page.until("!!document.querySelector('[data-card=lockdown] [data-act=lockdown]')", "the lockdown ended")
    results[f"{t} lockdown: End now sends one request and the button is back"] = writes() == ["lockdown 15", "lockdown end"]
    # --- no IPv6 rule on the router: it may start, and the sheet, the card and the running state say IPv6 is not cut
    reset(lock=lock(rule6=False))
    await open_net(env, theme, w, h, devices=devices)
    await page.until("!!document.querySelector('[data-card=lockdown] [data-act=lockdown]')", "the lockdown button")
    results[f"{t} lockdown without the IPv6 rule: the card says IPv6 would not be cut, and the button works"] = await page.js("(() => { const c = document.querySelector('[data-card=lockdown]'); return c.innerText.includes('IPv6 would not be cut') && !c.querySelector('[data-act=lockdown]').disabled; })()")
    await click(page, "[data-card=lockdown] [data-act=lockdown]")
    await page.until("!!document.querySelector('[data-sheet=lockdown]')", "the lockdown sheet")
    await page.settle(0.3)
    body = await page.js("document.querySelector('[data-sheet=lockdown]').innerText")
    results[f"{t} lockdown without the IPv6 rule: the sheet says plainly that IPv6 traffic is NOT cut, never a full cut"] = "IPv6 traffic is NOT cut" in body and "over IPv4 and IPv6" not in body and "IPv6 is not cut" in body
    await lib.in_themes(page, results, f"{t} lockdown without the IPv6 rule: the sheet has no horizontal overflow", "(() => { const d = document.querySelector('.ui-dialog'); return d.scrollWidth <= d.clientWidth + 1 && document.documentElement.scrollWidth <= innerWidth; })()")
    await page.shot(f"sheet-lockdown-noipv6-{theme}-{w}")
    await click(page, "[data-act=confirm]")
    await page.until("!!document.querySelector('[data-card=lockdown] [data-state=locked]')", "the lockdown on")
    results[f"{t} lockdown without the IPv6 rule: the running state says IPv6 traffic is not cut"] = await page.js("(() => { const s = document.querySelector('[data-state=locked]'); return s.innerText.includes('over IPv4 only') && !!s.querySelector('[data-state=ipv6-not-cut]') && s.innerText.includes('IPv6 traffic is not cut'); })()")
    await no_overflow(page, results, f"{t} lockdown without the IPv6 rule: no horizontal overflow")
    await page.js("document.querySelector('[data-card=lockdown]').scrollIntoView()")
    await page.shot(f"lockdown-noipv6-{theme}-{w}")
    await click(page, "[data-act=lockdown-end]")
    await page.until("!!document.querySelector('[data-card=lockdown] [data-act=lockdown]')", "the lockdown ended")
    # --- the headline from both halves: an entry and its rule (missing or disabled reads as no rule) for each half
    for name, kw, want, words, hint in CASES:
        reset(lock=lock(secondsLeft=300, until=int(time.time()) + 300, blockId="L1", madeByKAgent=True, **kw))
        await open_net(env, theme, w, h, devices=devices)
        await page.until("!!document.querySelector('[data-card=lockdown] [data-state=locked]')", f"the lockdown ({name})")
        got = await page.js("(() => { const s = document.querySelector('[data-state=locked]'); return [s.querySelector('[data-cut]').dataset.cut, s.innerText, [...s.querySelectorAll('[data-state]')].map(e => e.dataset.state).join(',')]; })()")
        hint_ok = got[2] == "" if hint is None else (got[2] == hint[0] and hint[1] in got[1])
        results[f"{t} lockdown headline, {name}: '{want}' and its hint"] = got[0] == want and words in got[1] and hint_ok and (want == "all") == ("The house is off the internet." in got[1])
        await no_overflow(page, results, f"{t} lockdown headline, {name}: no horizontal overflow")
        # The view lays out again while its other reads arrive: scroll after it settles, or the picture shows the top of the page.
        await page.settle(0.4)
        await page.js("document.querySelector('[data-card=lockdown]').scrollIntoView()")
        await page.shot(f"lockdown-cut-{want}-{name.split(' ')[0].lower()}{name.split(' ')[1].lower()}-{theme}-{w}")
    # --- after a restart the remaining time comes from the daemon (the router)
    reset(lock=lock(active=True, secondsLeft=300, until=int(time.time()) + 300, blockId="L1", madeByKAgent=True))
    await open_net(env, theme, w, h, devices=devices)
    await page.until("!!document.querySelector('[data-countdown]')", "the countdown")
    text = await page.js("document.querySelector('[data-countdown]').innerText")
    results[f"{t} lockdown: an open lockdown shows the router's time left ({text.split(' ')[0]})"] = text.startswith("5:00") or text.startswith("4:5")
    # --- the rule missing: the reason, and the button disabled
    reset(lock=lock(rule=False))
    await open_net(env, theme, w, h, devices=devices)
    await page.until("!!document.querySelector('[data-card=lockdown] [data-state=lockdown-refused]')", "the refusal")
    results[f"{t} lockdown: without the router's rule the card says a lockdown would cut nothing and the button is disabled"] = await page.js("document.querySelector('[data-state=lockdown-refused]').innerText.includes('would cut nothing') && document.querySelector('[data-act=lockdown]').disabled")
    await no_overflow(page, results, f"{t} lockdown: no horizontal overflow")
    await page.js("document.querySelector('[data-card=lockdown]').scrollIntoView()")
    await page.shot(f"lockdown-refused-{theme}-{w}")
    # --- DNS: off, the switch, the session, the names as text, Stop
    reset(rows=[{"ts": NOW - 30, "name": EVIL, "type": "A", "qtype": 1}, {"ts": NOW - 20, "name": "www.example.com", "type": "AAAA", "qtype": 28}])
    await open_net(env, theme, w, h, devices=devices)
    await page.until("!!document.querySelector('[data-card=dns] [data-state=dns-off]')", "DNS off")
    results[f"{t} dns: off says only the owner switches it on and starts a session"] = await page.js("document.querySelector('[data-card=dns]').innerText.includes('never starts one by itself')")
    await page.js("document.querySelector('[data-card=dns]').scrollIntoView()")
    await page.shot(f"dns-off-{theme}-{w}")
    await click(page, "[data-card=dns] [data-act=dns-switch]")
    await page.until("!!document.querySelector('[data-sheet=dnsSwitch]')", "the switch sheet")
    sw = await page.js("document.querySelector('[data-sheet=dnsSwitch]').innerText")
    results[f"{t} dns: the switch sheet says the cost and that the sniff line is the owner's to paste"] = "FastTrack" in sw and "sniff" in sw and "never pastes it" in sw
    await click(page, "[data-act=confirm]")
    await page.until("!!document.querySelector('[data-card=dns] [data-act=dns-watch]')", "DNS on")
    results[f"{t} dns: confirming saves netguard.dns.enabled"] = lib.STUB["settings"]["netguard"]["dns"]["enabled"] is True
    minutes = await lib.dd_values(page, ".dd-trigger[aria-label='DNS minutes']")
    results[f"{t} dns: a session lasts at most 10 minutes (choices {','.join(minutes)})"] = minutes == ["1", "2", "5", "10"]
    results[f"{t} dns: the names already kept are plain text"] = await page.js("""(() => { const c = document.querySelector('[data-card=dns]'); return c.innerText.includes('**bold** <b>x</b> [click](http://evil.example/x)') && !c.querySelector('a, b, strong, img') && !window.__xss && c.innerText.includes('www.example.com'); })()""")
    await click(page, "[data-card=dns] [data-act=dns-watch]")
    await page.until("!!document.querySelector('[data-sheet=dnsWatch]')", "the watch sheet")
    await page.settle(0.3)
    ws = await page.js("document.querySelector('[data-sheet=dnsWatch]').innerText")
    results[f"{t} dns: the watch sheet says the cost (FastTrack), what it cannot see (DNS over HTTPS), that it ends by itself, and Stop"] = all(x in ws for x in ("FastTrack", "DNS over HTTPS", "ends by itself", "Stop"))
    results[f"{t} dns: the watch sheet says the owner's settings come back and that the sniffer runs until KAgent starts again if KAgent dies"] = all(x in ws for x in ("written back", "If KAgent stops", "until KAgent starts again"))
    results[f"{t} dns: the hostile host name is text in the sheet, and a dry run ran first"] = await page.js("!document.querySelector('[data-sheet=dnsWatch]').querySelector('a, b, img')") and any(x.startswith("dry dns 192.168.88.5") for x in L["writes"]) and not writes()
    await page.shot(f"sheet-dns-{theme}-{w}")
    await click(page, "[data-act=confirm]")
    await page.until("!!document.querySelector('[data-card=dns] [data-state=dns-running]')", "the session")
    results[f"{t} dns: Confirm starts one session of 10 minutes for that device, with a countdown and Stop"] = writes() == ["dns 192.168.88.5 10"] and await page.js("(() => { const s = document.querySelector('[data-state=dns-running]').innerText; return s.includes('left') && s.includes('ends by itself') && !!document.querySelector('[data-act=dns-stop]'); })()")
    await no_overflow(page, results, f"{t} dns: no horizontal overflow")
    await page.js("document.querySelector('[data-card=dns]').scrollIntoView()")
    await page.shot(f"dns-running-{theme}-{w}")
    await click(page, "[data-act=dns-stop]")
    await page.until("!document.querySelector('[data-state=dns-running]')", "the stop")
    results[f"{t} dns: Stop sends one request"] = writes()[-1] == "dns stop"
    # --- a stop that did not reach the router: the card says so and Stop tries again
    reset(stuck=True)
    lib.STUB["settings"]["netguard"]["dns"]["enabled"] = True
    await open_net(env, theme, w, h, devices=devices)
    await page.until("!!document.querySelector('[data-card=dns] [data-state=dns-stuck]')", "the stuck state")
    results[f"{t} dns: a stop that failed says the sniffer may still run, with Stop again"] = await page.js("document.querySelector('[data-state=dns-stuck]').innerText.includes('may still be running') && !!document.querySelector('[data-state=dns-stuck] [data-act=dns-stop]')")
    await no_overflow(page, results, f"{t} dns: the stuck state has no horizontal overflow")
    await page.js("document.querySelector('[data-card=dns]').scrollIntoView()")
    await page.shot(f"dns-stuck-{theme}-{w}")
    await click(page, "[data-state=dns-stuck] [data-act=dns-stop]")
    await page.until("!document.querySelector('[data-state=dns-stuck]')", "the stop sent again")
    results[f"{t} dns: Stop again sends one stop"] = writes() == ["dns stop"]


async def show(page, card):
    await page.settle(0.4)
    await page.js(f"document.querySelector('[data-card={card}]').scrollIntoView()")


async def layout(env, results, theme, w, h, open_net, no_overflow, devices):
    """The layout of `cards` in another theme or size: every state and sheet of both cards has no horizontal overflow."""
    page = env.page
    t = f"{theme} {w}x{h}"
    sheet_fits = "(() => { const d = document.querySelector('.ui-dialog'); return d.scrollWidth <= d.clientWidth + 1 && document.documentElement.scrollWidth <= innerWidth; })()"
    for what, rule6 in (("lockdown", True), ("lockdown without the IPv6 rule", False)):
        reset(lock=lock(rule6=rule6))
        await open_net(env, theme, w, h, devices=devices)
        await click(page, "[data-card=lockdown] [data-act=lockdown]")
        await page.until("!!document.querySelector('[data-sheet=lockdown]')", "the lockdown sheet")
        await page.settle(0.3)
        await lib.in_themes(page, results, f"{t} {what}: the sheet has no horizontal overflow", sheet_fits)
        await page.shot(f"sheet-lockdown-{'both' if rule6 else 'noipv6'}-{theme}-{w}")
    await click(page, "[data-act=confirm]")
    await page.until("!!document.querySelector('[data-card=lockdown] [data-state=locked]')", "the lockdown on")
    await no_overflow(page, results, f"{t} lockdown without the IPv6 rule: no horizontal overflow")
    for name, kw, want, _, _ in CASES:
        reset(lock=lock(secondsLeft=300, until=int(time.time()) + 300, blockId="L1", madeByKAgent=True, **kw))
        await open_net(env, theme, w, h, devices=devices)
        await page.until("!!document.querySelector('[data-card=lockdown] [data-state=locked]')", f"the lockdown ({name})")
        await no_overflow(page, results, f"{t} lockdown headline, {name}: no horizontal overflow")
        await show(page, "lockdown")
        await page.shot(f"lockdown-cut-{want}-{name.split(' ')[0].lower()}{name.split(' ')[1].lower()}-{theme}-{w}")
    reset(lock=lock(rule=False))
    await open_net(env, theme, w, h, devices=devices)
    await page.until("!!document.querySelector('[data-card=lockdown] [data-state=lockdown-refused]')", "the refusal")
    await no_overflow(page, results, f"{t} lockdown: no horizontal overflow")
    await show(page, "lockdown")
    await page.shot(f"lockdown-refused-{theme}-{w}")
    # DNS: a running session with a hostile name in its rows, and a stop that did not reach the router.
    reset(rows=[{"ts": NOW - 30, "name": EVIL, "type": "A", "qtype": 1}, {"ts": NOW - 20, "name": "www.example.com", "type": "AAAA", "qtype": 28}])
    L.update(running=True, device="192.168.88.5", until=int(time.time()) + 600)
    lib.STUB["settings"]["netguard"]["dns"]["enabled"] = True
    await open_net(env, theme, w, h, devices=devices)
    await page.until("!!document.querySelector('[data-card=dns] [data-state=dns-running]')", "the session")
    await no_overflow(page, results, f"{t} dns: no horizontal overflow")
    await show(page, "dns")
    await page.shot(f"dns-running-{theme}-{w}")
    reset(stuck=True)
    lib.STUB["settings"]["netguard"]["dns"]["enabled"] = True
    await open_net(env, theme, w, h, devices=devices)
    await page.until("!!document.querySelector('[data-card=dns] [data-state=dns-stuck]')", "the stuck state")
    await no_overflow(page, results, f"{t} dns: the stuck state has no horizontal overflow")
    await show(page, "dns")
    await page.shot(f"dns-stuck-{theme}-{w}")
