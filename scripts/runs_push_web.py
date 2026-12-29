"""The push step's cards on the runs board (workflows.md section 30.8), a part of test-runs-web.py: a card that asks shows the remote, its host and
path, the branch KAgent named, what it replaces, the commits as text; Push posts the card's fingerprint to the owner's route; a 409 (the push
changed) reads the run again and shows the new card; Don't push; a pushed entry has no buttons. Dark, light, 700 px."""
import asyncio, datetime, json

import picker_web_lib as lib
from picker_web_lib import calls

P1 = "/home/me/code/kagent"
SHA = "0123456789abcdef0123456789abcdef01234567"
NEW = "89abcdef0123456789abcdef0123456789abcdef"
HOSTILE = "<img src=x onerror=window.__pwned=1>"
STEPS = [
    {"id": "build", "role": "implementer", "worker": {"kind": "subagent", "profile": "implementer"}, "model": None, "gate": None, "isolation": "worktree"},
    {"id": "push", "role": "orchestrator", "worker": None, "model": None, "gate": None, "do": "push"},
]
TXT = lambda sel: f"document.querySelector({json.dumps(sel)}).textContent.trim()"


def task(id):
    return {"id": id, "title": f"Task {id}", "description": "d", "doneWhen": ["x"], "dependsOn": [], "files": [], "ticket": None, "kaTicket": None, "state": "done", "round": 1, "extraRounds": 0,
            "accepted": False, "error": "", "rounds": [], "workers": [], "progress": [], "changedFiles": [], "startedAt": None, "endedAt": None}


def facts(sha, previous=None):
    return {"remote": "origin", "host": "github.com", "path": "owner/repo.git", "branch": "kagent/run_ffff1/t1", "sha": sha, "previous": previous,
            "commits": [{"sha": SHA, "subject": f"KAgent: round 1 {HOSTILE}"}], "commitCount": 1, "files": 3, "urlHash": "h"}


ASK = {"task": "T1", "n": 1, "state": "asking", "facts": facts(SHA), "fingerprint": "fp-one", "reason": "", "addressNote": "the address differs from the last push of this project"}
# A failed card of two days ago: it no longer guards KAgent's window, so its Push waits until it is reopened.
OLD = {"task": "T4", "n": 4, "state": "failed", "facts": dict(facts(SHA), branch="kagent/run_ffff1/t4"), "fingerprint": "fp-4", "reason": "the remote refused the push", "failedAt": "2026-12-16T07:00:00Z"}
# The body the forge would get, whole: the card shows all of it as text (the approval covers it).
BODY = "Task T3: ship\n" + "\n".join(f"- line {i} {HOSTILE}" for i in range(60)) + "\nKAgent never merges.\n"
REQ = lambda n: {"base": "master", "head": f"kagent/run_ffff1/t{n}", "title": f"KAgent: Ship it, task t{n}", "body": BODY}
LONG_PATH = "owner/" + "p" * 200 + ".git"
# An opened pull request whose link is not https: shown as text, never a link.
DONE = {"task": "T2", "n": 2, "state": "pushed", "facts": dict(facts(SHA), branch="kagent/run_ffff1/t2"), "fingerprint": "fp-two", "reason": "[new branch]", "pushed": SHA,
        "pullRequest": {"state": "opened", "request": REQ(2), "fingerprint": "p2", "number": 7, "url": "javascript:window.__pwned=1", "reason": ""}}
NOFORGE = {"task": "T3", "n": 3, "state": "pushed", "facts": dict(facts(SHA), branch="kagent/run_ffff1/t3", path=LONG_PATH), "fingerprint": "fp-3", "reason": "[new branch]", "pushed": SHA,
           "pullRequest": {"state": "no_forge", "request": REQ(3), "fingerprint": "p3", "reason": "no forge is set up: open it yourself: gh pr create --base master --head kagent/run_ffff1/t3"}}


def run():
    return {"id": "run_ffff1", "title": "Ship it", "workflow": "ship", "project": P1, "state": "done", "reason": "", "ticket": None, "goal": "Ship it", "definition": {"name": "ship", "description": "d", "steps": STEPS},
            "originSession": None, "runSession": "rsf", "planSummary": "", "tasks": [task("T1"), task("T2"), task("T3"), task("T4")], "questions": [], "messages": [], "plannerSession": None, "rejections": 0, "report": "",
            "createdAt": "2026-12-18T07:00:00Z", "updatedAt": "2026-12-18T07:30:00Z", "pushes": [dict(ASK), dict(DONE), dict(NOFORGE), dict(OLD)]}


STATE = {"answers": 0}


def install():
    if getattr(lib, "_push_wrapped", False):
        return
    inner = lib.runs_route

    def wrapped(method, path, body):
        if method == "POST" and path == "/api/runs/run_ffff1/pushes/T4/reopen":
            lib.CALLS.append(f"POST {path}")
            r = lib.RUNS["run_ffff1"]
            next(e for e in r["pushes"] if e["task"] == "T4")["failedAt"] = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
            return 200, r
        if method == "POST" and path.startswith("/api/runs/run_ffff1/pushes/"):
            lib.CALLS.append(f"POST {path} {json.dumps(body, sort_keys=True)}")
            r = lib.RUNS["run_ffff1"]
            STATE["answers"] += 1
            e = next(x for x in r["pushes"] if path.endswith("/" + x["task"]))
            if STATE["answers"] == 1:
                # The tip moved since the card was made: the daemon renews the card and answers 409.
                e.update({"facts": facts(NEW), "fingerprint": "fp-new", "reason": "the push changed since you were asked: look at it again"})
                return 409, {"error": {"code": "conflict", "message": "the push changed since you were asked: look at it again"}}
            if body.get("approve"):
                e.update({"state": "pushed", "pushed": NEW, "reason": "[new branch]"})
            else:
                e.update({"state": "denied", "reason": "you said no"})
            return 200, r
        return inner(method, path, body)

    lib.runs_route = wrapped
    lib._push_wrapped = True


async def push_checks(env, results, theme, cfg):
    install()
    STATE["answers"] = 0
    page = env.page
    t = f"{theme} 1200x820"
    await env.size(1200, 820)
    await env.open(theme, hash="&view=runs", **dict(cfg, runs=[run()], run_children={}, run_diffs={}, details={}))
    await page.until("document.querySelectorAll('.rn-run').length === 1", "the runs")
    await page.js("document.querySelector('.rn-run[data-run=run_ffff1]').click()")
    await page.until("!!document.querySelector('.rn-push[data-push=T1]')", "the push cards")
    card = await page.js("document.querySelector('.rn-push[data-push=T1]').textContent")
    results[f"{t}: the card shows the remote, host and path, the branch and that it is a new branch"] = all(w in card for w in ("origin", "github.com/owner/repo.git", "kagent/run_ffff1/t1", "A new branch on the remote", "1 commit", "3 files changed", "asks you"))
    results[f"{t}: a commit subject is text, never markup"] = HOSTILE in card and await page.js("window.__pwned === undefined && document.querySelectorAll('.rn-pushes img').length === 0")
    results[f"{t}: a pushed entry has no buttons"] = await page.js("document.querySelector('.rn-push[data-push=T2]').dataset.state === 'pushed' && document.querySelectorAll('.rn-push[data-push=T2] button').length === 0")
    pr = await page.js("""(() => { const two = document.querySelector('.rn-push[data-push=T2] .rn-pull'), three = document.querySelector('.rn-push[data-push=T3] .rn-pull');
        return {two: two.textContent, links: document.querySelectorAll('.rn-pushes a').length, three: three.textContent, cmd: (three.querySelector('.rn-stack-cmds') || {textContent: ''}).textContent, buttons: three.querySelectorAll('button').length}; })()""")
    results[f"{t}: an opened pull request shows its number, and a link that is not https stays text"] = "#7" in pr["two"] and "javascript:window.__pwned=1" in pr["two"] and pr["links"] == 0
    results[f"{t}: without a forge the pull request is the owner's command, quoted, with no button"] = pr["cmd"] == "gh pr create --base 'master' --head 'kagent/run_ffff1/t3'" and pr["buttons"] == 0 and "no forge is set up" in pr["three"]
    body = await page.js("(() => { const b = document.querySelector('.rn-push[data-push=T3] .rn-pull-body'); return b ? {text: b.textContent, imgs: b.querySelectorAll('img').length, scrolls: b.scrollHeight > b.clientHeight} : null; })()")
    results[f"{t}: the card shows the whole text that is sent, as text, scrollable"] = bool(body) and body["text"] == BODY and body["imgs"] == 0 and body["scrolls"]
    url = await page.js("(() => { const u = document.querySelector('.rn-push[data-push=T3] .rn-push-url'); return {text: u.textContent, title: u.title}; })()")
    await lib.in_themes(page, results, f"{t}: the push cards stay inside their column", "(() => { const s = document.querySelector('.rn-pushes'); return [...s.querySelectorAll('.rn-push-url, .rn-pull-body, .rn-stack-cmds')].every(el => el.getBoundingClientRect().right <= s.getBoundingClientRect().right + 1); })()")
    results[f"{t}: a long host and path is cut on the card, the whole one in its title"] = url["title"] == "github.com/" + LONG_PATH and len(url["text"]) <= 123 and url["text"].endswith("...")
    note = await page.js("(() => { const n = document.querySelector('.rn-push[data-push=T1] .rn-push-note'); return n ? n.className + '|' + n.textContent : ''; })()")
    results[f"{t}: the card says when the address differs from the last push of the project"] = note == "rn-push-note rn-push-note-warn|the address differs from the last push of this project"
    old = await page.js("(() => { const b = [...document.querySelectorAll('.rn-push[data-push=T4] button')]; const push = b.find(x => x.textContent === 'Push'); return {push: push ? push.disabled : null, reopen: b.some(x => x.textContent === 'Reopen')}; })()")
    results[f"{t}: a failed card older than a day has its Push disabled and a Reopen"] = old == {"push": True, "reopen": True}
    await page.js("[...document.querySelectorAll('.rn-push[data-push=T4] button')].find(b => b.textContent === 'Reopen').click()")
    await page.until("[...document.querySelectorAll('.rn-push[data-push=T4] button')].find(b => b.textContent === 'Push').disabled === false", "the reopened card")
    results[f"{t}: Reopen posts to the owner's route and the Push is live again"] = "POST /api/runs/run_ffff1/pushes/T4/reopen" in calls() and await page.js("![...document.querySelectorAll('.rn-push[data-push=T4] button')].some(b => b.textContent === 'Reopen')")
    await page.shot(f"push-{theme}")
    await page.js("[...document.querySelectorAll('.rn-push[data-push=T1] button')].find(b => b.textContent === 'Push').click()")
    await page.until("document.querySelector('.rn-push[data-push=T1]').textContent.includes('changed since you were asked')", "the renewed card")
    results[f"{t}: Push sends the card's fingerprint to the owner's route"] = 'POST /api/runs/run_ffff1/pushes/T1 {"approve": true, "fingerprint": "fp-one"}' in calls()
    results[f"{t}: a changed push shows the new card, nothing pushed"] = await page.js("document.querySelector('.rn-push[data-push=T1]').dataset.state === 'asking' && document.querySelector('.rn-push[data-push=T1]').textContent.includes('89abcdef')")
    await page.js("[...document.querySelectorAll('.rn-push[data-push=T1] button')].find(b => b.textContent === 'Push').click()")
    await page.until("document.querySelector('.rn-push[data-push=T1]').dataset.state === 'pushed'", "the push")
    results[f"{t}: the second Push sends the new fingerprint and the entry is pushed"] = 'POST /api/runs/run_ffff1/pushes/T1 {"approve": true, "fingerprint": "fp-new"}' in calls()
    await env.size(700, 500)
    await page.js("window.dispatchEvent(new Event('resize'))")
    await asyncio.sleep(0.2)
    await lib.in_themes(page, results, f"{t.replace('1200x820', '700x500')}: the push cards fit the narrow width", "document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"push-narrow-{theme}")
