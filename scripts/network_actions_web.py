"""The owner actions checks of the Network suite (moved from test-network-web.py)."""
import json
import picker_web_lib as lib
from network_web_lib import ALERTS, BLOCKS, DEVICES, EVIL, LISTS, NOW, RATES, S, alert, conns, no_overflow, open_net


SETV = """(sel, v) => { const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; const i = document.querySelector(sel); set.call(i, v); i.dispatchEvent(new Event('input', {bubbles: true})); }"""


async def click(page, sel):
    await page.js(f"document.querySelector({json.dumps(sel)}).click()")
    await page.settle(0.35)


async def sheet(page, kind):
    await page.until(f"!!document.querySelector('[data-sheet={kind}]')", f"the {kind} sheet")
    await page.settle(0.3)


def writes():
    return [w for w in S["writes"] if not w.startswith("dry ")]


async def open_actions(env, theme, w, h):
    """The view with threats of each kind, an ended block and one made by hand."""
    targets = {"a1": {"device": "192.168.88.5", "remote": "203.0.113.9", "deviceName": EVIL, "rule": "guard-mining-port"}, "a2": {"device": None, "remote": None, "deviceName": None, "rule": "flow-upload"},
               "a4": {"device": "192.168.88.6", "remote": "203.0.113.12", "deviceName": "laptop", "rule": "guard-pool-dns"}, "a5": {"device": "192.168.88.6", "remote": "203.0.113.9", "deviceName": "laptop", "rule": "guard-mining-port"}}
    await open_net(env, theme, w, h, devices=DEVICES, alerts=[dict(a) for a in ALERTS] + [alert(4, "guard-pool-dns", "Pool traffic"), alert(5, "guard-mining-port", "Second miner")], rates=RATES, blocks=[dict(b, state="active", kind="block") for b in BLOCKS] + [
        {"id": "e1", "state": "ended", "kind": "block", "list": "kagent-block", "target": "203.0.113.20", "reason": "kagent: old", "by": "click", "created": NOW - 7200, "expires": NOW - 10, "secondsLeft": 0, "ended": NOW - 60, "endReason": "gone"},
        {"id": "*7", "state": "unknown", "kind": "block", "list": "kagent-block", "target": "203.0.113.77", "reason": "<b>by hand</b>", "by": "not made by KAgent", "created": 0, "expires": 0, "secondsLeft": 0}], lists=LISTS, targets=targets)


async def actions(env, results, theme, w, h):
    """The owner's buttons (network-guard.md section 21): each opens a sheet that says what, to whom, until when and how to undo; nothing is
    written before the one confirm button; undo removes that entry; the switch asks; a refusal and an unreachable router are said."""
    page = env.page
    t = f"{theme} {w}x{h} actions"
    await open_actions(env, theme, w, h)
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
    await lib.in_themes(page, results, f"{t}: the sheet has no horizontal overflow", "(() => { const d = document.querySelector('.ui-dialog'); return d.scrollWidth <= d.clientWidth + 1 && document.documentElement.scrollWidth <= innerWidth; })()")
    await page.click_text_when(".ui-dialog", "button", "Cancel", "the Cancel button")
    await page.settle(0.3)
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
    await page.settle(0.35)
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
    await page.click_text_when(".ui-dialog", "button", "Cancel", "the Cancel button")
    S["refuse"] = None
    # --- an unreachable router is said, and nothing is done
    S["ok"] = False
    await click(page, "[data-actions=a4] [data-act=block-1h]")
    await sheet(page, "block")
    await page.until("!!document.querySelector('[data-state=refused]')", "the unreachable answer")
    results[f"{t}: an unreachable router is said on the sheet, Confirm is disabled, nothing is recorded as done"] = await page.js("document.querySelector('[data-state=refused]').innerText.includes('could not read the router') && document.querySelector('[data-act=confirm]').disabled") and len(writes()) == n
    await page.click_text_when(".ui-dialog", "button", "Cancel", "the Cancel button")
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
    await page.click_text_when(".ui-dialog", "button", "Cancel", "the Cancel button")
    S["unblock_first"] = None
    # --- ignore is one click and changes nothing on the router
    before = len(writes())
    await click(page, "[data-actions=a2] [data-act=ignore]")
    await page.settle(0.5)
    results[f"{t}: Ignore acknowledges the alert and writes nothing to the router"] = writes()[before:] == ["ack a2"]
    # --- the lists
    await page.js(f"({SETV})('[data-list=Trusted] input', '203.0.113.50')")
    await page.click_when("[data-list=Trusted] button[type=submit]", "[data-list=Trusted] button[type=submit]")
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
    await no_overflow(page, results, f"{t}: no horizontal overflow after the actions")
    # --- a live connection has Block 1 h for a public far end
    await open_net(env, theme, w, h, devices=DEVICES, alerts=[], conns=conns(5))
    await page.click_when("[data-card=connections] .primary", "[data-card=connections] .primary")
    await page.until("document.querySelectorAll('.cn-scroll .cn-row').length > 0", "rows")
    await click(page, ".cn-scroll .cn-row [data-act=block-1h]")
    await sheet(page, "block")
    results[f"{t}: a live connection to a public address has Block 1 h and opens the same sheet"] = await page.js("document.querySelector('[data-sheet=block]').innerText.includes('203.0.113.0')")


async def actions_layout(env, results, theme, w, h):
    """The layout of `actions` in another theme or size: the block sheet, and the view after a block, a quarantine, the setup lines and a pause."""
    page = env.page
    t = f"{theme} {w}x{h} actions"
    await open_actions(env, theme, w, h)
    for card in ("threats", "devices", "blocks"):
        await page.js(f"document.querySelector('[data-card={card}]').scrollIntoView()")
        await page.shot(f"{card}-{theme}-{w}")
    await page.js("window.scrollTo(0, 0); document.querySelector('.network').parentElement.scrollTop = 0")
    await click(page, "[data-actions=a1] [data-act=block-1h]")
    await sheet(page, "block")
    await page.shot(f"sheet-block-{theme}-{w}")
    await lib.in_themes(page, results, f"{t}: the sheet has no horizontal overflow", "(() => { const d = document.querySelector('.ui-dialog'); return d.scrollWidth <= d.clientWidth + 1 && document.documentElement.scrollWidth <= innerWidth; })()")
    await click(page, "[data-act=confirm]")
    await page.until("!!document.querySelector('[data-state=done]')", "the done line")
    await click(page, "[data-device='192.168.88.6'] [data-act=quarantine-1h]")
    await sheet(page, "quarantine")
    await page.shot(f"sheet-quarantine-{theme}-{w}")
    await click(page, "[data-act=confirm]")
    await page.until("document.querySelector('[data-state=done]')?.innerText.includes('Quarantined')", "the quarantine")
    await click(page, "[data-card=blocking] [data-act=show-setup]")
    await page.until("!!document.querySelector('[data-state=setup]')", "the setup lines")
    await click(page, "[data-card=blocking] [data-act=pause]")
    await page.until("!!document.querySelector('[data-card=blocking] [data-act=resume]')", "the pause")
    await page.js("document.querySelector('[data-card=blocking]').scrollIntoView()")
    await page.shot(f"blocking-{theme}-{w}")
    await no_overflow(page, results, f"{t}: no horizontal overflow after the actions")
