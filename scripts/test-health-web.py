#!/usr/bin/env python3
"""Health check (health.md section 5): the tab of System, the states, the cause cards, Copy, Fix and Scan again.

The mock and the page driver are picker_web_lib.py (its health routes). Dark and light at 1200x820, and 700x500; screenshots go to
/tmp/kagent-v003-health-shots/. Run from the repo root with KAGENT_DIST set to a build of web/ (`npx vite build --outDir <dir>`)."""
import asyncio, json, sys
from picker_web_lib import Env, calls, report

ROOTCMD = "sudo find /var/lib/systemd/coredump -type f -mtime +7 -delete"
CRASH = {"id": "crash:jcef_helper", "title": "jcef_helper: 285 crashes (signal 6 ABRT)", "area": "crashes", "count": 285, "bytes": 285 * 117440512, "confidence": "high",
         "summary": "jcef_helper crashed 285 times in 30 days, signal 6 ABRT. It crashes in bursts right after login or boot: at every login. 2 saved-session or autostart entries restore it.",
         "evidence": [{"command": "coredumpctl list --json=short --since=-30d", "count": 285, "note": "285 crashes in 30 days"}],
         "items": ["saved session /home/me/.config/session/ksmserver_1 -> /opt/idea/jbr/lib/chrome_crashpad_handler"],
         "actions": [{"kind": "no_root", "what": "Remove 2 saved-session or autostart entries that restore jcef_helper at login.", "reversible": True},
                     {"kind": "owner_command", "commands": [{"text": ROOTCMD, "root": True, "why": "removes core dumps older than 7 days"}]},
                     {"kind": "not_fixable", "reason": "Why jcef_helper aborts is a bug in /opt/idea/jbr/lib/jcef_helper."}]}
RAM = {"id": "ram:leftovers", "title": "3 leftover folders in RAM-backed storage", "area": "memory", "count": 3, "bytes": 120000000, "confidence": "high", "summary": "3 folders hold 120 MB.",
       "evidence": [{"command": "entries of /tmp", "count": 3, "note": "2 free to remove"}], "items": [], "actions": [{"kind": "no_root", "what": "Remove 2 leftover folders.", "reversible": False}]}
PKG = {"id": "disk:pkgcache", "title": "Package cache 2.0 GB", "area": "disk", "count": 1, "bytes": 2000000000, "confidence": "high", "summary": "holds 2.0 GB.",
       "evidence": [{"command": "size of /var/cache/apt/archives", "count": None, "note": "2.0 GB"}], "items": [], "actions": [{"kind": "owner_command", "commands": [{"text": "sudo apt-get clean", "root": True, "why": "removes downloaded .deb files"}]}]}
UNAV = [{"area": "containers", "command": "docker system df", "reason": "no container tool (docker, podman) is installed"}]
REPORT = {"scannedAt": "2026-11-29T10:42:00Z", "tookMs": 8100, "causes": [CRASH, RAM, PKG], "unavailable": UNAV}
AFTER = {**REPORT, "causes": [RAM, PKG]}
EMPTY = {"scannedAt": "2026-11-29T10:42:00Z", "tookMs": 900, "causes": [], "unavailable": []}
HASH = "&view=system"
FIX_OUT = "done: removed 2 entries\nbackup: /home/me/.config/session/ksmserver_1.kagent-bak-20261129-104500\nNot yet confirmed: it applies at the next login."


async def open_tab(env, theme, **cfg):
    await env.open(theme, hash=HASH, **cfg)
    await env.page.until("!!document.querySelector('.sys-tabs')", "the System tabs")
    await env.page.js("document.querySelector('.sys-tabs [data-tab=health]').click()")
    await env.page.until("!!document.querySelector('.hc')", "the Health check tab")


async def checks(env, results, theme):
    page = env.page
    t = f"{theme} 1200x820"
    await env.size(1200, 820)
    # --- never scanned
    await env.open(theme, hash=HASH, health=None)
    await page.until("!!document.querySelector('.sys-tabs')", "the System tabs")
    results[f"{t}: System opens on Overview with the Doctor card, and has the tab Health check"] = await page.js("document.querySelector('.sys-tabs [aria-selected=true]').dataset.tab") == "overview" and await page.js("!!document.querySelector('.doctor')")
    await page.js("document.querySelector('.sys-tabs [data-tab=health]').click()")
    await page.until("!!document.querySelector('.hc-never')", "the never-scanned state")
    results[f"{t}: never scanned: an explanation, no cards, and the button says Scan"] = await page.js("document.querySelector('.hc-scan').textContent") == "Scan" and await page.js("document.querySelectorAll('.hc-card').length") == 0 and "Not scanned yet" in await page.js("document.querySelector('.hc-last').textContent")
    # --- the scan: the scanning state, then the cards
    await env.open(theme, hash=HASH, health=None, health_scan=REPORT, health_scan_delay=1.2)
    await page.until("!!document.querySelector('.sys-tabs')", "tabs")
    await page.js("document.querySelector('.sys-tabs [data-tab=health]').click()")
    await page.until("!!document.querySelector('.hc-scan')", "the scan button")
    await page.js("document.querySelector('.hc-scan').click()")
    await page.until("!!document.querySelector('.hc-scanning')", "the scanning state")
    results[f"{t}: scanning: a state card, the button disabled and busy"] = await page.js("document.querySelector('.hc-scan').disabled && document.querySelector('.hc-scan').textContent === 'Scanning...' && document.querySelector('.hc').getAttribute('aria-busy') === 'true'")
    await page.until("document.querySelectorAll('.hc-card').length === 3", "the cards")
    results[f"{t}: the scan posts once and shows a card per cause, biggest first"] = calls().count("POST /api/health/scan") == 1 and await page.js("[...document.querySelectorAll('.hc-card')].map(c => c.dataset.id).join()") == "crash:jcef_helper,ram:leftovers,disk:pkgcache"
    results[f"{t}: the last scan's time and duration, and the button says Scan again"] = await page.js("document.querySelector('.hc-last').textContent.startsWith('Last scan') && document.querySelector('.hc-last').textContent.includes('took 8.1 s')") and await page.js("document.querySelector('.hc-scan').textContent") == "Scan again"
    card = await page.js("(() => { const c = document.querySelector('.hc-card[data-id=\"crash:jcef_helper\"]'); return {title: c.querySelector('h3').textContent, size: c.querySelector('.hc-size').textContent, count: c.querySelector('.hc-count').textContent, conf: c.querySelector('.hc-conf').textContent, ev: c.querySelector('.hc-evidence code').textContent, evn: c.querySelector('.hc-evidence b').textContent.trim()}; })()")
    results[f"{t}: a card shows the cause, its size, count, confidence and the evidence command with its count"] = card == {"title": CRASH["title"], "size": "33.5 GB", "count": "285 found", "conf": "confidence high", "ev": "coredumpctl list --json=short --since=-30d", "evn": "285"}
    results[f"{t}: the three kinds of action are told apart: Fix (no root), the commands, the reason it is not fixable"] = await page.js("""(() => { const c = document.querySelector('.hc-card[data-id="crash:jcef_helper"]'); return !!c.querySelector('.hc-noroot .hc-fix') && c.querySelectorAll('.hc-owner .hc-cmd').length === 1 && c.querySelector('.hc-notfix').textContent.includes('Not fixable here') && c.querySelector('.hc-owner').textContent.includes('KAgent never runs them'); })()""")
    results[f"{t}: a cause with only commands has no Fix button; the root command is marked"] = await page.js("""(() => { const c = document.querySelector('.hc-card[data-id="disk:pkgcache"]'); return !c.querySelector('.hc-fix') && c.querySelector('.hc-root').textContent === 'needs root'; })()""")
    results[f"{t}: what could not be read is listed with its reason under Not available here"] = await page.js("document.querySelector('.hc-unavailable').textContent.includes('containers') && document.querySelector('.hc-unavailable').textContent.includes('no container tool')")
    await page.shot(f"cards-{theme}")
    # --- Copy
    await page.js("window.__copied = []; Object.defineProperty(navigator, 'clipboard', {value: {writeText: (t) => { window.__copied.push(t); return Promise.resolve(); }}, configurable: true})")
    await page.js("document.querySelector('.hc-card[data-id=\"crash:jcef_helper\"] .hc-copy').click()")
    await page.until("document.querySelector('.hc-card[data-id=\"crash:jcef_helper\"] .hc-copy').textContent === 'Copied'", "the Copied label")
    results[f"{t}: Copy puts the exact command on the clipboard"] = await page.js("window.__copied") == [ROOTCMD]
    # --- Fix: the call asks first (the card is the daemon's); the result and the re-check come back
    await env.open(theme, hash=HASH, health=REPORT, health_fix={"output": FIX_OUT, "after": AFTER})
    await page.until("!!document.querySelector('.sys-tabs')", "tabs")
    await page.js("document.querySelector('.sys-tabs [data-tab=health]').click()")
    await page.until("document.querySelectorAll('.hc-card').length === 3", "the report that was kept")
    results[f"{t}: the last report is shown when the tab opens, without a scan"] = "POST /api/health/scan" not in calls()
    await page.js("document.querySelector('.hc-card[data-id=\"crash:jcef_helper\"] .hc-fix').click()")
    await page.until("!!document.querySelector('.hc-card[data-id=\"crash:jcef_helper\"] .hc-result') || document.querySelectorAll('.hc-card').length === 2", "the fix result")
    sent = [c for c in calls() if "/api/ui/tools/health/call" in c]
    results[f"{t}: Fix calls the health tool for exactly that cause (action fix, its id), once"] = sent == ['POST /api/ui/tools/health/call {"input": {"action": "fix", "id": "crash:jcef_helper"}}']
    await page.until("document.querySelectorAll('.hc-card').length === 2", "the re-checked report")
    results[f"{t}: after the fix the report is read again: the cause that is gone has no card"] = await page.js("[...document.querySelectorAll('.hc-card')].map(c => c.dataset.id).join()") == "ram:leftovers,disk:pkgcache"
    # --- nothing to fix
    await open_tab(env, theme, health=EMPTY)
    results[f"{t}: a clean scan says Nothing to fix"] = await page.js("document.querySelector('.hc-clean').textContent.includes('Nothing to fix')") and await page.js("document.querySelectorAll('.hc-card').length") == 0
    # --- the Overview tab comes back
    await page.js("document.querySelector('.sys-tabs [data-tab=overview]').click()")
    await page.until("!!document.querySelector('.doctor') && !document.querySelector('.hc')", "Overview again")
    results[f"{t}: Overview shows the Doctor card again and the tab is not kept in the page"] = True


async def narrow(env, results, theme):
    page = env.page
    t = f"{theme} 700x500"
    await env.size(700, 500)
    await open_tab(env, theme, health=REPORT)
    await page.until("document.querySelectorAll('.hc-card').length === 3", "the cards at 700x500")
    results[f"{t}: no horizontal scroll, the long commands wrap"] = await page.js("document.documentElement.scrollWidth <= innerWidth && [...document.querySelectorAll('.hc-cmd pre')].every(p => p.scrollWidth <= p.clientWidth + 1)")
    await page.shot(f"narrow-{theme}")
    await env.size(1200, 820)


async def main():
    results = {}
    async with Env("kagent-health", "/tmp/kagent-v003-health-shots") as env:
        for theme in ("dark", "light"):
            await checks(env, results, theme)
            await narrow(env, results, theme)
        errors = env.page.errors
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
