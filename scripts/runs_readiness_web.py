"""Watching a pushed task's pull request on the run page (pr-readiness.md section 8), a part of test-runs-web.py: off, the field and Watch
only on a pushed task, a ready and a blocked watch (hostile check names are text, never markup), a paused and an ended one, Check now and
Stop post the owner's routes. Dark and light at 1200x820. The daemon's answers are the mock's: from documentation, not recorded."""
import asyncio, json

import picker_web_lib as lib
from picker_web_lib import calls
from runs_push_web import run

HOSTILE = "<img src=x onerror=window.__pwned=1>"
BASE = "/api/runs/run_ffff1/pulls/"
STATE = {"watches": {}}


def overview(enabled=True):
    return {"enabled": enabled, "ghStatus": {"state": "found", "path": "/usr/bin/gh"}, "calls": {"used": 4, "cap": 120, "resetsAt": None}, "watches": list(STATE["watches"].values())}


def watch(task, number, verdict, state=None, reasons=(), names=(), last_error="", checked="2026-12-23T06:55:00Z"):
    return {"id": f"run_ffff1/{task}", "run": "run_ffff1", "task": task, "repo": "owner/repo", "number": number, "branch": f"kagent/run_ffff1/{task.lower()}", "base": "main",
            "started": "2026-12-23T06:00:00Z", "endsAt": "2026-12-30T06:00:00Z", "state": state or {"kind": "watching"}, "checkedAt": checked, "lastError": last_error,
            "status": {"verdict": verdict, "reasons": [{"code": "checksFailing", "names": list(names), "more": 0}] if names else [], "notes": [], "head": "0123456789abcdef0123456789abcdef01234567", "readAt": checked},
            "link": f"https://github.com/owner/repo/pull/{number}", "repoShown": "owner/repo", "phrases": list(reasons), "notePhrases": [], "headShort": "01234567"}


def install():
    if getattr(lib, "_readiness_wrapped", False):
        return
    inner = lib.runs_route

    def wrapped(method, path, body):
        if path.startswith(BASE) and "/watch" in path:
            task = path[len(BASE):].split("/")[0]
            lib.CALLS.append(f"{method} {path}" + (f" {json.dumps(body, sort_keys=True)}" if body else ""))
            if method == "POST" and path.endswith("/watch"):
                STATE["watches"][task] = watch(task, int(body["pr"]), "ready")
            elif method == "POST":
                STATE["watches"][task]["checkedAt"] = "2026-12-23T07:00:00Z"
            elif method == "DELETE":
                STATE["watches"][task]["state"] = {"kind": "ended", "code": "stopped"}
            lib.READINESS = overview()
            return 200, STATE["watches"][task]
        return inner(method, path, body)

    lib.runs_route = wrapped
    lib._readiness_wrapped = True


async def open_run(env, theme, cfg):
    page = env.page
    await env.open(theme, hash="&view=runs", **dict(cfg, runs=[run()], run_children={}, run_diffs={}, details={}))
    await page.until("document.querySelectorAll('.rn-run').length === 1", "the runs")
    await page.js("document.querySelector('.rn-run[data-run=run_ffff1]').click()")
    await page.until("!!document.querySelector('.rn-push[data-push=T2]')", "the push cards")


async def readiness_checks(env, results, theme, cfg):
    install()
    page = env.page
    t = f"{theme} 1200x820"
    await env.size(1200, 820)
    STATE["watches"] = {}
    lib.READINESS = None
    await open_run(env, theme, cfg)
    await page.until("!!document.querySelector('.rn-push[data-push=T2] .rn-watch-off')", "the off line")
    results[f"{t}: with watching off the pushed task says so and has no field"] = await page.js("document.querySelectorAll('[data-readiness]').length === 0 && document.querySelector('.rn-push[data-push=T2] .rn-watch-off').textContent.includes('off')")
    lib.READINESS = overview()
    await open_run(env, theme, cfg)
    await page.until("!!document.querySelector('[data-readiness=T2] input') && !!document.querySelector('[data-readiness=T3]')", "the field of both pushed tasks")
    results[f"{t}: the field and Watch show only on a pushed task"] = await page.js("document.querySelectorAll('[data-readiness]').length === 2 && !document.querySelector('.rn-push[data-push=T1] [data-readiness]') && !document.querySelector('.rn-push[data-push=T4] [data-readiness]')")
    results[f"{t}: Watch waits for a number and the line says KAgent never merges"] = await page.js("(() => { const b = document.querySelector('[data-readiness=T2] button.primary'); return b.disabled && document.querySelector('[data-readiness=T2]').textContent.includes('never merges'); })()")
    await page.js("""(() => { const i = document.querySelector('[data-readiness=T2] input'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
        i.focus(); set.call(i, '12'); i.dispatchEvent(new Event('input', {bubbles: true})); })()""")
    await page.js("document.querySelector('[data-readiness=T2] button.primary').click()")
    await page.until("!!document.querySelector('[data-readiness=T2] .rn-watch')", "the watch")
    results[f"{t}: Watch posts the typed number to the owner's route"] = f'POST {BASE}T2/watch {{"pr": "12"}}' in calls()
    shown = await page.js("(() => { const w = document.querySelector('[data-readiness=T2]'); const a = w.querySelector('a'); return {text: w.textContent, href: a ? a.href : '', rel: a ? a.rel : '', input: !!w.querySelector('input')}; })()")
    results[f"{t}: a ready watch shows its word, the link built by the daemon and no field"] = "Ready" in shown["text"] and shown["href"] == "https://github.com/owner/repo/pull/12" and "noreferrer" in shown["rel"] and not shown["input"]
    await page.shot(f"readiness-ready-{theme}")
    await page.js("[...document.querySelectorAll('[data-readiness=T2] button')].find(b => b.textContent === 'Check now').click()")
    await asyncio.sleep(0.4)
    results[f"{t}: Check now posts the owner's route"] = f"POST {BASE}T2/watch/check" in calls()
    STATE["watches"]["T3"] = watch("T3", 13, "blocked", reasons=["2 required checks fail"], names=[HOSTILE, "lint \u202e"], last_error=f"gh said {HOSTILE}")
    lib.READINESS = overview()
    await open_run(env, theme, cfg)
    await page.until("!!document.querySelector('[data-readiness=T3] .rn-watch')", "the blocked watch")
    blocked = await page.js("(() => { const w = document.querySelector('[data-readiness=T3]'); return {text: w.textContent, imgs: w.querySelectorAll('img').length, pwned: window.__pwned === undefined, links: w.querySelectorAll('a').length}; })()")
    results[f"{t}: a blocked watch shows the fixed reason and the check names as text, never markup"] = "Blocked" in blocked["text"] and "2 required checks fail" in blocked["text"] and HOSTILE in blocked["text"] and blocked["imgs"] == 0 and blocked["pwned"]
    results[f"{t}: gh's last complaint is text in its own block"] = await page.js("document.querySelector('[data-readiness=T3] .rn-watch-error').textContent.includes('gh said')")
    STATE["watches"]["T3"]["state"] = {"kind": "paused", "code": "notLoggedIn", "until": None}
    lib.READINESS = overview()
    await open_run(env, theme, cfg)
    await page.until("!!document.querySelector('[data-readiness=T3] .rn-watch')", "the paused watch")
    results[f"{t}: a paused watch says why"] = await page.js("document.querySelector('[data-readiness=T3]').textContent.includes('Paused: gh is not logged in')")
    await page.js("[...document.querySelectorAll('[data-readiness=T2] button')].find(b => b.textContent === 'Stop watching').click()")
    await page.until("document.querySelector('[data-readiness=T2]').textContent.includes('Ended: stopped by you')", "the stopped watch")
    results[f"{t}: Stop watching sends DELETE and the watch shows how it ended with Watch again"] = f"DELETE {BASE}T2/watch" in calls() and await page.js("[...document.querySelectorAll('[data-readiness=T2] button')].some(b => b.textContent === 'Watch again') && ![...document.querySelectorAll('[data-readiness=T2] button')].some(b => b.textContent === 'Check now')")
    await page.shot(f"readiness-ended-{theme}")
    lib.READINESS = None
