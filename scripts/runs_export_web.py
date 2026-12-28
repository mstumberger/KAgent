"""Export of a run (workflows.md section 33), a part of test-runs-web.py: the card of the Overview tab, the button that posts to the export route
and the line with the path the mock answers, and a refusal shown in the daemon's words. Dark, light and 360 px."""
import asyncio

import picker_web_lib as lib
from picker_web_lib import calls
from runs_pins_web import PINNED, TXT

WRITTEN = "/home/me/Documents/KAgent/runs/run_pppp1-2026-12-04.tar.gz"
FAIL = {"on": False}


def install():
    if getattr(lib, "_export_wrapped", False):
        return
    inner = lib.runs_route

    def wrapped(method, path, body):
        if method == "POST" and path == "/api/runs/run_pppp1/export":
            lib.CALLS.append(f"POST {path}")
            if FAIL["on"]:
                return 500, {"error": {"code": "internal", "message": "the export was not written: the disk is full"}}
            return 200, {"path": WRITTEN, "files": 9, "bytes": 20480}
        return inner(method, path, body)

    lib.runs_route = wrapped
    lib._export_wrapped = True


async def export_checks(env, results, theme, cfg):
    install()
    page = env.page
    t = f"{theme} export"
    await env.size(1200, 820)
    await env.open(theme, hash="&view=runs", **dict(cfg, runs=[PINNED], run_children={}, run_diffs={}, details={}))
    await page.until("document.querySelectorAll('.rn-run').length === 1", "the run")
    await page.js("document.querySelector('.rn-run[data-run=run_pppp1]').click()")
    await page.until("!!document.querySelector('[data-testid=run-export-button]')", "the export card")
    results[f"{t}: nothing is written until the owner presses Export"] = not [c for c in calls() if c.endswith("/export")] and await page.js("!document.querySelector('[data-testid=run-export-done]')")
    await page.js("document.querySelector('[data-testid=run-export-button]').click()")
    await page.until("!!document.querySelector('[data-testid=run-export-done]')", "the path")
    said = await page.js(TXT("[data-testid=run-export-done]"))
    results[f"{t}: Export posts to the export route and the card says the path, the files, the size and the removed secrets"] = "POST /api/runs/run_pppp1/export" in calls() and said == f"Written to {WRITTEN} (9 files, 20 KB). What looks like a secret was removed. Your memory, the conversation's digest, and the system text around each worker's own instructions are left out. A bare login or name inside tool output can stay. Read an export before you share it. KAgent's file tools treat the folder as its own data; a command in the shell can still read it."
    FAIL["on"] = True
    await page.js("document.querySelector('[data-testid=run-export-button]').click()")
    await page.until("document.body.innerText.includes('the disk is full')", "the refusal")
    results[f"{t}: a failed export says why and no old path stays"] = await page.js("!document.querySelector('[data-testid=run-export-done]')")
    FAIL["on"] = False
    await env.size(360, 600)
    await asyncio.sleep(0.2)
    results[f"{t}: at 360 px the card does not scroll sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth + 1")
    await env.size(1200, 820)
