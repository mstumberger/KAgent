#!/usr/bin/env python3
"""The Set up llama.cpp card of Settings -> Local models in headless Chrome against a mocked API (local-models.md section 13F.9): the plan
said before any click, the pin note, the foreign server left alone with its stop command as text, Confirm before every action, the request
being exactly {planId, routerAtStart}, a stop sentence, progress, the failed alert with its reason, the report, update, rollback and remove. The owner's own running server on the machine card (own_server_web_lib.py).
The routes are answered by local_setup_web_lib.py alone. Run from the repo root after a build of the current tree."""
import tempfile
import asyncio, json, sys
import picker_web_lib
from picker_web_lib import Env, calls, report
from library_web_lib import LLAMA, build, got, press
from local_setup_web_lib import FOREIGN, NEWER, PLAN, RT, rt_view
from own_server_web_lib import own_server

SHOTS = tempfile.gettempdir() + "/kagent-setup-shots"


async def main():
    results = {}
    async with Env("kagent-setup", SHOTS) as env:
        page = env.page

        async def show(theme, name, view, w=1200, h=820, **cfg):
            await env.size(w, h)
            await env.open(theme, ready=".ui-status-card, .lm-setup", hash=LLAMA, local=view, **cfg)
            await page.shot(f"{name}-{theme}-{w}x{h}")

        # ---- Set up llama.cpp
        sc = "document.querySelector('[aria-label=\"Set up llama.cpp\"]')"
        for theme in ("dark", "light"):
            RT["plan"], RT["view"] = PLAN, rt_view()
            await show(theme, "setup", build(installed=["qwen2.5:7b-instruct"]))
            t = f"{theme}/set up llama.cpp"
            await page.until(f"!!{sc} && !!{sc}.querySelector('.lm-setup-plan')", "the setup plan")
            results[f"{t}: before any click it says the tag, the backend and why, the files with sizes, the host, the folder, the disk"] = await page.js(f"(() => {{ const c = {sc}.textContent; return c.includes('b13435') && c.includes('cuda-12.8') && c.includes('older than 13.5') && c.includes('llama-b13435-bin-ubuntu-cuda-12.8-x64.tar.gz') && c.includes('cudart-llama-b13435') && c.includes('232 MB') && c.includes('github.com') && c.includes('/d/llama/builds/b13435-cuda-12.8') && c.includes('2.3 GB needed') && c.includes('64.5 GB free'); }})()")
            results[f"{t}: the pin is said"] = await page.js(f"{sc}.querySelector('[data-pinned=\"1\"]').textContent === 'pinned by KAgent'")
            results[f"{t}: a foreign server is left alone: its program, port, unit, memory and the stop command are text for the owner"] = await page.js(f"(() => {{ const c = {sc}.querySelector('.lm-setup-server'); return {sc}.textContent.includes('is left alone') && c.textContent.includes('port 8080') && c.textContent.includes('llama-cpp-router.service') && c.textContent.includes('20.2 GB') && c.textContent.includes('pid 4242') && c.textContent.includes('leaves it alone') && c.textContent.includes('never runs it') && c.textContent.includes('systemctl --user stop llama-cpp-router.service'); }})()")
            results[f"{t}: before the click it says the load test is skipped when the free graphics memory is short"] = await page.js(f"(() => {{ const n = {sc}.querySelector('[data-load-note]'); return !!n && n.textContent.includes('20.2 GB') && n.textContent.includes('is skipped'); }})()")
            results[f"{t}: hostile text from the API is text and makes no element"] = await page.js(f"{sc}.textContent.includes('<img src=x onerror=alert(1)>') && !{sc}.querySelector('img')")
            await page.shot(f"setup-plan-{theme}")
            n0 = len(calls())
            await press(page, sc, "Set up llama.cpp")
            await page.until("!!document.querySelector('.ui-confirm')", "the setup confirmation")
            results[f"{t}: Set up asks first, names what is downloaded and written, and posts nothing yet"] = await page.js("(() => { const c = document.querySelector('.ui-confirm').textContent; return c.includes('github.com') && c.includes('installed.json') && c.includes('is not touched'); })()") and not any(c.startswith("POST /api/local-models/runtime/setup") for c in calls()[n0:])
            await page.js("document.querySelector('.ui-confirm button.primary').click()")
            await got('POST /api/local-models/runtime/setup {"planId": "pl1", "routerAtStart": false}')
            results[f"{t}: the request is exactly the plan id and the tick (off)"] = True
            # The tick on: the body says so, and nothing else is in it.
            await show(theme, "setup", build(installed=["qwen2.5:7b-instruct"]))
            await page.until(f"!!{sc}.querySelector('.lm-setup-plan')", "the plan again")
            await page.js(f"{sc}.querySelector('[role=switch], input[type=checkbox]').click()")
            await press(page, sc, "Set up llama.cpp")
            await page.until("!!document.querySelector('.ui-confirm')", "the confirmation with the tick")
            results[f"{t}: with the tick the confirmation says the setting is turned on"] = await page.js("document.querySelector('.ui-confirm').textContent.includes('models.routerAtStart')")
            await page.js("document.querySelector('.ui-confirm button.primary').click()")
            await got('POST /api/local-models/runtime/setup {"planId": "pl1", "routerAtStart": true}')
            posts = [c for c in calls() if c.startswith("POST /api/local-models/runtime/setup ")]
            results[f"{t}: no other key is ever sent"] = all(set(json.loads(c.split(" ", 2)[2])) == {"planId", "routerAtStart"} for c in posts)

            # A stop sentence from the plan disables the button and is an alert.
            RT["plan"] = dict(PLAN, stop="install the NVIDIA driver from your distribution, then press Refresh", planId=None)
            await show(theme, "setup", build(installed=["qwen2.5:7b-instruct"]))
            await page.until(f"!!{sc}.querySelector('[data-stop]')", "the stop sentence")
            results[f"{t}: a stop sentence is shown as an alert and Set up is disabled"] = await page.js(f"(() => {{ const b = [...{sc}.querySelectorAll('button')].find(x => x.textContent === 'Set up llama.cpp'); return b.disabled && {sc}.querySelector('[data-stop]').getAttribute('role') === 'alert' && {sc}.querySelector('[data-stop]').textContent.includes('NVIDIA driver'); }})()")

            # Downloading: progress of the group's rows; then the report.
            RT["plan"], RT["view"] = PLAN, rt_view(phase="downloading")
            await show(theme, "setup", build(installed=["qwen2.5:7b-instruct"]))
            await page.until(f"!!{sc}.querySelector('.lm-setup-progress')", "the downloading phase")
            row_ = {"id": "llama-x", "repo": "llama", "file": PLAN["assets"][0]["name"], "dest": "/d/x", "sizeBytes": 1000, "sha256": "ab" * 32, "doneBytes": 250, "state": "downloading"}
            await page.js(f"window.__emit({json.dumps({'type': 'modelDownloadsChanged', 'downloads': [row_]})})")
            await page.until(f"{sc}.querySelector('[role=progressbar]')?.getAttribute('aria-valuenow') === '25'", "the progress")
            results[f"{t}: while it downloads the phase and the progress of the archive show, Set up is not offered as ready"] = await page.js(f"{sc}.textContent.includes('Downloading the archives') && [...{sc}.querySelectorAll('button')].find(x => x.textContent === 'Set up llama.cpp').disabled")
            await page.shot(f"setup-progress-{theme}")
            RT["view"] = rt_view(phase="failed", error="the archive did not match its published SHA-256 and was deleted")
            await page.js("window.__emit({type: 'llamaSetupChanged'})")
            await page.until(f"!!{sc}.querySelector('[data-failed]')", "the failed phase")
            results[f"{t}: a failed setup is an alert that shows the reason from the daemon"] = await page.js(f"{sc}.querySelector('[data-failed]').getAttribute('role') === 'alert' && {sc}.textContent.includes('did not match its published SHA-256')")
            said = {"build": {"tag": "b13435", "backend": "cuda-12.8"}, "router": {"state": "running"}, "loadTest": {"result": "passed", "model": "qwen4", "why": None}, "routerAtStart": False, "note": None}
            RT["view"] = rt_view(phase="idle", active={"tag": "b13435", "backend": "cuda-12.8"}, source="kagent", report=said)
            await page.js("window.__emit({type: 'llamaSetupChanged'})")
            await page.until(f"!!{sc}.querySelector('.lm-setup-report')", "the report")
            results[f"{t}: the report says the router and the load test, and Set up is gone"] = await page.js(f"(() => {{ const c = {sc}; return c.querySelector('[data-load=passed]').textContent.includes('qwen4') && c.querySelector('[data-router=running]') && ![...c.querySelectorAll('button')].some(x => x.textContent === 'Set up llama.cpp'); }})()")
            said["loadTest"] = {"result": "skipped", "model": None, "why": "no model in the library yet: <b>x</b>"}
            RT["view"] = rt_view(active={"tag": "b13435", "backend": "cuda-12.8"}, previous={"tag": "b13000", "backend": "cuda-12.8"}, source="kagent", report=said)
            await page.js("window.__emit({type: 'llamaSetupChanged'})")
            await page.until(f"!!{sc}.querySelector('[data-load=skipped]')", "the skipped load test")
            results[f"{t}: a skipped load test says why, as text"] = await page.js(f"{sc}.querySelector('[data-load=skipped]').textContent.includes('no model in the library yet: <b>x</b>') && !{sc}.querySelector('b + b, .lm-setup-report b')")
            await page.shot(f"setup-installed-{theme}")

            # Update, Roll back, Remove: each asks first and calls its route.
            await press(page, sc, "Check for a newer build")
            await page.until(f"[...{sc}.querySelectorAll('button')].some(x => x.textContent === 'Update to b13638')", "the update button")
            results[f"{t}: a newer tag that is not pinned says its digest is GitHub's"] = await page.js(f"{sc}.textContent.includes('digest from GitHub, not pinned by KAgent')")
            n0 = len(calls())
            await press(page, sc, "Update to b13638")
            await page.until("!!document.querySelector('.ui-confirm')", "the update confirmation")
            results[f"{t}: Update asks first and says the router stops and a running local chat ends"] = await page.js("document.querySelector('.ui-confirm').textContent.includes('router stops') && document.querySelector('.ui-confirm').textContent.includes('local chat ends')") and not any(c.startswith("POST") for c in calls()[n0:])
            await page.js("document.querySelector('.ui-confirm button.primary').click()")
            await got('POST /api/local-models/runtime/setup {"planId": "pl2", "routerAtStart": false}')
            await page.until(f"[...{sc}.querySelectorAll('button')].every(b => !b.disabled)", "the update's own read")
            await press(page, sc, "Roll back to b13000")
            await page.until("!!document.querySelector('.ui-confirm')", "the rollback confirmation")
            results[f"{t}: Roll back says the router stops and a running chat with a local model ends"] = await page.js("(() => { const c = document.querySelector('.ui-confirm').textContent; return c.includes('router stops') && c.includes('chat with a local model ends'); })()")
            await page.js("document.querySelector('.ui-confirm button.primary').click()")
            await got("POST /api/local-models/runtime/rollback")
            results[f"{t}: Roll back asks first and calls the rollback route"] = True
            await page.until(f"[...{sc}.querySelectorAll('button')].every(b => !b.disabled)", "the rollback's own read")
            n0 = len(calls())
            await press(page, sc, "Remove")
            await page.until("!!document.querySelector('.ui-confirm')", "the remove confirmation")
            results[f"{t}: Remove says the router stops and a running chat with a local model ends"] = await page.js("document.querySelector('.ui-confirm').textContent.includes('router stops') && document.querySelector('.ui-confirm').textContent.includes('chat with a local model ends')")
            results[f"{t}: Remove asks first and says PATH, your own server and the models are not touched"] = await page.js("document.querySelector('.ui-confirm').textContent.includes('your own server') && document.querySelector('.ui-confirm').textContent.includes('not touched')") and not any(c.startswith("DELETE") for c in calls()[n0:])
            await page.js("document.querySelector('.ui-confirm button.danger').click()")
            await got("DELETE /api/local-models/runtime")
            results[f"{t}: after the confirmation the daemon is asked to remove"] = True
        RT["plan"], RT["view"] = PLAN, rt_view()
        await own_server(page, show, results)

        results["no console errors"] = not page.errors
        if page.errors:
            print("ERRORS", page.errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
