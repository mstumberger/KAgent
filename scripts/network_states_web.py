"""The states, refresh and settings checks of the Network suite (moved from test-network-web.py)."""
import asyncio, json, time
import picker_web_lib as lib
from picker_web_lib import calls
from network_web_lib import CFG, SECRET, S, ALERTS, BLOCKS, DEVICES, LISTS, RATES, conns, fresh, no_overflow, open_net, route


async def states(env, results, theme):
    page = env.page
    w, h = 1200, 820
    t = f"{theme} {w}x{h}"
    # --- not set up
    await open_net(env, theme, w, h, configured=False, ok=False, cfg={**CFG, "host": ""}, devices=[], alerts=[])
    results[f"{t} not set up: Status says so, with a way to Settings"] = await page.js("(() => { const s = document.querySelector('[data-card=status] [data-state=not-set-up]'); return !!s && s.innerText.includes('not set up') && !!s.querySelector('button'); })()")
    results[f"{t} not set up: no card reads like 'no devices' or 'no threats'; each says the router is not set up"] = await page.js("""(() => { const body = document.querySelector('.network').innerText; return !/No devices?|No threats|No active block/i.test(body) && ['threats','devices','connections','interfaces','blocks','lockdown','lists','dns'].every(c => document.querySelector(`[data-card=${c}] [data-state=not-set-up]`)); })()""")
    await page.until("!!document.querySelector('[data-card=capture] [aria-label=\"Capture kind\"]')", "the capture card")
    results[f"{t} not set up: the capture card works without the router"] = await page.js("!document.querySelector('[data-card=capture] [data-state=not-set-up]')")
    # The capture card is about this PC, not the router (network-guard.md section 24.6): its route is the only one asked.
    results[f"{t} not set up: nothing is asked of the router's guard routes, Read connections is disabled"] = not [c for c in calls() if "/api/netguard" in c and "/api/netguard/capture" not in c] and await page.js("document.querySelector('[data-card=connections] .primary').disabled")
    await no_overflow(page, results, f"{t} not set up: no horizontal overflow")
    await page.shot(f"unset-{theme}-{w}")
    # --- unreachable
    await open_net(env, theme, w, h, ok=False, error="request timed out after 10 s: 192.168.88.1", devices=DEVICES, alerts=ALERTS[:1])
    results[f"{t} unreachable: Status says the router does not answer and shows its sentence"] = await page.js("(() => { const s = document.querySelector('[data-card=status] [data-state=unreachable]'); return !!s && s.innerText.includes('does not answer') && s.innerText.includes('timed out after 10 s'); })()")
    results[f"{t} unreachable: devices are marked last seen, interfaces and connections need the router, nothing says 'no devices'"] = await page.js("""(() => { const body = document.querySelector('.network').innerText; return !/No devices?\\b|No threats/i.test(body) && document.querySelector('[data-card=devices] [data-state=unreachable]').innerText.includes('last seen') && !!document.querySelector('[data-card=interfaces] [data-state=unreachable]') && !!document.querySelector('[data-card=connections] [data-state=unreachable]') && document.querySelectorAll('[data-card=devices] [role=row]').length === 4; })()""")
    results[f"{t} unreachable: rates and connections are never read"] = not [c for c in calls() if "rates" in c or "connections" in c]
    await no_overflow(page, results, f"{t} unreachable: no horizontal overflow")
    await page.shot(f"down-{theme}-{w}")


async def states_layout(env, results, theme, w, h):
    """The layout of `states` in another theme or size: no overflow, not set up and unreachable."""
    page = env.page
    t = f"{theme} {w}x{h}"
    await open_net(env, theme, w, h, configured=False, ok=False, cfg={**CFG, "host": ""}, devices=[], alerts=[])
    await page.until("!!document.querySelector('[data-card=capture] [aria-label=\"Capture kind\"]')", "the capture card")
    await no_overflow(page, results, f"{t} not set up: no horizontal overflow")
    await page.shot(f"unset-{theme}-{w}")
    await open_net(env, theme, w, h, ok=False, error="request timed out after 10 s: 192.168.88.1", devices=DEVICES, alerts=ALERTS[:1])
    await no_overflow(page, results, f"{t} unreachable: no horizontal overflow")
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
    await page.click_when("[data-card=connections] .primary", "[data-card=connections] .primary")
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
    await no_overflow(page, results, f"{t}: no horizontal overflow")
    await page.js("document.querySelector('.cn-scroll').scrollTop = 0")
    await page.shot(f"reachable-{theme}-{w}")
    await page.js("document.querySelector('[data-card=top]').scrollIntoView()")
    await page.shot(f"reachable-bottom-{theme}-{w}")


async def reachable_layout(env, results, theme, w, h):
    """The layout of `reachable` in another theme or size: the nodes a table of 5000 rows draws (they depend on the height) and no overflow."""
    page = env.page
    t = f"{theme} {w}x{h} reachable"
    await open_net(env, theme, w, h, devices=DEVICES, alerts=ALERTS, rates=RATES, blocks=BLOCKS, lists=LISTS, conns=conns(5000, cut=True))
    await page.until("document.querySelectorAll('[data-card=interfaces] [role=row]').length === 3", "the interfaces")
    await page.click_when("[data-card=connections] .primary", "[data-card=connections] .primary")
    await page.until("document.querySelectorAll('.cn-scroll .cn-row').length > 0", "the rows")
    n = await page.js("document.querySelectorAll('.cn-scroll .cn-row').length")
    await page.js("document.querySelector('.cn-scroll').scrollTop = 1e9")
    await page.until("[...document.querySelectorAll('.cn-scroll .cn-row')].some(r => r.getAttribute('aria-rowindex') === '5001')", "the last row after a scroll")
    m = await page.js("document.querySelectorAll('.cn-scroll .cn-row').length")
    results[f"{t}: 5000 rows draw {n} nodes, and {m} at the end after a scroll"] = 0 < n <= 90 and m <= 90
    await no_overflow(page, results, f"{t}: no horizontal overflow")
    await page.js("document.querySelector('.cn-scroll').scrollTop = 0")
    await page.shot(f"reachable-{theme}-{w}")
    await page.js("document.querySelector('[data-card=top]').scrollIntoView()")
    await page.shot(f"reachable-bottom-{theme}-{w}")


async def refresh_and_errors(env, results, theme):
    page = env.page
    t = f"{theme} refresh"
    await open_net(env, theme, poll=150, devices=DEVICES, alerts=ALERTS, rates=RATES, blocks=BLOCKS, lists=LISTS, conns=conns(10))
    # The pauses of this function are the test: a poll of 150 ms that runs, that stops while hidden and that ends with the view.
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
    await page.click_when("[data-card=connections] .primary", "[data-card=connections] .primary")
    await page.until("!!document.querySelector('[data-card=connections] [data-state=none]')", "no row")
    results[f"{t}: an empty read says no connection matches"] = await page.js("document.querySelector('[data-card=connections] [data-state=none]').innerText.includes('No connection matches')")
    S["conn_error"] = "the router did not answer within 20 s; nothing was shown"
    await page.click_when("[data-card=connections] .primary", "[data-card=connections] .primary")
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
    await page.settle(0.5)
    results[f"{t}: a save with the field empty sends no password key"] = len(S["saved"]) == 2 and "password" not in S["saved"][1]
    # Spoken network alerts (network-guard.md section 13.3): the themed dropdown, saved as netguard.spoken; Off disables the cap.
    spoken = ".dd-trigger[aria-label='Spoken network alerts']"
    choices = await lib.dd_values(page, spoken)
    await lib.dd_set(page, spoken, "off")
    await page.settle(0.5)
    saved_off = lib.STUB["settings"].get("netguard", {}).get("spoken") == "off"
    cap_off = await page.js("document.querySelector(\".dd-trigger[aria-label='Spoken network alerts in 10 minutes']\").disabled")
    await lib.dd_set(page, spoken, "high")
    await page.settle(0.5)
    results[f"{t}: spoken network alerts are a dropdown (off, high, review), saved as netguard.spoken, and Off disables the cap"] = (
        choices == ["off", "high", "review"] and saved_off and cap_off and lib.STUB["settings"]["netguard"]["spoken"] == "high")
    await page.shot(f"settings-{theme}")
    await env.size(360, 740)
    await page.settle(0.3)
    await lib.in_themes(page, results, f"{t} 360: the form has no horizontal overflow", "document.documentElement.scrollWidth <= innerWidth")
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
    await page.click_text_when("", "button", "Open Network", "the Open Network button")
    await page.until("!!document.querySelector('.network')", "Network from Security")
    results[f"{t}: the sidebar reaches Network, its address is /network"] = await page.js("location.pathname === '/network' && !![...document.querySelectorAll('.sb-nav-item')].find(b => b.textContent.includes('Network') && b.classList.contains('active'))")
