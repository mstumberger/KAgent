"""A parked run and a run that ended with a stack of branches (workflows.md section 13), moved from test-runs-web.py."""
import asyncio, datetime
import picker_web_lib as lib

from picker_web_lib import calls
from runs_web_lib import ALL, CFG, HASH, P1, TXT, run, task

# ---- park and the stack (workflows.md section 13): a parked run, a run that ended with a stack of branches
NOW = datetime.datetime.now(datetime.timezone.utc)
iso = lambda dt: dt.strftime("%Y-%m-%dT%H:%M:%SZ")
hm = lambda dt: dt.astimezone().strftime("%H:%M") if dt.astimezone().date() == datetime.date.today() else dt.astimezone().strftime("%b %-d %H:%M")  # as the page words it
UNTIL = NOW + datetime.timedelta(hours=2)
PAST = NOW - datetime.timedelta(hours=3)
EVIL = "usage limit <img src=x onerror=window.__pwned=1> reached"
R7 = run("run_bbbb7", "Parked for a limit", "parked", P1, [
    task("T1", "Done part", "done", rounds=[{"round": 1, "report": "ok", "verdict": "pass", "findings": []}]),
    task("T2", "Limited part", "parked", round=1, parks=1, dependsOn=["T1"], park={"reason": EVIL, "until": iso(UNTIL), "since": iso(NOW), "stage": "implementing", "auto": True}),
    task("T3", "Waits for T2", "waiting", dependsOn=["T2"])], reason=f"a usage limit: continues at {hm(UNTIL)}", parkedUntil=iso(UNTIL))
R9 = run("run_bbbb9", "Parked and late", "parked", P1, [
    task("T1", "Late one", "parked", round=1, parks=1, park={"reason": "limit", "until": iso(PAST), "since": iso(PAST), "stage": "in_review", "auto": True}),
    task("T2", "No auto", "parked", round=1, parks=1, park={"reason": "limit", "until": iso(UNTIL), "since": iso(NOW), "stage": "implementing", "auto": False}),
    task("T3", "No time", "parked", round=1, parks=1, park={"reason": "limit", "until": None, "since": iso(NOW), "stage": "implementing", "auto": True})], parkedUntil=iso(UNTIL))
SHA = "0123456789abcdef0123456789abcdef01234567"
TREE = lambda n, base_branch, kind: {"n": n, "path": f"/home/me/code/kagent/.kagent/worktrees/run_bbbb8-t{n}", "branch": f"kagent/run_bbbb8/t{n}", "baseBranch": base_branch, "baseSha": SHA, "baseKind": kind, "alsoDepends": []}
ENTRY = lambda n, task_id, title, base, kind, subjects, **kw: {"order": n, "task": task_id, "title": title, "state": "done", "branch": f"kagent/run_bbbb8/t{n}", "baseBranch": base, "baseSha": SHA, "baseKind": kind,
    "commits": [{"sha": SHA[:30] + f"{i:010d}", "subject": s} for i, s in enumerate(subjects)], "commitCount": len(subjects), "worktree": f"/home/me/code/kagent/.kagent/worktrees/run_bbbb8-t{n}", "worktreeState": "present",
    "verified": "cargo test passes, 12 tests", "notVerified": "the UI", "alsoDepends": [], **kw}
R8 = run("run_bbbb8", "Stacked work", "done", P1, [
    task("T1", "First branch", "done", worktree=TREE(1, "master", "project"), rounds=[{"round": 1, "report": "ok", "verdict": "pass", "findings": []}]),
    task("T2", "Second branch", "done", dependsOn=["T1"], worktree=TREE(2, "kagent/run_bbbb8/t1", "task"), rounds=[{"round": 1, "report": "ok", "verdict": "pass", "findings": []}])],
    report="Run run_bbbb8: 2 of 2 tasks done.", base={"branch": "master", "sha": SHA, "dirty": True},
    stack=[ENTRY(1, "T1", "First branch", "master", "project", ["KAgent: run run_bbbb8 task t1 round 1"]),
           ENTRY(2, "T2", "<b>Second</b> branch", "kagent/run_bbbb8/t1", "task", ["<script>window.__pwned=1</script>", "KAgent: run run_bbbb8 task t2 round 2"], alsoDepends=["T9"], verified="Verified: not stated")])
CFG2 = dict(CFG, runs=[R7, R8, R9], run_cleanup={"T2": "it has changes or files that are not committed"})

async def park_checks(env, results, theme):
    page = env.page
    t = f"{theme} 1200x820"
    await env.size(1200, 820)
    await env.open(theme, hash=HASH, **CFG2)
    await page.until("document.querySelectorAll('.rn-run').length === 3", "the three runs")
    dots = await page.js("Object.fromEntries([...document.querySelectorAll('.rn-run')].map(r => [r.dataset.run, r.querySelector('.rn-dot').dataset.dot + ':' + r.querySelector('.rn-sr').textContent]))")
    results[f"{t}: a parked run has a waiting dot that says parked"] = dots["run_bbbb7"] == "wait:parked" and dots["run_bbbb9"] == "wait:parked"
    await page.click_when(".rn-run[data-run=run_bbbb7]", ".rn-run[data-run=run_bbbb7]", drawn=False)
    await page.until("!!document.querySelector('.rn-run-head')", "the parked run")
    head = await page.js(TXT(".rn-run-head"))
    results[f"{t}: the header says parked until the reset, in local time"] = await page.js("document.querySelector('.rn-state-badge').dataset.state") == "parked" and f"parked until {hm(UNTIL)}" in head
    ov = await page.js("({state: document.querySelector('.rn-state').textContent, buttons: [...document.querySelectorAll('.rn-actions button')].map(b => b.textContent)})")
    results[f"{t}: Overview says until when and offers Continue now and Stop, not Pause"] = f"until {hm(UNTIL)}" in ov["state"] and ov["buttons"] == ["Continue now", "Stop run"]
    await page.shot(f"parked-overview-{theme}")
    await page.js("[...document.querySelectorAll('[role=tab]')].find(b => b.textContent === 'Plan').click()")
    await page.until("!!document.querySelector('.rn-parked')", "the parked task on the Plan tab")
    row = await page.js("({line: document.querySelector('.rn-parked-line').textContent, reason: document.querySelector('.rn-parked-reason').textContent, img: document.querySelectorAll('.rn-parked-reason img').length, status: document.querySelector('tr[data-task=T2] td:nth-child(2)').textContent, buttons: [...document.querySelectorAll('.rn-parked button')].map(b => b.textContent)})")
    results[f"{t}: a parked task shows the reason, until HH:MM and the buttons Continue and Drop"] = row["line"] == f"parked until {hm(UNTIL)}" and row["buttons"] == ["Continue", "Drop the task"] and row["status"].strip().startswith("parked")
    results[f"{t}: the limit's words are text, never markup"] = row["reason"] == EVIL and row["img"] == 0 and await page.js("window.__pwned === undefined")
    await page.shot(f"parked-plan-{theme}")
    await page.click_when(".rn-parked button", ".rn-parked button")
    await page.until("!document.querySelector('.rn-parked')", "the task goes on")
    results[f"{t}: Continue posts to the task and the card goes"] = "POST /api/runs/run_bbbb7/tasks/T2/continue {}" in calls() and await page.js("document.querySelector('.rn-state-badge').dataset.state") == "working" and "implementing" in await page.js("document.querySelector('tr[data-task=T2] td:nth-child(2)').textContent")
    # Drop on a fresh page
    await env.open(theme, hash=HASH, **CFG2)
    await page.until("document.querySelectorAll('.rn-run').length === 3", "the runs again")
    await page.click_when(".rn-run[data-run=run_bbbb7]", ".rn-run[data-run=run_bbbb7]", drawn=False)
    await page.until("document.querySelector('.rn-run-head h2') && document.querySelector('.rn-run-head h2').textContent === 'Parked for a limit' && !!document.querySelector('[role=tab]')", "run 7 again")
    await page.js("[...document.querySelectorAll('[role=tab]')].find(b => b.textContent === 'Plan').click()")
    await page.until("!!document.querySelector('.rn-parked')", "the parked task again")
    await page.click_text_when(".rn-parked", "button", "Drop the task", "the Drop the task button")
    await asyncio.sleep(0.3)
    results[f"{t}: Drop the task posts the decision"] = 'POST /api/runs/run_bbbb7/tasks/T2/decision {"choice": "drop"}' in calls()
    # a run that waits for Continue: late, no automatic continue, no reset time; and the run-level button
    await page.click_when(".rn-run[data-run=run_bbbb9]", ".rn-run[data-run=run_bbbb9]", drawn=False)
    await page.until("document.querySelector('.rn-run-head h2') && document.querySelector('.rn-run-head h2').textContent === 'Parked and late' && !!document.querySelector('[role=tab]')", "run 9")
    await page.js("[...document.querySelectorAll('[role=tab]')].find(b => b.textContent === 'Plan').click()")
    await page.until("document.querySelectorAll('.rn-parked').length === 3", "three parked tasks")
    lines = await page.js(ALL(".rn-parked-line"))
    results[f"{t}: a late limit asks for Continue, one without automatic continue and one without a time say so"] = lines == [f"parked: the limit reset at {hm(PAST)}; press Continue", f"parked: the limit resets at {hm(UNTIL)}; no automatic continue", "parked until you continue: no reset time known"]
    await page.js("[...document.querySelectorAll('[role=tab]')].find(b => b.textContent === 'Overview').click()")
    await page.click_text_when(".rn-actions", "button", "Continue now", "the Continue now button")
    await asyncio.sleep(0.3)
    results[f"{t}: Continue now on a parked run posts the run's continue"] = "POST /api/runs/run_bbbb9/continue {}" in calls()

async def stack_checks(env, results, theme):
    page = env.page
    t = f"{theme} 1200x820"
    await env.size(1200, 820)
    await env.open(theme, hash=HASH, **CFG2)
    await page.until("document.querySelectorAll('.rn-run').length === 3", "the runs")
    await page.click_when(".rn-run[data-run=run_bbbb8]", ".rn-run[data-run=run_bbbb8]", drawn=False)
    await page.until("document.querySelectorAll('.rn-stack-item').length === 2", "the stack")
    st = await page.js("""({order: [...document.querySelectorAll('.rn-stack-item')].map(i => i.dataset.task), lines: [...document.querySelectorAll('.rn-stack-line')].map(l => l.textContent),
        base: document.querySelector('.rn-stack > p:nth-of-type(2)').textContent, cmds: [...document.querySelectorAll('.rn-stack-cmds')].map(c => c.textContent), checks: [...document.querySelectorAll('.rn-stack-verified')].map(c => c.textContent),
        title: document.querySelectorAll('.rn-stack-title')[1].textContent, commits: document.querySelectorAll('.rn-stack-item')[1].querySelector('.rn-stack-commits').textContent,
        scripts: document.querySelectorAll('.rn-stack script').length, bold: document.querySelectorAll('.rn-stack-title b').length, also: document.querySelectorAll('.rn-stack-item')[1].textContent.includes('Also depends on T9')})""")
    results[f"{t}: the stack lists the branches in order with their base, commits and the commands"] = st["order"] == ["T1", "T2"] and st["lines"][0].startswith("kagent/run_bbbb8/t1 on master at 01234567, 1 commit") and st["lines"][1].startswith("kagent/run_bbbb8/t2 on kagent/run_bbbb8/t1 at 01234567, 2 commits") and st["cmds"][1] == "git push -u origin kagent/run_bbbb8/t2\ngh pr create --base kagent/run_bbbb8/t1 --head kagent/run_bbbb8/t2"
    results[f"{t}: the checks are the worker's words, labelled as such, and `not stated` is shown"] = st["checks"] == ["cargo test passes, 12 tests", "Verified: not stated"] and "as the worker reported them" in await page.js(TXT(".rn-stack-checks")) and "Checks run by KAgent: none" in await page.js(TXT(".rn-stack-engine")) and "uncommitted changes" in st["base"]
    results[f"{t}: a worker's title and commit subjects are text, never markup"] = st["title"] == "<b>Second</b> branch" and st["bold"] == 0 and st["scripts"] == 0 and "<script>window.__pwned=1</script>" in st["commits"] and await page.js("window.__pwned === undefined")
    results[f"{t}: a dependency that is not in the branch is said"] = st["also"]
    await page.shot(f"stack-{theme}")
    await page.click_text_when(".rn-stack", "button", "Remove finished worktrees", "the Remove finished worktrees button")
    # The note is drawn from the POST's answer; the entry follows from the run fetched after it: wait for both.
    await page.until("!!document.querySelector('.rn-stack-note') && document.querySelectorAll('.rn-stack-head')[0]?.textContent.includes('worktree removed')", "the answer of the cleanup and the entry it changed")
    note = await page.js(TXT(".rn-stack-note"))
    results[f"{t}: Remove finished worktrees posts, says what stayed and why, and the entry shows it removed"] = "POST /api/runs/run_bbbb8/worktrees/cleanup {}" in calls() and note.startswith("1 removed") and "T2 (it has changes or files that are not committed)" in note and "worktree removed" in await page.js("document.querySelectorAll('.rn-stack-head')[0].textContent")
    unnamed = await page.js("[...document.querySelectorAll('.rn-stack button, .rn-parked button')].filter(b => !(b.textContent.trim() || b.getAttribute('aria-label'))).length")
    results[f"{t}: every button of the stack has a name"] = unnamed == 0
    await env.size(700, 500)
    await page.js("window.dispatchEvent(new Event('resize'))")
    await asyncio.sleep(0.2)
    await lib.in_themes(page, results, f"{t.replace('1200x820', '700x500')}: the stack fits the narrow width", "document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"stack-narrow-{theme}")
