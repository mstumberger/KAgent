"""The merge check on the runs board (workflows.md section 20), a part of test-runs-web.py: the facts under the stack (which task branches would not
merge cleanly, with the files), the pairs of each stack row from its side, a refused check's note, hostile file names shown as text; dark, light,
700 px. Nothing on the page merges: there is no button for it."""
import asyncio, json
import picker_web_lib as lib

P1 = "/home/me/code/kagent"
SHA = "0123456789abcdef0123456789abcdef01234567"
HEAD = "fedcba9876543210fedcba9876543210fedcba98"
HOSTILE = "<img src=x onerror=window.__pwned=1>"
# As the daemon keeps them: escaped (a newline is \\n, a quote \\"), text from the repository.
FILES = ["src/a.rs", "we\\nird -\\\"..txt", HOSTILE]
STEPS = [
    {"id": "build", "role": "implementer", "worker": {"kind": "subagent", "profile": "implementer"}, "model": None, "gate": None},
    {"id": "review", "role": "reviewer", "worker": {"kind": "subagent", "profile": "reviewer"}, "model": None, "gate": None},
]
TXT = lambda sel: f"document.querySelector({json.dumps(sel)}).textContent.trim()"


def task(id):
    return {"id": id, "title": f"Task {id}", "description": "d", "doneWhen": ["x"], "dependsOn": [], "files": [], "ticket": None, "kaTicket": None, "state": "done", "round": 1, "extraRounds": 0,
            "accepted": False, "error": "", "rounds": [], "workers": [], "progress": [], "changedFiles": [], "startedAt": None, "endedAt": None}


def entry(n, rid):
    return {"order": n, "task": f"T{n}", "title": f"Task T{n}", "state": "done", "branch": f"kagent/{rid}/t{n}", "baseBranch": "master", "baseSha": SHA, "baseKind": "project", "commits": [], "commitCount": 1,
            "worktree": f"/w/t{n}", "worktreeState": "present", "verified": "cargo test passes", "notVerified": "", "alsoDepends": []}


def pair(a, b, outcome, kind="task", files=(), count=0, why=""):
    return {"a": a, "b": b, "bKind": kind, "aSha": SHA, "bSha": HEAD if kind == "project" else SHA, "outcome": outcome, "files": list(files), "fileCount": count, "why": why}


def run(id, title, n, conflicts):
    return {"id": id, "title": title, "workflow": "iso", "project": P1, "state": "done", "reason": "", "ticket": None, "goal": title, "definition": {"name": "iso", "description": "d", "steps": STEPS},
            "originSession": None, "runSession": "rs" + id[-1], "planSummary": "", "tasks": [task(f"T{i}") for i in range(1, n + 1)], "questions": [], "messages": [], "plannerSession": None,
            "rejections": 0, "report": "", "createdAt": f"2026-12-04T0{id[-1]}:00:00Z", "updatedAt": f"2026-12-04T0{id[-1]}:30:00Z", "base": {"branch": "master", "sha": SHA, "dirty": False},
            "stack": [entry(i, id) for i in range(1, n + 1)], "conflicts": conflicts}


MERGED = run("run_eeee1", "Three siblings", 3, {"pairs": [pair("T1", "T2", "conflicts", files=FILES, count=4), pair("T1", "T3", "clean"), pair("T2", "T3", "clean"),
                                                         pair("T3", "master", "notChecked", kind="project", why="git took longer than 20 s")], "note": "", "checkedAt": "2026-12-04T05:30:00Z"})
REFUSED = run("run_eeee2", "A merge driver", 2, {"pairs": [], "note": "not checked: this repository configures a merge driver, which is a program KAgent will not run", "checkedAt": "2026-12-04T06:30:00Z"})


async def merge_checks(env, results, theme, cfg):
    page = env.page
    t = f"{theme} 1200x820"
    await env.size(1200, 820)
    await env.open(theme, hash="&view=runs", **dict(cfg, runs=[MERGED, REFUSED], run_children={}, run_diffs={}, details={}))
    await page.until("document.querySelectorAll('.rn-run').length === 2", "the runs")
    await page.js("document.querySelector('.rn-run[data-run=run_eeee1]').click()")
    await page.until("!!document.querySelector('.rn-merge')", "the merge check")
    got = await page.js("""({pairs: [...document.querySelectorAll('.rn-merge-pair')].map(l => l.dataset.outcome + '|' + l.firstChild.nextSibling.textContent.trim()),
        text: document.querySelector('.rn-merge').textContent,
        files: [...document.querySelectorAll('.rn-merge .rn-merge-files code')].map(c => c.textContent),
        more: document.querySelector('.rn-merge .rn-merge-files').textContent.includes('and 1 more'),
        rows: Object.fromEntries([...document.querySelectorAll('.rn-stack-merge')].map(u => [u.dataset.merge, [...u.children].map(li => li.dataset.outcome + '|' + li.textContent.trim())])),
        imgs: document.querySelectorAll('.rn-stack img').length, buttons: [...document.querySelectorAll('.rn-stack button')].map(b => b.textContent.trim())})""")
    results[f"{t}: the merge check lists each pair with its outcome"] = [p.split("|")[0] for p in got["pairs"]] == ["conflicts", "clean", "clean", "notChecked"] and "T1 and T2 do not merge cleanly: 4 files" in got["text"] and "T1 and T3 merge cleanly" in got["text"] and "T3 and the project's master (fedcba98) not checked: git took longer than 20 s" in got["text"]
    results[f"{t}: the merge check says nothing was merged and the owner decides"] = "nothing was merged, rebased or reordered. You decide." in got["text"]
    results[f"{t}: the conflicting files are listed as text, hostile names included, with the count of the rest"] = got["files"] == FILES and got["more"]
    rows = got["rows"]
    results[f"{t}: each stack row shows its own pairs from its side"] = rows.get("T1", [""])[0].startswith("conflicts|With T2: does not merge cleanly: 4 files") and rows.get("T2", [""])[0].startswith("conflicts|With T1: does not merge cleanly") and rows.get("T3") == ["clean|With T1: merges cleanly", "clean|With T2: merges cleanly", "notChecked|With the project's master (fedcba98): not checked: git took longer than 20 s"]
    results[f"{t}: a file name from the repository is never markup"] = got["imgs"] == 0 and await page.js("window.__pwned === undefined")
    results[f"{t}: nothing on the page merges or resolves"] = not any(w in b.lower() for b in got["buttons"] for w in ("merge", "resolve", "rebase"))
    await page.shot(f"merge-{theme}")
    await page.js("document.querySelector('.rn-run[data-run=run_eeee2]').click()")
    await page.until("!!document.querySelector('.rn-merge-note')", "the refused check")
    results[f"{t}: a refused check says why and lists no pair"] = await page.js(TXT(".rn-merge-note")) == "not checked: this repository configures a merge driver, which is a program KAgent will not run" and await page.js("document.querySelectorAll('.rn-merge-pair, .rn-stack-merge').length === 0")
    await page.js("document.querySelector('.rn-run[data-run=run_eeee1]').click()")
    await page.until("!!document.querySelector('.rn-merge-pair')", "back to the pairs")
    await env.size(700, 500)
    await page.js("window.dispatchEvent(new Event('resize'))")
    await asyncio.sleep(0.2)
    await lib.in_themes(page, results, f"{t.replace('1200x820', '700x500')}: the merge check fits the narrow width", "document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"merge-narrow-{theme}")
