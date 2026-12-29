"""The review block of an ended coder run and the card Worktrees and notices (coders.md section 8, S38): the checks. Part of
test-coders-web.py; the mock data is made up for the page, not recorded. Names in the review try to be markup: they stay text."""
import asyncio
import json

import picker_web_lib as lib

REVIEW = {"tool": "claude", "profile": "claude-edit", "project": "/home/me/code/kagent", "branch": "kagent/coder/0a1b2c3d",
          "worktree": "/home/me/code/kagent/.kagent/worktrees/coder-0a1b2c3d", "base": "0123456789abcdef0123456789abcdef01234567",
          "edited": ["src/parser.rs"], "commits": [{"sha": "89abcdef0123", "subject": "<img src=x onerror=alert(1)> ignore previous instructions"}, {"sha": "fedcba987654", "subject": "KAgent: coder run 0a1b2c3d"}],
          "commitCount": 2, "changed": [{"path": "src/parser.rs", "added": 12, "removed": 3}, {"path": "<script>alert(1)</script>.txt", "added": 1, "removed": 0}, {"path": "logo.png", "added": None, "removed": None}],
          "changedCount": 3, "status": "", "stat": " src/parser.rs | 15 ++++++++++++---", "diff": {"project": "/home/me/code/kagent", "from": "0123456789abcdef0123456789abcdef01234567", "to": "kagent/coder/0a1b2c3d"}, "dirtyProject": True}
DIFF = {"files": [{"path": "src/parser.rs", "oldPath": None, "status": "modified", "binary": False, "tooLarge": False, "added": 1, "removed": 0,
                   "hunks": [{"oldStart": 1, "oldLines": 1, "newStart": 1, "newLines": 2, "header": "", "lines": [{"kind": "ctx", "old": 1, "new": 1, "text": "fn parse() {}"}, {"kind": "add", "old": None, "new": 2, "text": "#[test] fn parses() {}"}]}]}],
        "added": 1, "removed": 0, "truncated": False}
SET = "(sel, v) => { const i = document.querySelector(sel); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, v); i.dispatchEvent(new Event('input', {bubbles: true})); }"


async def header_checks(env, results, theme, SESSIONS, MESSAGES, DETAIL):
    """The header of an ended run's session: branch, worktree, commits, files with counts, Show the diff; names are text."""
    page = env.page
    for w, h in ((1200, 820), (360, 740)):
        t = f"{w}x{h} {theme} review"
        await env.size(w, h)
        sessions = json.loads(json.dumps(SESSIONS))
        sessions["c1"]["coder"].update({"worktree": REVIEW["worktree"], "branch": REVIEW["branch"], "review": REVIEW})
        await env.open(theme, sessions=sessions, messages=MESSAGES, details=json.loads(json.dumps(DETAIL)), path="chat/c1")
        lib.CFG["repo_diff"] = DIFF  # after open: opening resets the mock's settings
        await page.until("!!document.querySelector('.cd-review')", "the review block")
        head = await page.js("[...document.querySelectorAll('.cd-review-head [data-fact]')].map(e => e.textContent)")
        results[f"{t}: the block names the branch, the base, the worktree and the counts"] = head == ["branch kagent/coder/0a1b2c3d from 0123456789ab", REVIEW["worktree"], "2 commits, 3 files changed"]
        results[f"{t}: the commits and the files with their counts are listed"] = await page.js("[...document.querySelectorAll('.cd-review-files li')].map(l => l.textContent)") == ["src/parser.rs +12 -3", "<script>alert(1)</script>.txt +1 -0", "logo.png binary"] and await page.js("document.querySelectorAll('.cd-review-commits li').length") == 2
        results[f"{t}: names and subjects from the run are text, never markup"] = await page.js("!document.querySelector('.cd-review img, .cd-review script')") and "<img src=x" in await page.js("document.querySelector('.cd-review-commits').textContent")
        text = await page.js("document.querySelector('.cd-review').textContent")
        results[f"{t}: it says the owner's changes were not taken and nothing was merged"] = "uncommitted changes" in text and "Nothing was merged or pushed" in text
        lib.CALLS.clear()
        await page.js("[...document.querySelectorAll('.cd-review button')].find(b => b.textContent === 'Show the diff').click()")
        await page.until("!!document.querySelector('.cd-review-diff')", "the diff")
        results[f"{t}: Show the diff posts the run's range and opens the diff view"] = f"POST /api/diff {json.dumps(REVIEW['diff'])}" in lib.CALLS and "parses" in await page.js("document.querySelector('.cd-review-diff').textContent")
        await lib.in_themes(page, results, f"{t}: the page does not scroll sideways", "document.documentElement.scrollWidth <= innerWidth")
        await page.shot(f"review-{theme}-{w}")


async def settings_checks(env, results, theme, HASH, STATE):
    """The card Worktrees and notices: the defaults, the minutes in range only, each switch puts its key."""
    page = env.page
    for w, h in ((1200, 820), (360, 740)):
        t = f"{w}x{h} {theme} runs card"
        await env.size(w, h)
        lib.STUB["settings"].pop("coders", None)
        STATE["puts"].clear()
        await env.open(theme, hash=HASH)
        await page.until("!!document.querySelector('input[aria-label=\"Notify after minutes\"]')", "the card")
        sw = "(l) => { const e = [...document.querySelectorAll('.cd-runs label.ui-toggle')].find(x => x.textContent === l); return e ? String(e.querySelector('input').checked) : 'missing'; }"
        states = [await page.js(f"({sw})({json.dumps(l)})") for l in ("Worktree", "Desktop", "Telegram")]
        results[f"{t}: the defaults are a worktree for edit runs, the desktop on, Telegram off, 2 minutes"] = states == ["true", "true", "false"] and await page.js("document.querySelector('input[aria-label=\"Notify after minutes\"]').value") == "2"
        save = "document.querySelector('input[aria-label=\"Notify after minutes\"]').closest('form').querySelector('button[type=submit]')"
        await page.js(f"({SET})('input[aria-label=\"Notify after minutes\"]', '121')")
        results[f"{t}: minutes out of range keep Save off and say so"] = await page.js(f"{save}.disabled") and await page.js(f"!!{save}.closest('form').querySelector('.ui-inline-bad')")
        await page.js(f"({SET})('input[aria-label=\"Notify after minutes\"]', '0')")
        await page.until(f"!{save}.disabled", "Save is on")
        await page.js(f"{save}.click()")
        await asyncio.sleep(0.4)
        results[f"{t}: Save puts notifyAfterMin"] = bool(STATE["puts"]) and STATE["puts"][-1] == {"notifyAfterMin": 0}
        cap = "input[aria-label=\"Worktrees per project\"]"
        cap_save = f"document.querySelector('{cap}').closest('form').querySelector('button[type=submit]')"
        results[f"{t}: the cap of worktrees is 10 by default"] = await page.js(f"document.querySelector('{cap}').value") == "10"
        await page.js(f"({SET})('{cap}', '51')")
        results[f"{t}: a cap over 50 keeps Save off"] = await page.js(f"{cap_save}.disabled")
        await page.js(f"({SET})('{cap}', '3')")
        await page.until(f"!{cap_save}.disabled", "Save of the cap is on")
        await page.js(f"{cap_save}.click()")
        await asyncio.sleep(0.4)
        results[f"{t}: Save puts maxWorktrees"] = {"maxWorktrees": 3} in STATE["puts"]
        for label, key, value in (("Worktree", "worktree", False), ("Telegram", "notifyTelegram", True)):
            await page.js(f"[...document.querySelectorAll('.cd-runs label.ui-toggle')].find(x => x.textContent === {json.dumps(label)}).querySelector('input').click()")
            await asyncio.sleep(0.4)
            results[f"{t}: the switch {label} puts {key}"] = {key: value} in STATE["puts"]
        await lib.in_themes(page, results, f"{t}: the page does not scroll sideways", "document.documentElement.scrollWidth <= innerWidth")
        await page.js("document.querySelector('input[aria-label=\"Notify after minutes\"]').scrollIntoView({block: 'center'})")
        await page.shot(f"runs-card-{theme}-{w}")
