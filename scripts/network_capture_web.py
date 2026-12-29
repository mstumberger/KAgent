"""The capture card of the Network view (network-guard.md section 24.6; stage N10) for scripts/test-network-web.py.

The mock of `/api/netguard/capture` and the checks in headless Chrome: the default interface first, the sheet says what runs (the root
helper, root dropped, nothing of the content, nothing saved) before anything is sent, the one confirm sends one request, the answer's names
and addresses are plain text, an old or missing helper shows the reinstall lines and no button, and a refusal is shown. No daemon, helper,
socket or network is touched; the answers are written in the daemon's format, not recorded."""
import json

import picker_web_lib as lib

EVIL = "**bold** <b>x</b> [click](http://evil.example/x) <img src=x onerror=\"window.__xss=1\">"
COMMANDS = ["# must print nothing: the agent can write this folder, so build the helper only from committed code you have read",
            "git -C /src/KAgent status --porcelain crates/kagent-priv Cargo.lock", "cargo build --release -p kagent-priv",
            "sudo install -o root -g root -m 0755 target/release/kagent-priv /usr/local/libexec/kagent-priv"]
C = {}


def reset(**kw):
    C.clear()
    C.update(status="installed", supports=True, note="", posts=[], refuse=None, kind_answer=None)
    C.update(kw)


def answer(body):
    if body.get("kind") == "conns":
        recs = [{"proto": "tcp", "local": "192.168.88.10", "localPort": 43210 + i, "remote": f"203.0.113.{i}", "remotePort": 443, "bytesOut": 1200 * (i + 1),
                 "bytesIn": 90000 * (i + 1), "packetsOut": 9, "packetsIn": 70} for i in range(12)]
        recs.append({"proto": "udp", "local": "2001:db8::10", "localPort": 5353, "remote": "2001:db8:ffff:ffff:ffff:ffff:ffff:53", "remotePort": 53, "bytesOut": 80, "bytesIn": 0, "packetsOut": 1, "packetsIn": 0})
    else:
        recs = [{"name": "www.example.com", "qtype": 1, "type": "A", "server": "192.168.88.1", "count": 7},
                {"name": EVIL, "qtype": 16, "type": "TXT", "server": "192.168.88.1", "count": 1},
                {"name": "a-very-long-label-of-sixty-three-characters-to-see-the-cut-works.subdomain.example.org", "qtype": 28, "type": "AAAA", "server": "2001:db8:ffff:ffff:ffff:ffff:ffff:53", "count": 2}]
    return {"kind": body.get("kind"), "iface": body.get("iface"), "seconds": body.get("seconds"), "frames": 812, "skipped": 5, "dropped": 0, "unreadable": 0,
            # This PC forwards (Docker) in the connections answer, not in the DNS one.
            "forwards": body.get("kind") == "conns", "records": recs}


def route(method, path, body):
    if path != "/api/netguard/capture":
        return None
    lib.CALLS.append(f"{method} {path}")
    if method == "GET":
        return 200, {"interfaces": [{"name": "wlp3s0", "default": True}, {"name": "eth0", "default": False}, {"name": "lo", "default": False}],
                     "helper": {"status": C["status"], "supports": C["supports"], "note": C["note"]}, "maxSeconds": 30, "commands": COMMANDS}
    if method == "POST":
        C["posts"].append(dict(body or {}))
        if C["refuse"]:
            return 400, {"error": {"code": "refused", "message": C["refuse"]}}
        return 200, answer(body or {})
    return None


async def click(page, sel):
    await page.click_when(sel, sel)


async def show(page):
    await page.settle(0.4)
    await page.js("document.querySelector('[data-card=capture]').scrollIntoView()")


async def cards(env, results, theme, w, h, open_net, no_overflow):
    """The capture card at one size and theme. `open_net(env, theme, w, h, **state)` opens the view with the main suite's state."""
    page = env.page
    t = f"{theme} {w}x{h}"
    # --- DNS: the default interface first, the sheet, one request, the names as text
    reset()
    await open_net(env, theme, w, h)
    await page.until("!!document.querySelector('[data-card=capture] [data-act=capture]')", "the capture button")
    results[f"{t} capture: the card is there with the default route's interface first and the button on"] = await page.js("""(() => { const c = document.querySelector('[data-card=capture]'); return c.querySelector(".dd-trigger[aria-label='Capture interface']").innerText.includes('wlp3s0 (default route)') && !c.querySelector('[data-act=capture]').disabled && c.innerText.includes('never content'); })()""")
    results[f"{t} capture: 5, 10 and 30 seconds are offered"] = await lib.dd_values(page, ".dd-trigger[aria-label='Capture seconds']") == ["5", "10", "30"]
    await click(page, "[data-card=capture] [data-act=capture]")
    await page.until("!!document.querySelector('[data-sheet=capture]')", "the capture sheet")
    sheet = await page.js("document.querySelector('[data-sheet=capture]').innerText")
    results[f"{t} capture: the sheet says what, how long, that the root helper drops root, nothing of the content, nothing saved, what is not seen"] = all(x in sheet for x in (
        "DNS names this PC asks for", "this PC's own traffic and what it forwards", "wlp3s0", "10 seconds, then it ends by itself", "root helper", "drops root", "KAgent itself never captures", "Never an answer", "Nothing.", "DNS over HTTPS", "Other devices"))
    results[f"{t} capture: nothing is sent before the confirm"] = C["posts"] == []
    await lib.in_themes(page, results, f"{t} capture: the sheet has no horizontal overflow", "(() => { const d = document.querySelector('.ui-dialog'); return d.scrollWidth <= d.clientWidth + 1 && document.documentElement.scrollWidth <= innerWidth; })()")
    await page.shot(f"capture-sheet-{theme}-{w}")
    await click(page, "[data-act=confirm]")
    await page.until("!!document.querySelector('[data-card=capture] [data-state=capture-result]')", "the capture's answer")
    results[f"{t} capture: the confirm sent exactly one request with the interface, the seconds and the kind"] = C["posts"] == [{"iface": "wlp3s0", "seconds": 10, "kind": "dns"}]
    results[f"{t} capture: the names are plain text (no markup, no link, no script)"] = await page.js("""(() => { const c = document.querySelector('[data-card=capture]'); return c.innerText.includes('**bold** <b>x</b> [click](http://evil.example/x)') && !c.querySelector('a, b, strong, img') && !window.__xss && c.innerText.includes('www.example.com'); })()""")
    results[f"{t} capture: the head line counts names, frames and frames of other hosts"] = await page.js("document.querySelector('[data-state=capture-result]').innerText.includes('3 names from 812 frames on wlp3s0 in 10 s') && document.querySelector('[data-state=capture-result]').innerText.includes('5 frames of other hosts')")
    results[f"{t} capture: a PC that forwards nothing says so"] = await page.js("(() => { const f = document.querySelector('[data-state=forwards]'); return !!f && f.dataset.forwards === 'false' && f.innerText.includes('forwards nothing'); })()")
    await no_overflow(page, results, f"{t} capture: no horizontal overflow with a DNS answer")
    await show(page)
    await page.shot(f"capture-dns-{theme}-{w}")
    # --- connections on another interface for 30 s
    reset()
    await open_net(env, theme, w, h)
    await page.until("!!document.querySelector('[data-card=capture] [data-act=capture]')", "the capture button")
    await lib.dd_set(page, ".dd-trigger[aria-label='Capture interface']", "eth0")
    await lib.dd_set(page, ".dd-trigger[aria-label='Capture kind']", "conns")
    await lib.dd_set(page, ".dd-trigger[aria-label='Capture seconds']", "30")
    await click(page, "[data-card=capture] [data-act=capture]")
    await page.until("!!document.querySelector('[data-sheet=capture]')", "the capture sheet")
    sheet = await page.js("document.querySelector('[data-sheet=capture]').innerText")
    results[f"{t} capture: the connections sheet says addresses and counts only, never content"] = "this PC's connections" in sheet and "eth0" in sheet and "Never the content of a packet" in sheet and "30 seconds" in sheet
    await click(page, "[data-act=confirm]")
    await page.until("!!document.querySelector('[data-card=capture] [data-state=capture-result]')", "the capture's answer")
    results[f"{t} capture: connections were asked for on eth0 for 30 s"] = C["posts"] == [{"iface": "eth0", "seconds": 30, "kind": "conns"}]
    results[f"{t} capture: the connections table shows remote ends and bytes (IPv6 in brackets)"] = await page.js("(() => { const c = document.querySelector('.capture-conns'); return !!c && c.innerText.includes('203.0.113.0:443') && c.innerText.includes('[2001:db8:ffff:ffff:ffff:ffff:ffff:53]:53') && c.innerText.includes('KiB'); })()")
    results[f"{t} capture: a PC that forwards says what it forwards is in the list too"] = await page.js("(() => { const f = document.querySelector('[data-state=forwards]'); return !!f && f.dataset.forwards === 'true' && f.innerText.includes('what it forwards is in the list too') && f.classList.contains('warn'); })()")
    await no_overflow(page, results, f"{t} capture: no horizontal overflow with connections")
    await show(page)
    await page.shot(f"capture-conns-{theme}-{w}")
    # --- an old helper: the reinstall lines, no button
    reset(supports=False, note="the installed root helper is older than this KAgent and cannot capture: the owner reinstalls it")
    await open_net(env, theme, w, h)
    await page.until("!!document.querySelector('[data-card=capture] [data-state=helper-old]')", "the old helper")
    results[f"{t} capture: an old helper says so, shows the reinstall lines for the owner's terminal, and the button is off"] = await page.js("""(() => { const s = document.querySelector('[data-state=helper-old]'); return s.innerText.includes('older than this KAgent') && s.innerText.includes('KAgent never runs these') && s.querySelector('pre').innerText.includes('sudo install -o root -g root -m 0755 target/release/kagent-priv /usr/local/libexec/kagent-priv') && document.querySelector('[data-card=capture] [data-act=capture]').disabled; })()""")
    await no_overflow(page, results, f"{t} capture: no horizontal overflow with the reinstall lines")
    await show(page)
    await page.shot(f"capture-old-{theme}-{w}")
    # --- no helper at all
    reset(status="missing", supports=None, note="the root helper is not installed")
    await open_net(env, theme, w, h)
    await page.until("!!document.querySelector('[data-card=capture] [data-state=helper-missing]')", "the missing helper")
    results[f"{t} capture: without the helper the card says so and nothing can start"] = await page.js("document.querySelector('[data-state=helper-missing]').innerText.includes('not installed') && document.querySelector('[data-card=capture] [data-act=capture]').disabled")
    # --- the daemon refuses: the sentence is shown, nothing else
    reset(refuse="no interface named eth9; this PC has: eth0, lo, wlp3s0")
    await open_net(env, theme, w, h)
    await page.until("!!document.querySelector('[data-card=capture] [data-act=capture]')", "the capture button")
    await click(page, "[data-card=capture] [data-act=capture]")
    await page.until("!!document.querySelector('[data-sheet=capture]')", "the capture sheet")
    await click(page, "[data-act=confirm]")
    await page.until("!!document.querySelector('[data-card=capture] [data-state=capture-failed]')", "the refusal")
    results[f"{t} capture: a refusal is shown in words and the sheet closes"] = await page.js("document.querySelector('[data-state=capture-failed]').innerText.includes('no interface named eth9') && !document.querySelector('[data-sheet=capture]')")


async def capture(page):
    await page.until("!!document.querySelector('[data-card=capture] [data-act=capture]')", "the capture button")
    await click(page, "[data-card=capture] [data-act=capture]")
    await page.until("!!document.querySelector('[data-sheet=capture]')", "the capture sheet")


async def layout(env, results, theme, w, h, open_net, no_overflow):
    """The layout of `cards` in another theme or size: the sheet, both answers and the reinstall lines have no horizontal overflow."""
    page = env.page
    t = f"{theme} {w}x{h}"
    reset()
    await open_net(env, theme, w, h)
    await capture(page)
    await page.settle(0.3)
    await lib.in_themes(page, results, f"{t} capture: the sheet has no horizontal overflow", "(() => { const d = document.querySelector('.ui-dialog'); return d.scrollWidth <= d.clientWidth + 1 && document.documentElement.scrollWidth <= innerWidth; })()")
    await page.shot(f"capture-sheet-{theme}-{w}")
    await click(page, "[data-act=confirm]")
    await page.until("!!document.querySelector('[data-card=capture] [data-state=capture-result]')", "the capture's answer")
    await no_overflow(page, results, f"{t} capture: no horizontal overflow with a DNS answer")
    await show(page)
    await page.shot(f"capture-dns-{theme}-{w}")
    await lib.dd_set(page, ".dd-trigger[aria-label='Capture kind']", "conns")
    await capture(page)
    await click(page, "[data-act=confirm]")
    await page.until("!!document.querySelector('.capture-conns')", "the connections")
    await no_overflow(page, results, f"{t} capture: no horizontal overflow with connections")
    await show(page)
    await page.shot(f"capture-conns-{theme}-{w}")
    reset(supports=False, note="the installed root helper is older than this KAgent and cannot capture: the owner reinstalls it")
    await open_net(env, theme, w, h)
    await page.until("!!document.querySelector('[data-card=capture] [data-state=helper-old]')", "the old helper")
    await no_overflow(page, results, f"{t} capture: no horizontal overflow with the reinstall lines")
    await show(page)
    await page.shot(f"capture-old-{theme}-{w}")


reset()
