"""Workflows and coding agents: runs and steering, the push step and its pull request, coding agents and the handover skill. The workers
are the scripted model, the remote is a bare folder behind a fake `ssh`, `gh` and `claude` are fake programs: nothing leaves this machine."""
import asyncio, json, os, shutil, subprocess, tempfile, threading

import live_return

from whats_new_live.chat import chat_page
from whats_new_live.harness import NotLive, check
from whats_new_live.workers import PUSH_WORKFLOW, REPORT, run_id, workers

FAKE_CODER = """#!/bin/sh
case "$1" in --version) echo '2.1.332 (Claude Code)'; exit 0;; --help) echo '--output-format --permission-mode --permission-prompts --session-id --settings --allowedTools'; exit 0;; esac
cat > /dev/null
echo 'written by the fake coder' >> CODER.md
printf '%s\\n' '{"type":"result","subtype":"success","is_error":false,"result":"Result: wrote CODER.md","session_id":"fake"}'
"""


def approve(s, decision="allowOnce"):
    """The owner's answer to every card that waits (the cards of a run's workers are drawn in a chat, not on the run's page)."""
    cards = s.api("GET", "/api/state")["pendingApprovals"]
    for a in cards:
        s.api("POST", f"/api/approvals/{a['requestId']}", {"decision": decision})
    return len(cards)


async def finish(s, rid, state="done", seconds=60):
    def ended():
        approve(s)
        r = s.api("GET", f"/api/runs/{rid}")
        return r if r["state"] == state else None
    return await s.wait(ended, f"the run to be {state}", seconds)


def git(repo, *args):
    return subprocess.run(["git", "-C", repo, *args], check=True, capture_output=True, text=True).stdout


async def runs_steering(s):
    hold, seen = threading.Event(), []

    def hook(body):
        text = json.dumps(body["messages"], ensure_ascii=False)
        if "You are a subagent" not in text or "Goal: count the files" not in text:
            return None
        seen.append(text)
        if len(seen) == 1:
            hold.wait(60)
            return ("tool", "read_file", {"path": os.path.join(repo, "README.md")})
        return ("text", REPORT.format("counted the files"))

    repo = s.project()
    reviewer = workers("unused")
    s.model.hooks[:0] = [hook, reviewer]
    try:
        rid = run_id(s.api("POST", "/api/runs", {"workflow": "review-only", "project": repo, "goal": "look at the working tree"}))
        s.model.tool("count the files", "agent_run", {"description": "Count files", "prompt": "count the files", "profile": "explore", "done_when": ["counted"]}, "The helper is working.")
        sid = await chat_page(s, "steering")
        await s.send("count the files with a helper")
        await s.wait(lambda: seen, "the helper to ask the model")
        await s.sees("count files", seconds=20)
        await s.click("Count files", "button")
        box = await s.label_field("tell")
        await s.fill(box, "look at the tests too")
        await s.page.js("document.querySelector('textarea[aria-label=\"Tell Count files\"]').form.requestSubmit()")
        await s.sees("look at the tests too")
        hold.set()
        await s.wait(lambda: any("[from the owner]" in t and "look at the tests too" in t for t in seen), "the helper to read the owner's word")
        await s.shot("runs-steering-pane")
        await s.open("/runs", ready="main")
        await s.click("look at the working tree", ".rn-run")
        await s.sees("review-only", "tasks", "goal")
    finally:
        hold.set()
        s.model.hooks.remove(hook)
        s.model.hooks.remove(reviewer)
    return "a running helper is opened in the Work panel, the word typed under it reaches its next request; Runs shows the run with its task"


def push_setup(s, host):
    """The walk's project with a remote at `host`, which the fake `ssh` turns into a bare folder here."""
    repo = s.project()
    bare = os.path.join(s.work, "walk.git")
    if not os.path.isdir(bare):
        subprocess.run(["git", "init", "-q", "--bare", bare], check=True)
    # Both ways git can find an ssh: the PATH of the daemon and the owner's global config (a temporary one).
    ssh = s.script(os.path.join(s.fakebin, "ssh"), f'echo "$@" >> "{s.work}/ssh.log"\nexec /usr/bin/git-receive-pack "{bare}"')
    home = os.path.join(s.home, "home")
    os.makedirs(home, exist_ok=True)
    with open(os.path.join(home, ".gitconfig"), "w") as f:
        f.write(f"[core]\n\tsshCommand = {ssh}\n[user]\n\tname = walk\n\temail = walk@localhost\n")
    if "origin" in git(repo, "remote"):
        git(repo, "remote", "remove", "origin")
    git(repo, "remote", "add", "origin", f"ssh://git@{host}/acme/walk.git")
    s.api("PUT", "/api/settings", {"workflows": {"push": {"enabled": True}}})
    if not any(w["name"] == "walk-push" for w in s.api("GET", "/api/workflows")["workflows"]):
        s.api("POST", "/api/workflows", {"definition": PUSH_WORKFLOW})
    return repo, bare


async def pushed_run(s, host, goal):
    """A run of the push workflow, waited for and pushed with the owner's click on its card."""
    repo, bare = push_setup(s, host)
    hook = workers("NOTES.md", content=goal + "\n")
    s.model.hooks.insert(0, hook)
    try:
        rid = run_id(s.api("POST", "/api/runs", {"workflow": "walk-push", "project": repo, "goal": goal}))
        run = await finish(s, rid)
    finally:
        s.model.hooks.remove(hook)
    check(run["tasks"][0]["ladder"]["rung"] == "committed", f"committed before the push: {run['tasks'][0]['ladder']}")
    check(not git(bare, "branch", "--list").strip() or rid not in git(bare, "branch", "--list"), "nothing is pushed before the owner's click")
    await s.open(f"/runs/{rid}", ready="main")
    await s.sees("asks you", "push", "don't push")
    await s.click("Push", "button[type=submit].primary, button.primary")
    await s.wait(lambda: s.api("GET", f"/api/runs/{rid}")["tasks"][0]["ladder"]["rung"] == "pushed", "the rung pushed", 40)
    check(rid in git(bare, "branch", "--list"), "the branch is in the remote")
    return rid, bare


async def pushed_rung(s):
    rid, _ = await pushed_run(s, "walk.invalid", "add a NOTES file")
    await s.open(f"/runs/{rid}", ready="main")
    await s.sees("pushed", f"kagent/{rid}/t1")
    return "the push card is answered with Push, the branch arrives in the (stand-in) remote and the task's ladder says pushed with its name"


async def pr_readiness(s):
    # github.com: what the watcher reads. The push goes to the fake ssh, as pushed-rung shows.
    rid, bare = await pushed_run(s, "github.com", "add a CHANGES file")
    head = git(bare, "rev-parse", f"refs/heads/kagent/{rid}/t1").strip()
    view = {"number": 7, "state": "OPEN", "isDraft": False, "isCrossRepository": False, "headRefName": f"kagent/{rid}/t1", "headRefOid": head,
            "baseRefName": "main", "mergeable": "MERGEABLE", "mergeStateStatus": "CLEAN", "reviewDecision": "", "autoMergeRequest": None}
    threads = {"data": {"repository": {"pullRequest": {"reviewThreads": {"pageInfo": {"hasNextPage": False}, "nodes": []}}}, "rateLimit": {"remaining": 4999, "resetAt": "2030-01-01T00:00:00Z", "cost": 1}}}
    files = {"view": view, "checks": [{"name": "tests", "state": "SUCCESS", "bucket": "pass", "workflow": "ci"}], "threads": threads}
    for name, value in files.items():
        with open(os.path.join(s.work, f"gh-{name}.json"), "w") as f:
            json.dump(value, f)
    gh_dir = tempfile.mkdtemp(prefix="wnl-gh-", dir=os.environ.get("XDG_RUNTIME_DIR"))
    os.chmod(gh_dir, 0o700)
    s.script(os.path.join(gh_dir, "gh"), f'echo "$@" >> "{s.work}/gh.log"\ncase "$1 $2" in "auth status") exit 0;; "pr view") cat "{s.work}/gh-view.json";; "pr checks") cat "{s.work}/gh-checks.json";; "api --hostname") cat "{s.work}/gh-threads.json";; *) exit 1;; esac')
    await s.page.send("Page.navigate", url="about:blank")
    s.restart(PATH=f"{gh_dir}:{s.fakebin}:/usr/bin:/bin")
    await s.settings("workflows")
    await s.sees("pull requests")
    await s.page.js("document.querySelector('[aria-label=\"Pull requests\"] input[type=checkbox]').click()")
    await asyncio.sleep(0.5)
    await s.page.js("(() => { const b = [...document.querySelectorAll('[aria-label=\"Pull requests\"] button')].find(b => b.textContent.trim() === 'Save' && !b.disabled); if (b) b.click(); })()")
    await s.wait(lambda: s.api("GET", "/api/state")["settings"]["workflows"].get("prReadiness", {}).get("enabled"), "watching to be on")
    await s.open(f"/runs/{rid}", ready="main")
    field = await s.label_field("pull request")
    await s.fill(field, "7")
    await s.click("Watch", "button")
    await s.sees("ready to merge", seconds=60)
    calls = open(os.path.join(s.work, "gh.log")).read()
    check("merge" not in calls.replace("mergeable", "").replace("mergeStateStatus", "").replace("autoMergeRequest", ""), "gh is never asked to merge")
    await s.page.send("Page.navigate", url="about:blank")
    s.restart(PATH=None)
    shutil.rmtree(gh_dir)
    return "watching is switched on, PR 7 typed on the run's page reads ready to merge from a fake gh, which is never asked to merge"


async def coders_diff(s):
    repo = s.project()
    coder = s.script(os.path.join(s.fakebin, "coder"), FAKE_CODER.split("\n", 1)[1])
    s.restart(KAGENT_FAKE_CODER_BIN=coder)
    try:
        await s.settings("coders")
        await s.sees("claude code", "codex", "opencode", "antigravity")
        s.model.tool("write the coder note", "coder_run", {"description": "Coder note", "prompt": "add CODER.md", "project": repo, "profile": "claude-edit", "worktree": False, "done_when": ["CODER.md exists"]}, "The coder started.")
        await chat_page(s, "coders")
        await s.send("write the coder note")
        await s.click("Allow once", "button", seconds=25)
        await s.wait(lambda: os.path.exists(os.path.join(repo, "CODER.md")), "the coder's file", 30)
        note = os.path.join(s.home, "home", "note.txt")
        os.makedirs(os.path.dirname(note), exist_ok=True)
        s.model.tool("write my note", "write_file", {"path": note, "content": "first line\nsecond line\n"}, "Written.")
        await s.send("write my note")
        await s.click("Allow once", "button", seconds=25)
        await s.wait(lambda: os.path.exists(note), "the note file")
        await s.open("/changes", ready="main")
        await s.sees("note.txt")
        await s.click("Diff", "button")
        await s.sees("second line", "side by side", "unified")
        await s.click("Side by side", "button, [role=tab]")
        await s.click("Unified", "button, [role=tab]")
        await s.shot("coders-diff-view")
        await s.click("Undo", "button")
        await s.sees("approve the card")
        await s.wait(lambda: approve(s) or not os.path.exists(note), "the undo's card")
        await s.wait(lambda: not os.path.exists(note), "the change to be taken back")
    finally:
        await s.page.send("Page.navigate", url="about:blank")
        s.restart(KAGENT_FAKE_CODER_BIN=s.claude)
    return "a fake Claude Code does a job from the chat after its card; a change is shown unified and side by side and taken back with Undo"


async def handover_skill(s):
    await s.settings("skills")
    await s.sees("handover")
    await chat_page(s, "handover")
    await s.send("/handover to Codex")
    await s.wait(lambda: any("Find the work" in json.dumps(r["messages"]) for r in s.model.requests), "the skill's steps to reach the model")
    raise NotLive("the handover note is written by a real model and started on a real second coder (Codex)", "the skill is listed in Settings -> Skills and /handover puts its steps before the model")


async def compare(s):
    # A project under one of the project roots: the form offers those (and the folders of runs).
    root = os.path.join(s.home, "home", "projects")
    repo = os.path.join(root, "project")
    if not os.path.isdir(repo):
        live_return.git_project(root)
    hook = workers("NOTES.md", content="compared\n")
    s.model.hooks.insert(0, hook)
    try:
        await s.open("/runs", ready="main")
        await s.click("Compare", "button")
        await s.sees("compare workers on one task", "workers to try", repo)
        await s.fill("textarea", "add a NOTES file")
        await s.fill('input[aria-label="Requests for each candidate"]', "10")
        await s.fill('input[aria-label="Model of worker 1"]', "custom::fake-second")
        await s.fill('input[aria-label="Model of worker 2"]', "custom::fake-third")
        await s.click("Start comparison", "button")

        def ended():
            approve(s)
            got = s.api("GET", "/api/compare")
            rows = got.get("comparisons") or []
            return rows and rows[0].get("state") not in ("working", "starting", "running") and rows[0]
        await s.wait(ended, "the comparison to end", 60)
        await s.sees("show which model", "verdict", "checks", "lines added")
        text = (await s.text()).lower()
        check("fake-second" not in text, "the models are hidden until asked")
        await s.page.js("[...document.querySelectorAll('label')].find(l => l.textContent.toLowerCase().includes('show which model')).querySelector('input').click()")
        await s.sees("fake-second", "fake-third")
        rows = await s.page.js("[...document.querySelectorAll('th, td:first-child')].map(e => e.textContent.trim().toLowerCase())")
        check(any("cost" in r for r in rows), f"product bug: the entry says the facts side by side hold verdict, checks, lines and cost; the table has no cost row (it has: {', '.join(r for r in rows if r)})")
    finally:
        s.model.hooks.remove(hook)
    return "two workers do the same task, the facts stand side by side with the models hidden, Show which model names them"


WALKS = {"compare": compare, "runs-steering": runs_steering, "pushed-rung": pushed_rung, "pr-readiness": pr_readiness, "coders-diff": coders_diff, "handover-skill": handover_skill}
