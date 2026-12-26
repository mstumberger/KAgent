"""The data and helpers the work and notices suite and its modules share (moved from test-work-web.py): the sessions, the work panel's config, the
marker route of the voice session, and the helpers that build a notice, send an event and clear the toasts."""
import asyncio, json
import picker_web_lib as lib

SESSIONS = {"s1": {"title": "Free the disk", "updatedAt": "2026-11-27T09:00:00Z"}, "s2": {"title": "Other chat", "updatedAt": "2026-11-27T08:00:00Z"}}
CFG = dict(sessions=SESSIONS)
MARKER = "ab12" * 16


def marker_route(method, path, body):
    """The daemon accepts the marker of the window it opened (voice.md section 14.3): the only way the voice session starts."""
    if path == "/api/voice/listen-start" and method == "POST":
        return 200, {"start": (body or {}).get("marker") == MARKER}
    return None


lib.ROUTES.append(marker_route)

# The work panel: s1 is the open session, with a todo list (3 of 7 open), two subagents (c1 runs, c2 waits), four background
# commands and a plan; c1 and c2 are the sessions of the subagents.
PLAN = "# Free the disk\n\n- clean the journal\n- clear the package cache\n"
TODO = [{"content": f"step {i}", "status": "completed" if i < 4 else "pending", "priority": "medium"} for i in range(7)]
NOW = "2026-11-27T10:00:00Z"
TASKS = [
    {"id": "bg_run", "sessionId": "s1", "command": "cargo test --workspace -- --nocapture --test-threads=1", "status": "running", "exitCode": None, "startedAt": "2026-11-27T09:59:00Z", "seconds": 60, "outputFile": "/tmp/x"},
    {"id": "bg_ok", "sessionId": "s1", "command": "df -h", "status": "done", "exitCode": 0, "startedAt": NOW, "seconds": 1, "outputFile": "/tmp/x"},
    {"id": "bg_bad", "sessionId": "s1", "command": "false", "status": "failed", "exitCode": 1, "startedAt": NOW, "seconds": 1, "outputFile": "/tmp/x"},
    {"id": "bg_kill", "sessionId": "s1", "command": "sleep 99", "status": "killed", "exitCode": None, "startedAt": NOW, "seconds": 3, "outputFile": "/tmp/x"},
]
LOG = "".join(f"line {i} of the output\n" for i in range(400))
WORK = dict(
    sessions={
        "s1": {"title": "Free the disk", "updatedAt": "2026-11-27T09:00:00Z", "todo": TODO, "approvedPlan": {"path": "/p", "text": PLAN}},
        "s2": {"title": "Other chat", "updatedAt": "2026-11-27T08:00:00Z"},
        "c1": {"title": "Disk usage", "updatedAt": "2026-11-27T07:00:00Z", "origin": "subagent", "parent": "s1"},
        "c2": {"title": "Memory usage", "updatedAt": "2026-11-27T06:00:00Z", "origin": "subagent", "parent": "s1"},
    },
    tasks={"s1": TASKS}, outputs={"bg_run": LOG, "bg_ok": "Filesystem  Size\n/dev/sda1  100G\n"},
    messages={"c1": [{"role": "user", "content": "Find what uses the disk"}, {"role": "assistant", "content": "du says /var holds 12 GB"}],
              "c2": [{"role": "user", "content": "Find what uses the memory"}]},
)
CHILD = lambda cid, title, profile: {"id": cid, "title": title, "profile": profile, "startedAt": NOW}
TOASTS = "[...document.querySelectorAll('.toasts .toast')]"
TEXTS = f"{TOASTS}.map(t => t.querySelector('.toast-text').textContent)"

def notice(text, key=None, level="warn", kind=None, session=None):
    ev = {"type": "notice", "level": level, "text": text}
    for name, value in (("key", key), ("kind", kind), ("sessionId", session)):
        if value:
            ev[name] = value
    return ev

async def emit(page, ev):
    await page.js(f"window.__emit({json.dumps(ev)})")
    await asyncio.sleep(0.12)

async def clear(page):
    await page.js("(() => { const b = document.querySelector('.toasts-bar button'); if (b) b.click(); [...document.querySelectorAll('.toast-close')].forEach(b => b.click()); })()")
    await asyncio.sleep(0.15)

async def kids(page, *items):
    for cid, title, profile, status in items:
        await emit(page, {"type": "subagentUpdated", "sessionId": "s1", "child": CHILD(cid, title, profile), "status": status})

def section(name):
    return f"document.querySelector(\".work-section[data-section='{name}']\")"
