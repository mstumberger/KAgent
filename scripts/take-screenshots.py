#!/usr/bin/env python3
"""The screenshots of the README: docs/images/*.png, taken in headless Chrome from the real window against the mocked API.

The mock and the page driver are picker_web_lib.py (the web test suites use it too). Everything shown is invented: the owner
is Alex, the machine is workstation, the projects are website and api-server. The dark theme, 1200x820 unless noted.
Writes only to docs/images/. Run from the repo root with a build of the window somewhere that is not the owner's web/dist:

    (cd web && npx vite build --outDir /tmp/kagent-dist)
    KAGENT_DIST=/tmp/kagent-dist python3 scripts/take-screenshots.py

A test daemon on a free port and a temporary home answers the few routes the mock leaves out; the owner's daemon on 7878 is never touched.

    KAGENT_DIST=/tmp/kagent-dist python3 scripts/take-screenshots.py --showcase

takes the pictures of Settings -> What's new instead (scripts/showcase/: web/public/whats-new/<id>-<n>.png, 1000x680, 256 colours, against
the stand-in of the daemon; KAGENT_SHOTS names a few).

    KAGENT_DIST=/tmp/kagent-dist python3 scripts/take-screenshots.py --views

takes the README's pictures of the other views (scripts/showcase/readme.py: Alerts, the ticket board, Time, System with Health and Disk,
Network, Security checks) into docs/images/ at 1200x820, also against the stand-in: no daemon is built or started for them."""
import tempfile
import argparse, asyncio, base64, importlib.util, json, os, shutil, subprocess, sys
from datetime import datetime, timedelta, timezone
import picker_web_lib as lib
from picker_web_lib import FAKE_LIVE, Env, report

OUT = os.path.join(os.getcwd(), "docs", "images")
# KAGENT_SHOTS=tickets-plan,runs takes only these (the other files of docs/images stay as they are).
ONLY = {n for n in os.environ.get("KAGENT_SHOTS", "").split(",") if n}
TMP = tempfile.gettempdir() + "/kagent-shots-work"
NOW = datetime.now(timezone.utc)
ago = lambda **kw: (NOW - timedelta(**kw)).strftime("%Y-%m-%dT%H:%M:%SZ")
WEB, API = "/home/alex/projects/website", "/home/alex/projects/api-server"
MODEL = "anthropic::claude-opus-4-6"

# ---- the chat: a disk question with a tool card, a todo list and a background command
CALL = {"id": "c1", "name": "disk_usage", "input": {"path": "/var"}}
HISTORY = [
    {"role": "user", "content": "The disk on workstation is almost full. What is using it?", "via": "text"},
    {"role": "assistant", "content": "I will look at the biggest folders under /var first.", "toolCalls": [CALL]},
    {"role": "tool", "toolCallId": "c1", "toolName": "disk_usage", "isError": False,
     "content": "/var/lib/docker   41.2 GB\n/var/log/journal   9.8 GB\n/var/cache/apt     3.1 GB\n/var/lib/flatpak   2.4 GB"},
    {"role": "assistant", "content": "The disk is 93% full. Docker images take 41 GB, the journal 9.8 GB.\n\n"
     "- `docker system prune` frees the unused images.\n"
     "- The journal can be limited to 2 GB. That is a change, so I will ask first.\n\n"
     "Which one do you want to start with?"},
]
TODO = [{"content": "Find what uses the disk", "status": "completed", "priority": "high"},
        {"content": "Show what docker prune would remove", "status": "in_progress", "priority": "medium"},
        {"content": "Limit the journal to 2 GB", "status": "pending", "priority": "medium"}]
TASKS = [{"id": "bg1", "sessionId": "s1", "command": "du -xh --max-depth=2 /var | sort -h | tail", "status": "done", "exitCode": 0,
          "startedAt": ago(minutes=3), "seconds": 12, "outputFile": "/tmp/x"}]
CHAT = dict(sessions={"s1": {"title": "Free the disk", "updatedAt": ago(minutes=1), "model": MODEL, "todo": TODO},
                      "s2": {"title": "Slow boot", "updatedAt": ago(hours=3)}, "s3": {"title": "Wi-Fi drops at night", "updatedAt": ago(days=1)}},
            messages={"s1": HISTORY}, tasks={"s1": TASKS}, outputs={"bg1": "41.2G /var/lib/docker\n9.8G /var/log/journal\n"})

VOICE = dict(CHAT, messages={"s1": [
    {"role": "user", "content": "How full is the disk?", "via": "voice"},
    {"role": "assistant", "content": "The root disk is 93 percent full. Docker images take most of it, 41 gigabytes."},
    {"role": "user", "content": "Show me what a prune would remove.", "via": "voice"},
    {"role": "assistant", "content": "Eleven unused images, about 18 gigabytes. Nothing is removed until you say yes."}]})

# ---- the sidebar: two projects with their conversations
SIDEBAR = dict(
    sessions={
        "s1": {"title": "Free the disk", "updatedAt": ago(minutes=2), "model": MODEL},
        "s2": {"title": "Why is the fan loud", "updatedAt": ago(hours=4)},
        "s3": {"title": "Add the health route", "updatedAt": ago(minutes=20), "project": API, "pinned": True},
        "s4": {"title": "Fix the contact form", "updatedAt": ago(minutes=9), "project": WEB},
        "s5": {"title": "Run the unit tests", "updatedAt": ago(hours=2), "project": WEB},
        "s7": {"title": "Rate limit the login", "updatedAt": ago(hours=6), "project": API},
    },
    messages={"s1": HISTORY}, dirs=[WEB, API], alerts=0,
    projects=[{"path": WEB, "name": "website", "agentsMd": True}, {"path": API, "name": "api-server", "agentsMd": False}])
# ---- the guide (docs/GUIDE.md): a ticket with its plan, and a run
PLAN = "## Plan\n1. Add a test for the contact form with an empty message.\n2. Show the error under the field.\n3. Run the form tests.\n\n- risk: low, only the form changes"
TICKET = {"key": "WE-7", "project": WEB, "title": "Fix the contact form", "description": "An empty message is sent without an error.", "state": "in_review", "priority": "medium",
          "labels": [], "parent": None, "links": [], "assignee": None, "doneWhen": ["the form shows an error for an empty message"], "notes": [], "kind": "project", "ready": True,
          "history": [{"at": ago(hours=2), "by": "owner", "what": "created"}], "createdAt": ago(hours=2), "updatedAt": ago(minutes=5)}
DESK = {"WE-7": {"key": "WE-7", "kind": "project", "phase": "planned", "round": 1, "reason": "", "planRun": "s1", "buildRun": None, "security": False, "securityPaths": [], "plan": PLAN,
                 "planHash": "h7", "stale": False, "autoPlan": True, "canPlan": True, "canGo": True, "planBlocked": None, "build": "single", "teamWorkflow": "team-ticket"}}
TICKETS = dict(tickets=[TICKET], ticket_projects=[{"id": "website-1", "path": WEB, "name": "website", "prefix": "WE", "count": 1}], ticket_desk=DESK,
               projects=[{"path": WEB, "name": "website", "agentsMd": True}], dirs={WEB}, sessions={"s1": {"title": "Fix the contact form", "updatedAt": ago(minutes=5), "project": WEB}})
STEPS = [{"id": "plan", "role": "planner", "worker": {"kind": "subagent", "profile": "planner"}, "model": None, "gate": "owner"},
         {"id": "build", "role": "implementer", "worker": {"kind": "subagent", "profile": "implementer"}, "model": None, "gate": None},
         {"id": "review", "role": "reviewer", "worker": {"kind": "subagent", "profile": "reviewer"}, "model": None, "gate": None},
         {"id": "wrap", "role": "orchestrator", "worker": None, "model": None, "gate": None}]


def run_task(id, title, state, **kw):
    t = {"id": id, "title": title, "description": title, "doneWhen": [f"{title} works"], "dependsOn": [], "files": [], "ticket": None, "kaTicket": None, "state": state, "round": 0,
         "extraRounds": 0, "accepted": False, "error": "", "rounds": [], "workers": [], "progress": [], "changedFiles": [], "startedAt": None, "endedAt": None}
    t.update(kw)
    return t


RUN = {"id": "run_a1", "title": "Add the health route", "workflow": "plan-implement-review", "project": API, "state": "working", "reason": "", "ticket": None,
       "goal": "Add the health route\nwith a test", "definition": {"name": "plan-implement-review", "description": "A planner splits the job, an implementer does each task, a reviewer checks it.", "steps": STEPS},
       "originSession": None, "runSession": "rs1", "planSummary": "Two tasks: the route, then its test.", "questions": [], "messages": [], "plannerSession": None, "rejections": 0, "report": "",
       "createdAt": ago(minutes=40), "updatedAt": ago(minutes=2),
       "tasks": [run_task("T1", "The route", "done", round=1, files=["src/health.rs"], changedFiles=["src/health.rs"],
                          rounds=[{"round": 1, "report": "Added the route; the build passes.", "verdict": "pass", "findings": []}],
                          workers=[{"role": "implementer", "session": "w1", "round": 1, "startedAt": ago(minutes=30), "endedAt": ago(minutes=20)}]),
                 run_task("T2", "Its test", "implementing", dependsOn=["T1"], round=1, workers=[{"role": "implementer", "session": "w2", "round": 1, "startedAt": ago(minutes=8), "endedAt": None}],
                          progress=[{"title": "write the test", "status": "in_progress"}, {"title": "run the tests", "status": "pending"}])]}
RUNS = dict(runs=[RUN], workflows=[{"name": "plan-implement-review", "description": RUN["definition"]["description"], "shipped": True, "steps": STEPS}], run_children={}, details={},
            sessions={"s1": {"title": "Chat", "updatedAt": ago(minutes=1), "project": API}}, projects=[{"path": API, "name": "api-server", "agentsMd": False}], dirs={API})


BASE_URLS = {"anthropic": "https://api.anthropic.com/v1", "gemini": "https://generativelanguage.googleapis.com/v1beta"}
SETTINGS = dict(sessions={"s1": {"title": "Free the disk", "updatedAt": ago(minutes=1)}}, baseUrls=BASE_URLS)
OWNER = "Alex"
CALS = [{"id": "primary", "name": "Personal", "color": "#4fb6c6", "writable": True},
        {"id": "family", "name": "Family", "color": "#f6bf26", "writable": True},
        {"id": "holidays", "name": "Public holidays", "color": "#0b8043", "writable": False},
        {"id": "work", "name": "Work", "color": "#d50000", "writable": True}]
REPORT = {"at": ago(hours=2), "sent": ["telegram", "spoken"],
          "text": "Good morning, Alex. Today, Friday:\n- 10:00 Dentist, at Main Street 1\n- 10:30 School play\nDentist and School play overlap from 10:30 to 11:00.\nLeave by 09:20 for Dentist."}


def calendar_view():
    return {"state": "connected", "account": OWNER, "calendars": [dict(c, on=c["id"] in ("primary", "family", "work")) for c in CALS],
            "hasClientSecret": True, "hasMapsKey": True, "lastReport": REPORT, "error": None}


_daemon = lib.daemon


def daemon(method, path, body=None):
    """The routes of the calendar and the Telegram card that the mock leaves to the daemon (the stand-in has neither)."""
    ok = lambda v: (200, json.dumps(v).encode(), "application/json")
    if path == "/api/calendar" and method == "GET":
        return ok(calendar_view())
    if path == "/api/telegram" and method == "GET":
        return ok({"enabled": True, "configured": True, "status": "polling", "botUsername": "workstation_bot", "paired": True, "chatId": 1,
                   "pairedAt": ago(days=3), "lastError": None, "pendingCode": None})
    return _daemon(method, path, body)


lib.daemon = daemon


def coders_route(method, path, body):
    """GET /api/coders for the guide: Claude Code and Codex found on this (invented) machine, the others not (the stand-in has no such route)."""
    if path != "/api/coders" or method != "GET":
        return None
    found = lambda t, label, version: {"tool": t, "label": label, "state": "installed", "installed": True, "path": f"/home/alex/.local/bin/{t}", "version": version, "installLink": "https://example.invalid", "reason": None}
    missing = lambda t, label: {"tool": t, "label": label, "state": "not_installed", "installed": False, "path": None, "version": None, "installLink": "https://example.invalid", "reason": None}
    profiles = [{"name": f"{t}-{m}", "description": f"{label}: {what}.", "builtIn": True, "source": "builtin", "tool": t, "mode": m, "model": "", "flags": [], "env": [], "skipPermissions": False}
                for t, label in (("claude", "Claude Code"), ("codex", "Codex")) for m, what in (("plan", "reads the project and answers; changes nothing"), ("edit", "edits files in the project folder and runs its tests and builds"))]
    return 200, {"tools": [found("claude", "Claude Code", "2.1.332 (Claude Code)"), missing("agy", "Antigravity"), missing("opencode", "OpenCode"), found("codex", "Codex", "codex-cli 0.1.0")],
                 "profiles": profiles, "invalid": [], "tables": {}, "skipSentence": "", "running": [], "defaultProfile": "claude-edit", "timeoutMin": 60}


lib.ROUTES.append(coders_route)


def local_view():
    """The Local models view as GET /api/local-models answers it: a 12 GB card with 9.5 GB free, two models installed."""
    shipped = json.load(open("config/local-models.json"))["models"]
    fits = {"qwen2.5:14b-instruct": "tight", "gemma3:12b": "tight", "llama3.2-vision:11b": "tight"}
    picks = {"llama3.1:8b": ["chat"], "gemma3:4b": ["vision"], "bge-m3": ["embedding"]}
    used = {"qwen2.5:7b-instruct": ["fallbackModel"], "gemma3:4b": ["visionModel"]}
    rec = []
    for e in shipped:
        have = e["id"] in used
        rec.append(dict(e, downloadable=e["engine"] == "ollama", fit=fits.get(e["id"], "fits"),
                        fitNote="2738 MB are in use by other programs at the moment" if e["vramMb"] > 9550 else None,
                        recommendedFor=picks.get(e["id"], []), installed=have, installedId=e["id"] if have else None,
                        ref=f"ollama::{e['id']}" if have else None, usedFor=used.get(e["id"], [])))
    gpu = {"name": "NVIDIA GeForce RTX 3060", "vramTotalMb": 12288, "vramFreeMb": 9550, "source": "nvidia-smi"}
    return {"ollama": {"reachable": True, "version": "0.9.1", "baseUrl": "http://127.0.0.1:11434"}, "gpu": gpu, "ramTotalMb": 64000,
            "installed": [{"id": i, "sizeMb": 3300, "jobs": [], "listed": True, "ref": f"ollama::{i}", "usedFor": u} for i, u in used.items()],
            "recommended": rec, "pulls": []}


def notice(text, key, kind, level="warn"):
    return {"type": "notice", "level": level, "text": text, "key": key, "kind": kind}


async def shot(page, name, clip=None):
    """A PNG of the page (or of `clip`, a box in CSS pixels) into the work folder; optimised into OUT at the end."""
    args = dict(format="png")
    if clip:
        args["clip"] = dict(x=clip[0], y=clip[1], width=clip[2], height=clip[3], scale=1)
    r = await page.send("Page.captureScreenshot", **args)
    open(f"{TMP}/{name}.png", "wb").write(base64.b64decode(r["data"]))


def optimise():
    """Smaller PNGs with what is installed: Pillow's quantizer when a file is over 300 KB."""
    from PIL import Image
    os.makedirs(OUT, exist_ok=True)
    for f in sorted(os.listdir(TMP)):
        src, dst = f"{TMP}/{f}", f"{OUT}/{f}"
        shutil.copy(src, dst)
        if os.path.getsize(dst) > 300 * 1024:
            Image.open(src).convert("RGB").quantize(colors=256, method=Image.Quantize.MEDIANCUT).save(dst, optimize=True)


async def main():
    shutil.rmtree(TMP, ignore_errors=True)
    os.makedirs(TMP)
    results = {}
    async with Env("kagent-shots", tempfile.gettempdir() + "/kagent-shots-tmp") as env:
        page = env.page
        await env.size(1200, 820)

        async def view(name, expect, hash="", query="", w=1200, h=820, ready=None, init=FAKE_LIVE, after=None, clip=None, **cfg):
            if ONLY and name not in ONLY:
                return
            await env.size(w, h)
            await env.open("dark", query=query, hash=hash, ready=ready, init=init, **cfg)
            if after:
                await after()
            await asyncio.sleep(0.6)
            results[f"{name}: {expect}"] = bool(await page.js(f"document.body.innerText.includes({json.dumps(expect)})"))
            await shot(page, name, clip)

        async def open_work():
            await page.until("!!document.querySelector('.work-capsule')", "the work capsule")
            await page.click(".work-capsule")
            await asyncio.sleep(0.4)

        await view("chat", "Which one do you want to start with?", ready=".sb-list", after=open_work, **CHAT)
        await view("sidebar-projects", "api-server", ready=".sb-list", **SIDEBAR)
        async def no_sidebar():
            await page.click("#sidebar-toggle")
            await asyncio.sleep(0.4)

        await view("settings-models", "Anthropic", hash="&view=settings&section=models", ready=".settings", after=no_sidebar, **SETTINGS)
        await view("settings-calendar", "Public holidays", hash="&view=settings&section=calendar", ready=".settings", h=1100, after=no_sidebar, **SETTINGS)
        await view("settings-local-models", "RTX 3060", hash="&view=settings&section=local-models", ready=".ui-status-card", local=local_view(), after=no_sidebar, **SETTINGS)
        async def open_ticket():
            await page.until("!!document.querySelector('.tk-item[data-key=WE-7]')", "the ticket row")
            await page.js("document.querySelector('.tk-item[data-key=WE-7]').click()")
            await page.until("!!document.querySelector('.tk-plan')", "the plan")

        async def open_run():
            await page.until("!!document.querySelector('.rn-run[data-run=run_a1]')", "the run row")
            await page.js("document.querySelector('.rn-run[data-run=run_a1]').click()")
            await page.until("!!document.querySelector('.rn-state-badge')", "the run")

        await view("tickets-plan", "Ask for changes", hash="&view=tickets", ready=".tickets", after=open_ticket, **TICKETS)
        await view("runs", "Its test", hash="&view=runs", ready=".sb-list", after=open_run, **RUNS)
        await view("settings-voice", "Live model", hash="&view=settings&section=voice", ready=".settings", after=no_sidebar, **SETTINGS)
        await view("settings-coders", "Claude Code", hash="&view=settings&section=coders", ready=".settings", h=700, after=no_sidebar, **SETTINGS)

        async def to_plans():
            await no_sidebar()
            await page.js("[...document.querySelectorAll('h3, .card-title, .gc-title, h2')].find(e => e.textContent.trim() === 'Ticket plans')?.scrollIntoView({block: 'start'})")
            await asyncio.sleep(0.4)

        await view("settings-ticket-plans", "Ticket plans", hash="&view=settings&section=ticket-plans", ready=".settings", h=500, after=to_plans, **SETTINGS)
        await view("voice", "Nothing is removed", hash="&view=voice", ready=".sb-list", **VOICE)
        await view("widget", "", query="?compact", w=340, h=460, ready=".widget-status", **CHAT)

        async def toasts():
            await page.js(f"window.__emit({json.dumps(notice('gemini::models/gemini-3.8-flash is out of quota - answering with anthropic::claude-haiku-4-5', 'provider:gemini:quota', 'error', 'error'))})")
            await asyncio.sleep(0.2)
            await page.js(f"window.__emit({json.dumps(notice('Ollama is reachable again', 'provider:ollama:down', 'recovery', 'info'))})")
            await asyncio.sleep(0.4)

        await view("toasts", "out of quota", ready=".sb-list", after=toasts, clip=(1200 - 520, 0, 520, 260), sessions=CHAT["sessions"])
        results["no page errors"] = not page.errors
        if page.errors:
            print(page.errors[:5], file=sys.stderr)
    optimise()
    return report(results)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--showcase", action="store_true", help="the pictures of Settings -> What's new instead of the README's")
    parser.add_argument("--views", action="store_true", help="the README's pictures of the other views (showcase/readme.py), against the stand-in")
    args = parser.parse_args()
    if args.showcase:
        import showcase
        sys.exit(asyncio.run(showcase.run(ONLY)))
    if args.views:
        import showcase
        from showcase import readme
        sys.exit(asyncio.run(showcase.run(ONLY, found=readme.SCENES, size=(1200, 820), out=OUT, max_bytes=readme.MAX_BYTES)))
    sys.exit(asyncio.run(main()))
