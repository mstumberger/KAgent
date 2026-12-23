"""Showcase scenes of the area Workflows and coding agents: a run with its tasks, a worker told something while it works, and the
side-by-side view of a change."""
import asyncio, json
from datetime import datetime, timedelta, timezone
from showcase import borrow, scene

shots, _ = borrow("take-screenshots.py")
steering, _ = borrow("test-steering-web.py")
diff, _ = borrow("test-diff-web.py")
NOW = "2026-12-22T10:00:00Z"
STARTED = (datetime.now(timezone.utc) - timedelta(minutes=4)).strftime("%Y-%m-%dT%H:%M:%SZ")  # the worker's clock shows minutes, not days
API = "/home/alex/projects/api-server"

# ---- a run of plan, implement and review
def no_comparisons(method, path, body):
    if path == "/api/compare" and method == "GET":
        return 200, {"comparisons": []}
    return None


async def open_run(page):
    await page.until("!!document.querySelector('.rn-run[data-run=run_a1]')", "the run row")
    await page.js("document.querySelector('.rn-run[data-run=run_a1]').click()")
    await page.until("!!document.querySelector('.rn-state-badge')", "the run")


# ---- a worker of a conversation, told to leave the tests alone
SESSIONS = {"s1": {"title": "Add the health route", "updatedAt": NOW, "project": API},
            "c1": {"title": "The health route", "updatedAt": NOW, "origin": "subagent", "parent": "s1"},
            "c2": {"title": "Read the router", "updatedAt": NOW, "origin": "subagent", "parent": "s1"}}
FILES = [{"path": f"{API}/src/health.rs", "changed": True}, {"path": f"{API}/src/router.rs", "changed": False}]
ACTION = {"tool": "edit_file", "summary": "edit src/health.rs", "status": "running", "at": STARTED}
DETAIL = {"c1": {"child": {"id": "c1", "title": "The health route", "profile": "implementer", "status": "running", "startedAt": STARTED, "lastAction": ACTION, "files": FILES},
                 "job": "Add GET /health that answers ok and the version",
                 "todo": [{"content": "read the router", "status": "completed"}, {"content": "add the route", "status": "in_progress"}, {"content": "run the tests", "status": "pending"}],
                 "transcript": [{"role": "assistant", "kind": "text", "text": "The router lists its routes in one place; I add /health there."},
                                {"role": "assistant", "kind": "call", "text": "read_file src/router.rs"}, {"role": "tool", "kind": "result", "status": "ok", "text": "pub fn routes() -> Router { ... }"},
                                {"role": "user", "kind": "steer", "text": "leave the old tests alone, add a new one"},
                                {"role": "assistant", "kind": "text", "text": "Got it: the old tests stay as they are and I add one for /health."}]}}
MESSAGES = {"s1": [{"role": "user", "content": "Add a health route to the api server, with a test."},
                   {"role": "assistant", "content": "Two workers are on it: one reads the router, one adds the route."}],
            "c1": [{"role": "user", "content": "Add GET /health that answers ok and the version"},
                   {"role": "assistant", "content": "The router lists its routes in one place; I add /health there."},
                   {"role": "user", "content": "leave the old tests alone, add a new one"},
                   {"role": "assistant", "content": "Got it: the old tests stay as they are and I add one for /health."}]}


async def open_worker(page):
    await steering.child(page, "c1", "The health route", "implementer", "running", lastAction=ACTION, files=FILES, startedAt=STARTED)
    await steering.child(page, "c2", "Read the router", "explore", "done", lastAction={"tool": "read_file", "summary": "read src/router.rs", "status": "done", "at": STARTED}, startedAt=STARTED)
    await page.until("!!document.querySelector('.work-capsule')", "the capsule")
    await page.click(".work-capsule")
    await page.until("!!document.querySelector('.agent-row[data-child=c1] .agent-doing')", "the doing line")
    await page.js("document.querySelector('.agent-row[data-child=c1] .work-line-main').click()")
    await page.until("!!document.querySelector('.pane-subagent .worker-info .worker-todo li')", "the worker pane")
    await page.js("document.querySelectorAll('.worker-info details')[1].open = true")
    await page.js("(() => { const t = document.querySelector('.pane-subagent textarea'); t.focus(); })()")
    await page.send("Input.insertText", text="Take the version from the build info.")
    await asyncio.sleep(0.3)


# ---- a change of a file, side by side
FILE = "/home/alex/projects/website/src/contact.ts"
L = diff.line
HUNK = {"oldStart": 12, "oldLines": 6, "newStart": 12, "newLines": 9, "header": "export function submit(form: ContactForm)", "lines": [
    L("ctx", 12, 12, "export function submit(form: ContactForm) {"), L("ctx", 13, 13, "  const message = form.message.trim();"),
    L("add", None, 14, "  if (message === \"\") {"), L("add", None, 15, "    form.showError(\"message\", \"Please write a message.\");"),
    L("add", None, 16, "    return false;"), L("add", None, 17, "  }"),
    L("del", 14, None, "  return send(form.email, form.message);", [[24, 37]]), L("add", None, 18, "  return send(form.email, message);", [[24, 31]]),
    L("ctx", 15, 19, "}")]}
CHANGES = [{"id": "chg_1", "ts": NOW, "tool": "edit_file", "summary": f"edit {FILE}", "undo": {"action": "restore_file"}, "privileged": False, "status": "applied"},
           {"id": "chg_2", "ts": "2026-12-22T09:00:00Z", "tool": "sysctl", "summary": "sysctl vm.swappiness=10", "undo": {"op": "x"}, "privileged": True, "status": "applied"}]
DIFFS = {"chg_1": {"id": "chg_1", "path": FILE, "after": "now", "before": "", "afterText": "", "diff": {"files": [diff.f(FILE, "modified", 5, 1, [HUNK])], "added": 5, "removed": 1, "truncated": False}}}


async def open_diff(page):
    await page.until("document.querySelectorAll('table tbody tr').length >= 2", "the changes")
    await page.js("document.querySelector('button[aria-label^=\"Diff of edit\"]').click()")
    await page.until("!!document.querySelector('.diffview .dv-filebox')", "the diff view")


SCENES = [
    scene("runs-steering-1", "Its test", hash="&view=runs", ready=".sb-list", after=open_run, handlers=[no_comparisons], sidebar=False, **shots.RUNS),
    scene("runs-steering-2", "leave the old tests alone", after=open_worker, sidebar=False, sessions=SESSIONS, messages=MESSAGES, details=json.loads(json.dumps(DETAIL)),
          dirs=[API], projects=[{"path": API, "name": "api-server", "agentsMd": False}]),
    scene("coders-diff-1", "Please write a message.", hash="&view=changes", after=open_diff, sidebar=False, changes=CHANGES, change_diffs=DIFFS,
          sessions={"s1": {"title": "Chat", "updatedAt": NOW}}),
]
