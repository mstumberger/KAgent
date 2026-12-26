#!/usr/bin/env python3
"""Health check (health.md section 5): the tab of System, the states, the cause cards, Copy, Fix and Scan again.

The mock and the page driver are picker_web_lib.py (its health routes). The Disk tab and the footprint card of Overview (health.md section 7, footprint.md) are in the same file. Dark and light at 1200x820, and 700x500; screenshots go to
/tmp/kagent-v003-health-shots/. Run from the repo root with KAGENT_DIST set to a build of web/ (`npx vite build --outDir <dir>`)."""
import tempfile
import asyncio, json, sys, time
from picker_web_lib import Env, calls, dd_set, report
import footprint_web_mock  # answers /api/footprint/growth for the card of Overview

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


async def call_seen(pred, what, seconds=10):
    """Wait until the mock has recorded calls for which `pred(calls())` holds: a click returns before its request has reached the mock, and under load that takes long."""
    end = time.time() + seconds
    while time.time() < end:
        if pred(calls()):
            return
        await asyncio.sleep(0.1)
    raise RuntimeError(f"timeout: {what}: {calls()[-5:]}")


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
    await page.until("!!document.querySelector('.hc-clean')", "the clean state")
    results[f"{t}: a clean scan says Nothing to fix"] = await page.js("document.querySelector('.hc-clean').textContent.includes('Nothing to fix')") and await page.js("document.querySelectorAll('.hc-card').length") == 0
    # --- the Overview tab comes back
    await page.js("document.querySelector('.sys-tabs [data-tab=overview]').click()")
    await page.until("!!document.querySelector('.doctor') && !document.querySelector('.hc')", "Overview again")
    results[f"{t}: Overview shows the Doctor card again and the tab is not kept in the page"] = True


def node(name, path, bytes_, children=(), dir_=True, files=1):
    return {"name": name, "path": path, "bytes": bytes_, "files": files, "dir": dir_, "children": list(children)}


H = "/home/me"
USAGE = {"root": H, "entries": 123456, "unreadable": 2, "skipped": [{"path": H + "/mnt", "reason": "another file system"}], "skippedCount": 1, "partial": False, "tookMs": 8400,
         "tree": node("me", H, 9_000_000_000, [
             node("Videos", H + "/Videos", 6_000_000_000, [node("2024", H + "/Videos/2024", 4_000_000_000, [node("a.mkv", H + "/Videos/2024/a.mkv", 4_000_000_000, dir_=False)]), node("b.mkv", H + "/Videos/b.mkv", 2_000_000_000, dir_=False)]),
             node(".cache", H + "/.cache", 2_000_000_000, [node("pip", H + "/.cache/pip", 1_500_000_000)]),
             node("Documents", H + "/Documents", 1_000_000_000)]),
         "topDirs": [{"path": H + "/Videos", "bytes": 6_000_000_000}, {"path": H + "/Videos/2024", "bytes": 4_000_000_000}, {"path": H + "/.cache", "bytes": 2_000_000_000}],
         "topFiles": [{"path": H + "/Videos/2024/a.mkv", "bytes": 4_000_000_000}, {"path": H + "/Videos/b.mkv", "bytes": 2_000_000_000}]}
FS = [{"source": "/dev/nvme0n1p2", "fstype": "ext4", "mount": "/", "size": 983_198_846_976, "used": 796_482_134_016, "avail": 144_144_580_608, "usedPct": 85},
      {"source": "/dev/nvme0n1p1", "fstype": "vfat", "mount": "/boot/efi", "size": 535_805_952, "used": 6_434_816, "avail": 529_371_136, "usedPct": 2},
      {"source": "/dev/sdb1", "fstype": "ext4", "mount": "/data", "size": 1_000_000_000_000, "used": 970_000_000_000, "avail": 30_000_000_000, "usedPct": 97}]
DISK = {"home": H, "filesystems": FS, "usage": USAGE}
DISK_REPORT = {**REPORT, "causes": [CRASH, RAM, PKG, {**PKG, "id": "disk:trash", "title": "Trash 3.0 GB", "bytes": 3_000_000_000, "actions": [{"kind": "owner_command", "commands": [{"text": "gio trash --empty", "root": False, "why": "empties the trash"}]}]}]}


async def open_disk(env, theme, **cfg):
    await env.open(theme, hash=HASH, **cfg)
    await env.page.until("!!document.querySelector('.sys-tabs')", "the System tabs")
    await env.page.js("document.querySelector('.sys-tabs [data-tab=disk]').click()")
    await env.page.until("!!document.querySelector('.dk-fs')", "the Disk tab")


async def disk_checks(env, results, theme):
    page = env.page
    t = f"{theme} 1200x820 disk"
    await env.size(1200, 820)
    # --- never scanned: the file systems, the explanation, the button
    await open_disk(env, theme, disk=DISK, health=DISK_REPORT)
    await page.until("document.querySelectorAll('.dk-fs-row').length === 3", "the file systems")
    results[f"{t}: the tabs are Overview, Health check and Disk (no new sidebar entry)"] = await page.js("[...document.querySelectorAll('.sys-tabs button')].map(b => b.dataset.tab).join()") == "overview,health,disk"
    results[f"{t}: a bar per file system with its mount, used of size, free and percent; a nearly full one is marked"] = await page.js("""(() => { const r = document.querySelector('.dk-fs-row[data-mount="/"]'); const full = document.querySelector('.dk-fs-row[data-mount="/data"] .dk-bar'); return r.textContent.includes('796.5 GB of 983.2 GB') && r.textContent.includes('(85%)') && r.querySelector('.dk-bar > i').style.width === '85%' && full.classList.contains('dk-full') && document.querySelector('.dk-fs-row[data-mount="/boot/efi"]') !== null; })()""")
    results[f"{t}: never scanned: an explanation that the scan only reads, and the button"] = await page.js("document.querySelector('.dk-never').textContent.includes('only reads')") and await page.js("document.querySelector('.dk-scan').textContent") == "Scan the home folder"
    # --- scan: progress, then the result
    await page.js("document.querySelector('.dk-scan').click()")
    await page.until("!!document.querySelector('.dk-prog')", "the progress")
    results[f"{t}: the scan is one POST; progress shows entries and size, and Cancel replaces the button"] = calls().count('POST /api/disk/scan {}') == 1 and await page.js("document.querySelector('.dk-prog').textContent.includes('entries') && !!document.querySelector('.dk-cancel') && !document.querySelector('.dk-scan')")
    await page.until("document.querySelectorAll('.dk-rect').length === 3", "the treemap")
    results[f"{t}: the result is a treemap with a rectangle per child, in plain SVG, larger folders larger"] = await page.js("""(() => { const r = [...document.querySelectorAll('.dk-rect')].map(g => ({p: g.dataset.path, w: +g.querySelector('rect').getAttribute('width') * +g.querySelector('rect').getAttribute('height')})); const v = r.find(x => x.p.endsWith('/Videos')), c = r.find(x => x.p.endsWith('/.cache')); return v.w > c.w && !document.querySelector('canvas'); })()""")
    results[f"{t}: the largest folders and files are listed with sizes relative to the scanned folder"] = await page.js("""[document.querySelector('.dk-dirs li').textContent.includes('Videos'), document.querySelector('.dk-dirs li b').textContent === '6.0 GB', document.querySelector('.dk-files li code').textContent === 'Videos/2024/a.mkv'].every(Boolean)""")
    results[f"{t}: the note names what was skipped and says nothing is deleted from this view"] = await page.js("""(() => { const n = document.querySelector('.dk-note').textContent; return n.includes('2 folders could not be read') && n.includes('Skipped: 1') && n.includes('Nothing is deleted from this view'); })()""")
    await page.shot(f"disk-{theme}")
    # --- zoom in and out
    await page.js("document.querySelector('.dk-rect[data-path$=\"/Videos\"]').dispatchEvent(new MouseEvent('click', {bubbles: true}))")
    await page.until("document.querySelectorAll('.dk-crumb').length === 2", "the zoom")
    results[f"{t}: a click on a folder zooms in: a breadcrumb, and the rectangles are its children"] = await page.js("[...document.querySelectorAll('.dk-rect')].map(g => g.dataset.path.split('/').pop()).sort().join()") == "2024,b.mkv" and await page.js("document.querySelector('.dk-total').textContent.includes('6.0 GB')")
    await page.js("document.querySelectorAll('.dk-crumb')[0].click()")
    await page.until("document.querySelectorAll('.dk-rect').length === 3", "zoomed out")
    results[f"{t}: the first breadcrumb zooms out"] = True
    # --- Open in the file manager and Copy path; no delete anywhere in the usage view
    await page.js("window.__copied = []; Object.defineProperty(navigator, 'clipboard', {value: {writeText: (t) => { window.__copied.push(t); return Promise.resolve(); }}, configurable: true})")
    await page.js("document.querySelector('.dk-dirs li .dk-open').click()")
    await page.js("document.querySelector('.dk-dirs li .dk-copy').click()")
    await call_seen(lambda c: 'POST /api/disk/open {"path": "/home/me/Videos"}' in c, "the open POST")
    await page.until("document.querySelector('.dk-dirs li .dk-copy').textContent === 'Copied'", "Copied")
    results[f"{t}: Open in the file manager posts the folder; Copy path copies it"] = 'POST /api/disk/open {"path": "/home/me/Videos"}' in calls() and await page.js("window.__copied") == [H + "/Videos"]
    results[f"{t}: the usage view has no delete, remove or trash button; cleanup is only the groups below"] = await page.js("""[...document.querySelectorAll('.dk > :not(.dk-free):not(.dk-cleanup) button, .dk-lists button, .dk-sel button')].every(b => !/delete|remove|trash|clean/i.test(b.textContent))""")
    # --- what can be freed: the disk groups only, each with the health card
    await page.until("document.querySelectorAll('.dk-free .hc-card').length === 3", "the groups that free space")
    results[f"{t}: what can be freed lists the groups of the health report that free space (disk, RAM leftovers; not the crash group) with their total"] = await page.js("[...document.querySelectorAll('.dk-free .hc-card')].map(c => c.dataset.id).join()") == "ram:leftovers,disk:pkgcache,disk:trash" and await page.js("document.querySelector('.dk-free-total').textContent.includes('5.1 GB in 3 groups') && document.querySelector('.dk-free-total').textContent.includes('asks before')")
    results[f"{t}: a group's commands are the health card's (Copy), and there is no clean-all button"] = await page.js("!!document.querySelector('.dk-free .hc-copy') && ![...document.querySelectorAll('.dk-free button')].some(b => /all/i.test(b.textContent))")
    await page.shot(f"disk-free-{theme}")
    # --- Scan again, and Cancel
    await open_disk(env, theme, disk=DISK, disk_polls=50)
    await page.js("document.querySelector('.dk-scan').click()")
    await page.until("!!document.querySelector('.dk-cancel')", "Cancel")
    await page.js("document.querySelector('.dk-cancel').click()")
    await page.until("!!document.querySelector('.dk-rect')", "the partial result")
    results[f"{t}: Cancel is one DELETE and keeps what was read"] = calls().count("DELETE /api/disk/scan") == 1
    # --- nothing found yet to free, a failed scan, a machine where df is missing
    await open_disk(env, theme, disk={**DISK, "fail": "cannot read /home/me: permission denied"}, health=None)
    await page.until("!!document.querySelector('.dk-free-never')", "the free section before a health scan")
    await page.js("document.querySelector('.dk-scan').click()")
    await page.until("!!document.querySelector('.dk-error')", "the failure")
    results[f"{t}: a failed scan says why; the free section offers the health scan"] = await page.js("document.querySelector('.dk-error').textContent.includes('permission denied')") and await page.js("document.querySelector('.dk-find').textContent") == "Find what can be freed"
    await page.js("document.querySelector('.dk-find').click()")
    await call_seen(lambda c: "POST /api/health/scan" in c, "the health scan POST")
    results[f"{t}: Find what can be freed runs the health scan (one POST)"] = calls().count("POST /api/health/scan") == 1
    await open_disk(env, theme, disk={"home": H, "filesystems": None, "unavailable": "df is not installed"}, health=EMPTY)
    await page.until("!!document.querySelector('.dk-fs')", "the card")
    results[f"{t}: df missing: not available here, with the reason; the scan still offered"] = await page.js("document.querySelector('.dk-fs').textContent.includes('Not available here: df is not installed') && !!document.querySelector('.dk-scan')")
    await page.until("!!document.querySelector('.dk-free-none')", "nothing to free")
    # --- the footprint card of Overview and the unit update
    await env.open(theme, hash=HASH, disk=DISK)
    await page.until("!!document.querySelector('.footprint .fp-row')", "the footprint card")
    results[f"{t}: Overview shows what KAgent costs against the budgets, and the unit that can be updated with the lines it would add"] = await page.js("""(() => { const f = document.querySelector('.footprint'); return document.querySelectorAll('.fp-row').length === 3 && f.textContent.includes('43 MB') && f.querySelector('.fp-lines').textContent.includes('MemoryHigh=1G') && f.querySelector('.fp-update').textContent === 'Update the unit'; })()""")
    await page.shot(f"footprint-{theme}")
    await page.js("document.querySelector('.fp-update').click()")
    await page.until("!!document.querySelector('.fp-done')", "the unit update")
    results[f"{t}: Update the unit is one POST (the owner's click), says the limits apply at the next start, and the button is gone"] = calls().count("POST /api/footprint/unit") == 1 and await page.js("document.querySelector('.fp-done').textContent.includes('next start') && !document.querySelector('.fp-update')")


WEEKLY_DONE = {"weekly": {"enabled": True, "day": "friday", "hour": 7, "crashesPerWeek": 5, "failedUnits": 1, "diskFreePercent": 10, "journalErrorsPerDay": 200, "cleanOwnTemp": True},
               "task": {"id": "task_health_weekly", "enabled": True, "nextRun": "2026-12-04T07:00:00+01:00", "lastRun": "2026-11-27T07:00:00+01:00", "lastStatus": "ok", "lastResult": "2 things need a look: 3 crashes of x in 7 days; 1 failed unit", "running": False},
               "trend": [{"id": "units", "text": "2 failed units", "change": "worse", "since": 1795000000}, {"id": "crash:x", "text": "3 crashes of x in 7 days", "change": "gone", "since": 1795000000}]}


async def weekly_checks(env, results, theme):
    page = env.page
    t = f"{theme} 1200x820 weekly"
    await env.size(1200, 820)
    # --- off by default: Sunday 10:00, the default limits, never run
    await open_tab(env, theme, health=REPORT)
    await page.until("!!document.querySelector('.hc-weekly .wk-enabled')", "the Weekly check card")
    # The card and the report come in their own requests: the card can be there before the cause cards it is compared with.
    await page.until("document.querySelectorAll('.hc-card').length === 3", "the cause cards under the Weekly check card")
    state = await page.js("""(() => { const c = document.querySelector('.hc-weekly'); return {on: c.querySelector('.wk-enabled').checked, day: c.querySelector('.wk-day .dd-value').textContent, hour: c.querySelector('.wk-hour .dd-value').textContent, nums: [...c.querySelectorAll('.wk-num')].map(i => i.dataset.key + '=' + i.value).join(), clean: c.querySelector('.wk-clean').checked, last: c.querySelector('.wk-last').textContent, next: !!c.querySelector('.wk-next'), runDisabled: c.querySelector('.wk-run').disabled}; })()""")
    results[f"{t}: the card is above the causes, off, Sunday 10:00, the default limits, cleaning on, never run"] = state == {"on": False, "day": "Sunday", "hour": "10:00", "nums": "crashesPerWeek=3,failedUnits=1,diskFreePercent=10,journalErrorsPerDay=200", "clean": True, "last": "Never runRun now", "next": False, "runDisabled": False} and await page.js("document.querySelector('.wk-trend-empty').textContent") == "No history yet" and await page.js("document.querySelector('.hc-weekly').compareDocumentPosition(document.querySelector('.hc-card')) & Node.DOCUMENT_POSITION_FOLLOWING") > 0
    # --- the switch: one PUT, then the next run is shown
    await page.js("document.querySelector('.wk-enabled').click()")
    await page.until("!!document.querySelector('.wk-next')", "the next run")
    results[f"{t}: the switch is one PUT with that key, and the next run is shown"] = [c for c in calls() if "/api/health/weekly" in c] == ['PUT /api/health/weekly {"enabled": true}'] and "Next:" in await page.js("document.querySelector('.wk-next').textContent")
    # --- the day and the hour
    await dd_set(page, ".wk-day .dd-trigger", "friday")
    await page.until("document.querySelector('.wk-day .dd-value').textContent === 'Friday'", "Friday")
    await dd_set(page, ".wk-hour .dd-trigger", "7")
    await page.until("document.querySelector('.wk-hour .dd-value').textContent === '07:00'", "07:00")
    results[f"{t}: the day and the hour are one PUT each (the hour is a number)"] = [c for c in calls() if "/api/health/weekly" in c][1:] == ['PUT /api/health/weekly {"day": "friday"}', 'PUT /api/health/weekly {"hour": 7}']
    # --- a threshold is saved when the field is left; a value out of its range is refused under the field and the old value comes back
    set_num = """(key, v) => { const i = document.querySelector('.wk-num[data-key=' + key + ']'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, v); i.dispatchEvent(new Event('input', {bubbles: true})); i.dispatchEvent(new FocusEvent('focusout', {bubbles: true})); }"""
    await page.js(f"({set_num})('crashesPerWeek', '5')")
    await call_seen(lambda c: c and c[-1] == 'PUT /api/health/weekly {"crashesPerWeek": 5}', "the limit's PUT")
    await page.until("document.querySelector('.wk-num[data-key=crashesPerWeek]').value === '5'", "the limit shown")
    results[f"{t}: a limit is one PUT when the field is left"] = calls()[-1] == 'PUT /api/health/weekly {"crashesPerWeek": 5}' and await page.js("document.querySelector('.wk-num[data-key=crashesPerWeek]').value") == "5"
    await page.js(f"({set_num})('diskFreePercent', '95')")
    await page.until("!!document.querySelector('.wk-error')", "the refusal")
    results[f"{t}: a value out of its range shows the daemon's sentence under the field, and the old value stays"] = await page.js("document.querySelector('.wk-error').textContent.includes('must be between 1 and 90') && document.querySelector('.wk-num[data-key=diskFreePercent]').value === '10'")
    # The refusal is a 400 the browser logs as a console error: it was asked for.
    env.page.errors[:] = [e for e in env.page.errors if "400 (Bad Request)" not in e]
    await page.js("document.querySelector('.wk-clean').click()")
    await call_seen(lambda c: c and c[-1] == 'PUT /api/health/weekly {"cleanOwnTemp": false}', "the cleaning PUT")
    results[f"{t}: the cleaning checkbox is one PUT"] = calls()[-1] == 'PUT /api/health/weekly {"cleanOwnTemp": false}'
    # --- the last run and Run now
    await open_tab(env, theme, health=REPORT, weekly=json.loads(json.dumps(WEEKLY_DONE)))
    await page.until("!!document.querySelector('.wk-status')", "the last run")
    results[f"{t}: the last run shows its status and result line"] = await page.js("document.querySelector('.wk-status').textContent") == "ok" and "1 failed unit" in await page.js("document.querySelector('.wk-result').textContent")
    results[f"{t}: the trend lists each item with its change and since when"] = await page.js("[...document.querySelectorAll('.wk-trend-item')].map(i => i.dataset.change + ':' + /since/.test(i.textContent)).join()") == "worse:true,gone:true"
    await page.shot(f"weekly-{theme}")
    await page.js("document.querySelector('.wk-run').click()")
    await page.until("document.querySelector('.wk-run').textContent === 'Running...'", "the running state")
    results[f"{t}: Run now is one POST and the button says Running... and is disabled"] = calls().count("POST /api/health/weekly/run") == 1 and await page.js("document.querySelector('.wk-run').disabled")
    # --- narrow: no horizontal scroll
    await env.size(700, 500)
    await open_tab(env, theme, health=REPORT, weekly=json.loads(json.dumps(WEEKLY_DONE)))
    await page.until("!!document.querySelector('.wk-num')", "the card at 700x500")
    results[f"{theme} 700x500 weekly: the card has no horizontal scroll"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"weekly-narrow-{theme}")
    await env.size(1200, 820)


async def narrow(env, results, theme):
    page = env.page
    t = f"{theme} 700x500"
    await env.size(700, 500)
    await open_tab(env, theme, health=REPORT)
    await page.until("document.querySelectorAll('.hc-card').length === 3", "the cards at 700x500")
    results[f"{t}: no horizontal scroll, the long commands wrap"] = await page.js("document.documentElement.scrollWidth <= innerWidth && [...document.querySelectorAll('.hc-cmd pre')].every(p => p.scrollWidth <= p.clientWidth + 1)")
    await page.shot(f"narrow-{theme}")
    await open_disk(env, theme, disk=DISK, health=DISK_REPORT)
    await page.js("document.querySelector('.dk-scan').click()")
    await page.until("document.querySelectorAll('.dk-rect').length === 3", "the treemap at 700x500")
    results[f"{t}: the Disk tab has no horizontal scroll with a result and the groups"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"narrow-disk-{theme}")
    await env.size(1200, 820)


async def main():
    results = {}
    async with Env("kagent-health", tempfile.gettempdir() + "/kagent-v003-health-shots") as env:
        for theme in ("dark", "light"):
            await checks(env, results, theme)
            await narrow(env, results, theme)
            await disk_checks(env, results, theme)
            await weekly_checks(env, results, theme)
        errors = env.page.errors
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
