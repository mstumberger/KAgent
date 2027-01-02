"""Showcase scenes of the areas Window and look, Settings and safety, The machine and Network: notices as toasts, the allow list of
commands, the health check, the Disk page and the network guard (against a pretend router on an invented network)."""
import asyncio, json, time
from showcase import borrow, scene

allow, _ = borrow("test-allowlist-web.py")
health, _ = borrow("test-health-web.py")
net, _ = borrow("network_web_lib.py")
NET_ROUTES = [net.route]
footprint, FOOTPRINT_ROUTES = borrow("footprint_web_mock.py")
AT = "2026-12-22T{:02d}:00:00Z"
HOME = "/home/alex"

# ---- notices as toasts over a conversation
TOAST_CHAT = [{"role": "user", "content": "Summarise the news of my watchlist."},
              {"role": "assistant", "content": "Gemini is out of quota for now, so Claude answers this one. Two items moved: the chip maker fell 4 percent on the export news, the index is flat."}]


def notice(text, key, kind, level):
    return {"type": "notice", "level": level, "text": text, "key": key, "kind": kind}


async def toasts(page):
    await page.until("!!document.querySelector('.sb-list')", "the window")
    for ev in (notice("gemini::models/gemini-3.8-flash is out of quota - answering with anthropic::claude-haiku-4-5", "provider:gemini:quota", "error", "error"),
               notice("Ollama is reachable again", "provider:ollama:down", "recovery", "info")):
        await page.js(f"window.__emit({json.dumps(ev)})")
        await asyncio.sleep(0.3)


# ---- the allow list of the shell tool
def lit(v):
    return {"kind": "literal", "value": v}


def entry(i, program, args, words, uses, rest=None, note="", source="owner"):
    return {"id": f"al_{i}", "program": program, "args": args, "rest": rest, "note": note, "source": source, "addedAt": "2026-12-10T10:00:00Z", "uses": uses,
            "lastUsed": "2026-12-22T09:00:00Z" if uses else None, "words": words, "active": True, "refused": None}


def allowed():
    allow.MOCK["view"] = {
        "entries": [entry(1, "/usr/bin/git", [lit("status")], "git (/usr/bin/git) status", 41),
                    entry(2, "/usr/bin/df", [lit("-h")], "df (/usr/bin/df) -h", 17, note="disk space"),
                    entry(3, "/usr/bin/systemctl", [lit("--user"), lit("status")], "systemctl (/usr/bin/systemctl) --user status <a name>", 6,
                          rest={"pattern": {"kind": "name"}, "max": 1}, source="card"),
                    entry(4, "/usr/bin/journalctl", [lit("--user"), {"kind": "oneOf", "values": ["-b", "-e"]}], "journalctl (/usr/bin/journalctl) --user one of -b -e", 3, source="migrated")],
        "notCarried": [{"tool": "shell", "prefix": "python3 manage.py", "reason": "python3 is an interpreter: it runs any text as code"}],
        "migratedAt": "2026-12-05T10:00:00Z"}


async def to_allowed(page):
    await page.until(f"!!{allow.CARD}", "the Allowed commands card")
    await page.js(f"{allow.CARD}.scrollIntoView({{block: 'start'}})")


# ---- the security checks of the owner's own things: one invented folder and what the check of its file names found
FOLDER = {"id": "t_0a1b2c3d", "kind": "repo", "value": HOME + "/projects/website", "label": "Website", "proof": {"state": "proven", "at": 1798588800, "how": "registered"},
          "lastRun": {"id": "r_1", "at": 1798588800, "state": "done", "checks": [{"check": "inventory", "outcome": "ran", "note": "214 tracked files"}]}}


def found(i, where):
    return {"id": f"f_{i}", "target": FOLDER["id"], "severity": "medium", "title": "a key or secrets file is tracked in git", "where": where, "state": "open",
            "caveat": "Found by the file name. The file was not opened, so it may hold nothing secret.",
            "fix": "Take it out of git, keep it out with .gitignore, and change the key or password it holds: the history keeps the old one.",
            "evidence": [{"sha256": f"{i}" * 64, "role": "proof", "size": len(where)}], "retests": [], "retestsTotal": 0}


def security(method, path, body):
    if method == "GET" and path == "/api/seccheck":
        return 200, {"revision": "r1", "enabled": True, "cloudReports": False, "changedOutside": False, "targets": [FOLDER],
                     "checks": [{"id": "inventory", "kinds": ["repo"], "title": "List tracked files"}], "trusted": [], "thisPc": {"on": False, "trustedPrograms": []},
                     "notChecked": ["no stage has built a check of the contents and history of files, of packages, of sites or of servers yet"]}
    if method == "GET" and path == "/api/seccheck/findings":
        return 200, {"findings": [found(1, ".env"), found(2, "deploy/server.pem")]}
    return None


async def to_findings(page):
    await page.until("document.querySelectorAll('.sc-finding').length === 2", "the findings")
    await page.js("document.querySelector('.sc-finding').closest('.ui-card').scrollIntoView({block: 'start'})")


# ---- the health check and the Disk page, with this file's invented home
def mine(value):
    return json.loads(json.dumps(value).replace("/home/me", HOME).replace('"me"', '"alex"'))


def open_tab(tab, ready):
    async def go(page):
        await page.until("!!document.querySelector('.sys-tabs')", "the System tabs")
        await page.js(f"document.querySelector('.sys-tabs [data-tab={tab}]').click()")
        await page.until(f"!!document.querySelector('{ready}')", f"the {tab} tab")
    return go


async def scan_home(page):
    await open_tab("disk", ".dk-fs")(page)
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent.trim() === 'Scan the home folder').click()")
    await page.until("document.body.innerText.includes('Videos')", "the usage of the home folder", seconds=15)
    await page.js("document.querySelector('.dk-fs').closest('section, .ui-card')?.nextElementSibling?.scrollIntoView({block: 'start'})")


# ---- the network guard: a pretend router on an invented network
NOW = int(time.time())


def dev(i, name):
    return {"ip": f"10.0.0.{i}", "mac": f"02:00:00:00:00:{i:02X}", "hostname": name, "firstSeen": NOW - 86400 * 9, "lastSeen": NOW - 120 * i}


def alert(i, rule, title, evidence, sev="high"):
    ts = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(NOW - 3600 * i))
    return {"id": f"a{i}", "ts": ts, "lastSeen": ts, "count": 2, "rule": rule, "severity": sev, "status": "open", "title": title, "cause": "", "evidence": [{"kind": "text", "text": evidence}], "proposal": ""}


def guard():
    net.ng.reset()
    net.nc.reset()
    net.fresh(cfg=dict(net.CFG, host="10.0.0.1", fingerprint="3F:91:0C:5A"),
              devices=[dev(2, "nas"), dev(5, "smart-tv"), dev(7, "laptop"), dev(9, "phone")],
              alerts=[alert(1, "guard-mining-port", "Mining traffic from smart-tv", "device 10.0.0.5 to 203.0.113.9:3333"),
                      alert(3, "flow-upload", "Big upload from laptop at night", "10.0.0.7 sent 4.2 GB to 198.51.100.20", "review")],
              rates=net.RATES, lists={"trusted": [{"value": "10.0.0.2", "note": "nas"}], "neverBlock": [{"value": "10.0.0.1", "note": "the router"}], "neverQuarantine": []})


async def to_guard(page):
    await page.until("!!document.querySelector('.network [data-card=threats]')", "the Network view")
    await page.js("document.querySelector('.network [data-card=threats]').scrollIntoView({block: 'start'})")


SCENES = [
    scene("window-widget-toasts-1", "out of quota", ready=".sb-list", after=toasts, sessions={"s1": {"title": "Market news", "updatedAt": AT.format(9)}}, messages={"s1": TOAST_CHAT}),
    scene("allow-list-root-1", "Allowed commands", hash="&view=settings&section=tools", before=allowed, after=to_allowed, handlers=[allow.allow_route]),
    scene("health-disk-1", "Package cache", hash="&view=system", after=open_tab("health", ".hc-card"), handlers=FOOTPRINT_ROUTES, sidebar=False,
          health=mine(health.REPORT)),
    scene("health-disk-2", "Videos", hash="&view=system", after=scan_home, handlers=FOOTPRINT_ROUTES, sidebar=False, disk=mine(health.DISK),
          disk_polls=0, dupes={}, health=mine(health.REPORT)),
    scene("network-guard-1", "Mining traffic from smart-tv", hash="&view=network", before=guard, after=to_guard, handlers=NET_ROUTES, sidebar=False),
    scene("security-checks-1", "A key or secrets file is tracked in git", hash="&view=settings&section=security-checks", after=to_findings, handlers=[security]),
]
