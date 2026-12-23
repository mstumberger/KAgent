#!/usr/bin/env python3
"""S47: the Local models page in headless Chrome against a mocked API.

The mock and the page driver are picker_web_lib.py (its local models routes answer the view, a download, a cancel, a removal and
the "Use for ..." save). Checks: each fit chip, the Recommended badge, a running download with progress, Cancel, a failed one
with Retry (a read that began before it does not put the failed row back), Remove, "Use for vision", the no-GPU state and the no-Ollama state, and the
move of Ollama's models to llama.cpp (local-models.md section 13D: no preview until the owner presses Preview, Apply with the plan id,
progress, Cancel, the report, Undo and Continue; its routes are answered by the mock alone); dark and light at 1200x820 and 700x500. Screenshots
go to /tmp/kagent-s47-shots/ (the library, the Hub and the runtimes are in test-library-web.py). Run from the repo root after a build of the current tree (KAGENT_DIST=<dir> names a build elsewhere,
so the owner's web/dist is left alone)."""
import tempfile
import asyncio, json, sys
import picker_web_lib
from picker_web_lib import Env, calls, configure, held, hold, local, release, report
from library_web_lib import CARDS, FITS, HASH, RECOMMENDED, SHIPPED, build, btn, got, place, press, row


SHOTS = tempfile.gettempdir() + "/kagent-s47-shots"

# The move from Ollama (local-models.md section 13D): every route of it is answered here, never by the test daemon, so no run of the
# suite reads an Ollama folder of this machine.
MIG = {"runs": []}
PREVIEW = {
    "planId": "p1", "ollamaFolder": "/home/me/.ollama/models", "folderFound": True, "candidates": [], "ollamaRunning": True,
    "router": {"installed": True, "providerId": "local"},
    "models": [
        {"name": "qwen2.5:7b-instruct", "digest": "ab" * 32, "sizeMb": 4683, "kind": "chat", "action": "link", "reason": None, "target": "/m/from-ollama/qwen2.5-7b-instruct/qwen2.5-7b-instruct.gguf", "presetId": "qwen2.5-7b-instruct", "projector": "none", "chatTemplate": True, "split": 1},
        {"name": "gemma3:4b", "digest": "cd" * 32, "sizeMb": 3300, "kind": "chat", "action": "link", "reason": "its projector may be merged into the model file: it is moved as a chat model without vision, and only after the router loaded it", "target": "/m/from-ollama/gemma3-4b/gemma3-4b.gguf", "presetId": "gemma3-4b", "projector": "maybeMerged", "chatTemplate": True, "split": 1},
        {"name": "big:70b", "digest": "ef" * 32, "sizeMb": 40000, "kind": "chat", "action": "copyIfAllowed", "reason": "Ollama's folder is on another file system", "target": "/m/from-ollama/big-70b/big-70b.gguf", "presetId": "big-70b", "projector": "none", "chatTemplate": True, "split": 1},
        {"name": "nomic-embed-text:latest", "digest": "12" * 32, "sizeMb": 274, "kind": "embedding", "action": "skip", "reason": "an embedding model: embeddings stay on Ollama in this version", "target": None, "presetId": None, "projector": "none", "chatTemplate": False, "split": 1},
    ],
    "refs": [
        {"at": "chatModel", "old": "ollama::qwen2.5:7b-instruct", "new": "local::qwen2.5-7b-instruct", "why": "moves after the router loaded the file"},
        {"at": "memory.embeddingModel", "old": "ollama::nomic-embed-text:latest", "new": None, "why": "embeddings stay on Ollama in this version (local-models.md section 13D.6)"},
    ],
    "projectRules": [{"folder": "/home/me/code/kagent", "providers": ["ollama"], "add": "local"}],
    "providers": [{"id": "ollama", "name": "Ollama", "local": True, "enabled": True, "disableAfter": False, "keptBy": ["memory.embeddingModel (ollama::nomic-embed-text:latest)"]}],
    "ownerValues": [{"ref": "ollama::qwen2.5:7b-instruct", "model": "qwen2.5:7b-instruct", "values": {"contextWindow": 16384}}],
    "notes": [], "diskNeededMb": 40000, "freeMb": 120000,
}


def mig_run(state, **kw):
    r = {"id": "ollama-20261223-090000", "state": state, "step": "files", "startedAt": "2026-12-23T08:00:00Z", "endedAt": None, "folder": "/home/me/.ollama/models", "copy": False, "attempt": "apply",
         "progress": None, "error": None, "report": None, "backup": {"path": "/d/migrations/ollama-20261223-090000/backup", "present": True}, "newest": True}
    r.update(kw)
    return r


REPORT = {"models": [{"name": "qwen2.5:7b-instruct", "target": "/m/x.gguf", "how": "link", "presetId": "qwen2.5-7b-instruct", "loaded": True, "result": "moved", "reason": None},
                     {"name": "gemma3:4b", "target": "/m/g.gguf", "how": "link", "presetId": "gemma3-4b", "loaded": False, "result": "kept", "reason": "the router could not run it (it failed to load, exit code 1); every reference stays on Ollama"}],
          "refs": [{"at": "chatModel", "old": "ollama::qwen2.5:7b-instruct", "new": "local::qwen2.5-7b-instruct", "result": "rewritten", "why": "the router loaded it"}],
          "projectRules": [], "providers": [{"id": "ollama", "disabled": False, "keptBy": ["memory.embeddingModel"]}],
          "restore": ["cp -p '/d/migrations/ollama-20261223-090000/backup/settings.json' '/c/settings.json'"]}


def migrate_route(method, path, body):
    if not path.startswith("/api/local-models/migrate"):
        return None
    line = f"{method} {path}" + (f" {json.dumps(body)}" if body else "")
    picker_web_lib.CALLS.append(line)
    if path == "/api/local-models/migrate" and method == "GET":
        return 200, PREVIEW
    if path == "/api/local-models/migrate" and method == "POST":
        MIG["runs"] = [mig_run("running")]
        return 202, {"id": "ollama-20261223-090000"}
    if path == "/api/local-models/migrate/runs":
        return 200, {"runs": MIG["runs"]}
    if method == "DELETE":
        return 204, b""
    if path.endswith(("/continue", "/undo")):
        return 202, {"id": "ollama-20261223-090000"}
    return 204, b""


picker_web_lib.ROUTES.append(migrate_route)

# Setting llama.cpp up (local-models.md section 13F.9): every route is answered here, never by a daemon.
FOREIGN = {"pid": 4242, "program": "/models/bench/llama-server <img src=x onerror=alert(1)>", "ports": [8080], "unit": "llama-cpp-router.service", "scope": "user", "children": 1, "stop": "systemctl --user stop llama-cpp-router.service", "vramMb": 20700}
PLAN = {"tag": "b13435", "pinned": True, "digestNote": None, "backend": "cuda-12.8", "why": "the driver supports CUDA 13.0, older than 13.5", "stop": None,
        "assets": [{"name": "llama-b13435-bin-ubuntu-cuda-12.8-x64.tar.gz", "size": 243208307, "sizeMb": 232, "sha256": "1d" * 32}, {"name": "cudart-llama-b13435-bin-ubuntu-cuda-12.8-x64.tar.gz", "size": 594379621, "sizeMb": 567, "sha256": "9c" * 32}],
        "host": "github.com", "folder": "/d/llama/builds/b13435-cuda-12.8", "staging": "/d/llama/staging", "diskNeededMb": 2400, "diskFreeMb": 66000, "writes": [],
        "foreign": [FOREIGN], "foreignNote": "A llama-server that is not KAgent's is left alone: KAgent never stops, changes or asks it anything. Stop it yourself with the command shown.", "active": None, "planId": "pl1"}
NEWER = dict(PLAN, tag="b13638", pinned=False, digestNote="digest from GitHub, not pinned by KAgent", planId="pl2", active={"tag": "b13435", "backend": "cuda-12.8"})
RT = {"plan": PLAN, "view": None}


def rt_view(**kw):
    v = {"backend": "cuda-12.8", "why": "x", "stop": None, "active": None, "previous": None, "recordError": None, "source": None, "path": None, "folder": "/d/llama",
         "phase": "idle", "report": None, "foreign": [FOREIGN], "units": []}
    v.update(kw)
    return v


RT["view"] = rt_view()


def runtime_route(method, path, body):
    if not path.startswith("/api/local-models/runtime"):
        return None
    picker_web_lib.CALLS.append(f"{method} {path}" + (f" {json.dumps(body)}" if body else ""))
    if path == "/api/local-models/runtime" and method == "GET":
        return 200, RT["view"]
    if path == "/api/local-models/runtime/setup" and method == "GET":
        return 200, RT["plan"]
    if path.startswith("/api/local-models/runtime/setup?tag=newest"):
        return 200, NEWER
    if path == "/api/local-models/runtime/setup" and method == "POST":
        return 202, b""
    if path == "/api/local-models/runtime/rollback":
        return 200, {"active": {"tag": "b13435", "backend": "cuda-12.8"}}
    return 204, b""


picker_web_lib.ROUTES.append(runtime_route)


async def main():
    results = {}
    async with Env("kagent-s47", SHOTS) as env:
        page = env.page

        async def show(theme, name, view, w=1200, h=820, **cfg):
            await env.size(w, h)
            await env.open(theme, ready=".lm-row, .lm-help, .ui-empty", hash=HASH, local=view, **cfg)
            await page.shot(f"{name}-{theme}-{w}x{h}")

        for theme in ("dark", "light"):
            # ---- the machine with a 12 GB card: every chip, the badge, the order, the installed model
            await show(theme, "rtx", build(installed=["qwen2.5:7b-instruct", "gemma3:4b"], others=["mistral:7b"]))
            t = f"{theme}/rtx"
            results[f"{t}: the page is the Local models section"] = await page.js("document.querySelector('.settings').dataset.section === 'local-models' && document.querySelector('.ui-section-head h2').textContent === 'Local models'")
            results[f"{t}: the machine card names the card, its free memory, RAM and Ollama"] = await page.js("(() => { const t = document.body.textContent; return t.includes('NVIDIA GeForce RTX 3060') && t.includes('9.3 GB free of 12.0 GB') && t.includes('62.5 GB') && t.includes('Running 0.9.1'); })()")
            results[f"{t}: the four jobs are groups"] = await page.js("['Chat','Vision','Embedding','Speech to text'].every(g => document.querySelector(`[aria-label=\"${g}\"]`))")
            chips = await page.js("[...document.querySelectorAll('.lm-row[data-fit]')].map(r => r.dataset.fit + ':' + r.querySelector('.ui-badge span').textContent)")
            results[f"{t}: a chip per row says Fits or Tight"] = all(c in ("fits:Fits", "tight:Tight") for c in chips) and "tight:Tight" in chips and "fits:Fits" in chips
            results[f"{t}: Recommended sits first in Chat (Llama 3.1)"] = await page.js("document.querySelector('[aria-label=\"Chat\"] .lm-row').dataset.id === 'llama3.1:8b' && document.querySelector('[aria-label=\"Chat\"] .lm-row').textContent.includes('Recommended')")
            results[f"{t}: Recommended sits first in Vision (Gemma 3 4B) and Embedding (BGE-M3)"] = await page.js("document.querySelector('[aria-label=\"Vision\"] .lm-row').dataset.id === 'gemma3:4b' && document.querySelector('[aria-label=\"Embedding\"] .lm-row').dataset.id === 'bge-m3'")
            results[f"{t}: only the picks carry the badge"] = await page.js("[...document.querySelectorAll('.lm-row[data-fit]')].filter(r => r.textContent.includes('Recommended')).length === 3")
            results[f"{t}: a tight model says what the other programs hold"] = await page.js(f"{row('Chat', 'qwen2.5:14b-instruct')}.textContent.includes('2738 MB are in use by other programs')")
            results[f"{t}: an installed chat model offers fallback and Brain, and Remove"] = await page.js(f"!!{btn('Chat', 'qwen2.5:7b-instruct', 'Use as fallback')} && !!{btn('Chat', 'qwen2.5:7b-instruct', 'Use as Brain')} && !!{btn('Chat', 'qwen2.5:7b-instruct', 'Remove')} && !{btn('Chat', 'qwen2.5:7b-instruct', 'Download')}")
            results[f"{t}: a chat model without tools is not offered as the Brain"] = await page.js(f"!!{btn('Chat', 'gemma3:4b', 'Use as fallback')} && !{btn('Chat', 'gemma3:4b', 'Use as Brain')}")
            results[f"{t}: an installed vision model offers Use for vision"] = await page.js(f"!!{btn('Vision', 'gemma3:4b', 'Use for vision')}")
            results[f"{t}: a speech model is listed with its note and no Download"] = await page.js(f"{row('Speech to text', 'whisper-small')}.textContent.includes('cannot use a local speech model yet') && {row('Speech to text', 'whisper-small')}.querySelectorAll('button').length === 0")
            results[f"{t}: other installed models are a plain list without buttons"] = await page.js("(() => { const ul = document.querySelector('.lm-others'); return ul.textContent.includes('mistral:7b') && ul.querySelectorAll('button').length === 0; })()")
            await page.js("document.querySelector('.ui-section-scroll').scrollTop = 99999")
            await asyncio.sleep(0.2)
            await page.shot(f"rtx-{theme}-bottom")

            # ---- too big, with the reason on the disabled Download
            tooBig = dict(FITS, **{k: "tooBig" for k in ("qwen2.5:7b-instruct", "qwen2.5:14b-instruct", "llama3.1:8b", "gemma3:12b", "llama3.2-vision:11b", "whisper-large-v3-turbo")}, **{"gemma3:4b": "tight"})
            await show(theme, "small", build(fits=tooBig, gpu="small", recommended={"bge-m3": ["embedding"]}))
            t = f"{theme}/4 GB"
            results[f"{t}: Too big is a grey chip and Download is disabled with the reason"] = await page.js(f"(() => {{ const r = {row('Chat', 'qwen2.5:14b-instruct')}; const b = [...r.querySelectorAll('button')].find(x => x.textContent === 'Download'); return r.dataset.fit === 'tooBig' && r.querySelector('.ui-badge').textContent === 'Too big' && b.disabled && b.title.includes('this card has 4.0 GB'); }})()")
            results[f"{t}: no model is Recommended for chat"] = await page.js("![...document.querySelectorAll('[aria-label=\"Chat\"] .lm-row')].some(r => r.textContent.includes('Recommended'))")
            results[f"{t}: a tight model can still be downloaded"] = await page.js(f"{btn('Vision', 'gemma3:4b', 'Download')}.disabled === false")

            # ---- no graphics card
            slow = {k: ("slow" if k.startswith(("qwen2.5:7b", "llama3.1", "gemma3:4b", "nomic", "bge")) else "tooBig") for k in FITS}
            await show(theme, "nogpu", build(fits=slow, gpu=None, recommended={}))
            t = f"{theme}/no GPU"
            results[f"{t}: the card says no graphics card was found"] = await page.js("document.body.textContent.includes('No graphics card found: models run on the processor and are slow.')")
            results[f"{t}: a model that fits RAM is a Slow chip"] = await page.js(f"{row('Chat', 'llama3.1:8b')}.dataset.fit === 'slow' && {row('Chat', 'llama3.1:8b')}.querySelector('.ui-badge').textContent === 'Slow'")

            # ---- two 8 GB cards: both listed with their total, what only fits across both says so and can be downloaded
            two = dict(FITS, **{"qwen2.5:7b-instruct": "fits", "llama3.1:8b": "fits", "qwen2.5:14b-instruct": "tooBig", "gemma3:12b": "tooBig", "llama3.2-vision:11b": "tooBig", "gemma3:4b": "fits"})
            await show(theme, "two", build(fits=two, gpu="two"))
            t = f"{theme}/two cards"
            results[f"{t}: the machine card lists both cards and their total"] = await page.js("(() => { const t = document.body.textContent; return t.includes('Graphics cards (2)') && t.includes('NVIDIA GeForce RTX 3070') && t.includes('NVIDIA GeForce RTX 3060') && t.includes('All cards together: 16.0 GB'); })()")
            results[f"{t}: each card has its own bar"] = await page.js("document.querySelectorAll('.lm-gpus .lm-gpu').length === 2 && document.querySelectorAll('.lm-gpus .lm-bar').length === 2")
            results[f"{t}: a model that fits only across both says so and can be downloaded"] = await page.js(f"(() => {{ const r = {row('Chat', 'qwen2.5:14b-instruct')}; const b = [...r.querySelectorAll('button')].find(x => x.textContent === 'Download'); return r.querySelector('[data-place=allCards]').textContent.includes('Split across 2 cards') && !!b && b.disabled === false; }})()")
            results[f"{t}: a model that fits one card has no placement line"] = await page.js(f"!{row('Chat', 'llama3.1:8b')}.querySelector('.lm-place')")
            results[f"{t}: the offload switch is there and off"] = await page.js("(() => { const s = [...document.querySelectorAll('.ui-row')].find(r => r.textContent.includes('Offload to RAM')); return !!s && s.querySelector('input[type=checkbox]') !== null && !s.querySelector('input[type=checkbox]').checked; })()")
            await page.shot(f"two-{theme}-1200x820")

            # ---- no Ollama: how to start it; the machine and the library stay (the llama.cpp router runs without Ollama)
            await show(theme, "noollama", build(reachable=False))
            t = f"{theme}/no Ollama"
            results[f"{t}: the page says how to start Ollama"] = await page.js("document.body.textContent.includes('Ollama is not running') && document.body.textContent.includes('ollama serve') && document.body.textContent.includes('does not install either')")
            results[f"{t}: no Ollama models, but the machine card (Ollama: Not running), the library and the models for llama.cpp"] = await page.js("(() => { const s = document.querySelector('.ui-section').textContent; return document.querySelectorAll('.lm-row:not(.lm-file):not(.lm-llama)').length === 0 && document.querySelectorAll('.lm-llama').length === 2 && s.includes('This machine') && s.includes('Not running') && s.includes('Library'); })()")

        # ---- behaviour (dark): download, progress, cancel
        await show("dark", "behave", build(installed=["qwen2.5:7b-instruct"]))
        await page.js(f"{btn('Vision', 'gemma3:4b', 'Download')}.click()")
        await page.until(f"!!{row('Vision', 'gemma3:4b')}.querySelector('[role=progressbar]')", "the progress bar after Download")
        results["download: Download posts the id of the list"] = 'POST /api/local-models/pull {"id": "gemma3:4b"}' in calls()
        results["download: both groups that list the model show the same download"] = await page.js(f"!!{row('Chat', 'gemma3:4b')}.querySelector('[role=progressbar]')")
        results["download: the row has Cancel and no Download"] = await page.js(f"!!{btn('Vision', 'gemma3:4b', 'Cancel')} && !{btn('Vision', 'gemma3:4b', 'Download')}")
        pulls = [{"id": "gemma3:4b", "state": "pulling", "doneMb": 1650, "totalMb": 3300}]
        local(pulls=pulls)
        await page.js(f"window.__emit({json.dumps({'type': 'localModelsChanged', 'pulls': pulls})})")
        await page.until(f"{row('Vision', 'gemma3:4b')}.querySelector('[role=progressbar]').getAttribute('aria-valuenow') === '50'", "50 percent after the event")
        results["progress: the event moves the bar to half and says how much"] = await page.js(f"{row('Vision', 'gemma3:4b')}.textContent.includes('1.6 GB of 3.2 GB')")
        await page.shot("behave-progress")
        await page.js(f"{btn('Vision', 'gemma3:4b', 'Cancel')}.click()")
        await page.until(f"!{row('Vision', 'gemma3:4b')}.querySelector('[role=progressbar]')", "the bar gone after Cancel")
        results["cancel: Cancel deletes the pull and the row offers Download again"] = "DELETE /api/local-models/pull/gemma3%3A4b" in calls() and await page.js(f"!!{btn('Vision', 'gemma3:4b', 'Download')}")

        # ---- a queued one, and a failed one with its error and Retry
        queued = [{"id": "gemma3:4b", "state": "pulling", "doneMb": 100, "totalMb": 3300}, {"id": "bge-m3", "state": "queued", "doneMb": 0, "totalMb": 1200}]
        local(pulls=queued)
        await page.js(f"window.__emit({json.dumps({'type': 'localModelsChanged', 'pulls': queued})})")
        await page.until(f"{row('Embedding', 'bge-m3')}.textContent.includes('Waiting')", "the queued row")
        results["queue: a waiting download says so and can be cancelled"] = await page.js(f"!!{btn('Embedding', 'bge-m3', 'Cancel')}")
        idle = "document.querySelector('.ui-section-actions button[aria-busy]').getAttribute('aria-busy') === 'false'"
        await page.until(idle, "no read of the page running")
        failed = [{"id": "bge-m3", "state": "failed", "doneMb": 0, "totalMb": 1200, "error": "pull model manifest: Get registry: connection reset"}]
        local(pulls=failed)
        # The read the failed event starts (a pull left the list) answers only after Retry's own read, as on a loaded machine.
        hold("/api/local-models/downloads")
        await page.js(f"window.__emit({json.dumps({'type': 'localModelsChanged', 'pulls': failed})})")
        await page.until(f"{row('Embedding', 'bge-m3')}.textContent.includes('Download failed')", "the failed row")
        results["failed: the error stays on the row with Retry and Dismiss"] = await page.js(f"{row('Embedding', 'bge-m3')}.textContent.includes('connection reset') && !!{btn('Embedding', 'bge-m3', 'Retry')} && !!{btn('Embedding', 'bge-m3', 'Dismiss')}")
        await page.shot("behave-failed")
        results["failed: the read of the failed event is still out when Retry is pressed"] = await held()
        before = len(calls())
        await page.js(f"{btn('Embedding', 'bge-m3', 'Retry')}.click()")
        await page.until(f"!!{row('Embedding', 'bge-m3')}.querySelector('[role=progressbar]')", "Retry running")
        results["failed: Retry posts the same id again"] = calls()[before:][0] == 'POST /api/local-models/pull {"id": "bge-m3"}'
        release()
        await page.until(idle, "every read of the page answered")
        results["failed: the older read does not put the failed row back over the running Retry"] = await page.js(f"!!{row('Embedding', 'bge-m3')}.querySelector('[role=progressbar]') && !{row('Embedding', 'bge-m3')}.textContent.includes('Download failed')")

        # ---- Use for vision, then Remove is blocked while the setting names it
        await show("dark", "use", build(installed=["gemma3:4b"]))
        await page.js(f"{btn('Vision', 'gemma3:4b', 'Use for vision')}.click()")
        await page.until(f"{btn('Vision', 'gemma3:4b', 'Use for vision')}.textContent.includes('in use')", "Use for vision applied")
        results["use: Use for vision saves visionModel with the model's reference"] = 'PUT /api/settings {"visionModel": "ollama::gemma3:4b"}' in calls()
        results["use: the row then says it is the vision model and cannot be removed"] = await page.js(f"{row('Vision', 'gemma3:4b')}.textContent.includes('vision') && {btn('Vision', 'gemma3:4b', 'Remove')}.disabled && {btn('Vision', 'gemma3:4b', 'Use for vision')}.disabled")
        await page.shot("use-after")
        await page.js(f"{btn('Chat', 'gemma3:4b', 'Use as fallback')}.click()")
        await page.until(f"{btn('Chat', 'gemma3:4b', 'Use as fallback')}.textContent.includes('in use')", "fallback applied")
        results["use: Use as fallback saves fallbackModel"] = 'PUT /api/settings {"fallbackModel": "ollama::gemma3:4b"}' in calls()

        # ---- Remove asks first, then deletes
        await show("dark", "remove", build(installed=["qwen2.5:7b-instruct"]))
        await page.js(f"{btn('Chat', 'qwen2.5:7b-instruct', 'Remove')}.click()")
        await page.until("!!document.querySelector('.ui-confirm')", "the confirmation")
        results["remove: a confirmation names the model"] = await page.js("document.body.textContent.includes('Remove Qwen 2.5 7B Instruct?')")
        await page.shot("remove-confirm")
        await page.js("document.querySelector('.ui-confirm button.danger').click()")
        await page.until(f"!!{btn('Chat', 'qwen2.5:7b-instruct', 'Download')}", "the row offers Download after Remove")
        results["remove: the confirmed removal deletes the model by id"] = "DELETE /api/local-models/qwen2.5%3A7b-instruct" in calls()

        # ---- the models for llama.cpp (local-models.md section 13B.5): their own card, with or without Ollama
        Q4 = "unsloth/Qwen4-35B-A3B-GGUF/UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf"
        Q4S2 = "UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00002-of-00002.gguf"
        IQ2 = "unsloth/Qwen3.8-27B-GGUF/Qwen3.8-27B-UD-IQ2_XS.gguf"
        lrow = lambda mid: f"document.querySelector('[aria-label=\"Models for llama.cpp\"] .lm-llama[data-id=\"{mid}\"]')"
        lbtn = lambda mid, text: f"[...{lrow(mid)}.querySelectorAll('button')].find(b => b.textContent.startsWith({json.dumps(text)}))"
        for theme in ("dark", "light"):
            await show(theme, "llama-one", build())
            t = f"{theme}/llama on one card"
            results[f"{t}: the card lists both llama entries and they are not in the Ollama groups"] = await page.js(f"!!{lrow(Q4)} && !!{lrow(IQ2)} && !document.querySelector('[aria-label=\"Chat\"] .lm-row[data-id^=\"unsloth/\"]')")
            results[f"{t}: Qwen4 says what it needs and Install is disabled with the reason"] = await page.js(f"{lrow(Q4)}.textContent.includes('needs 2 x 12 GB') && {lbtn(Q4, 'Install')}.disabled && {lbtn(Q4, 'Install')}.title.includes('it needs 2 x 12 GB') && {lrow(Q4)}.textContent.includes('This machine has one card of 12.0 GB')")
            results[f"{t}: a model for one card can be installed"] = await page.js(f"{lbtn(IQ2, 'Install')}.disabled === false")
            await page.js("document.querySelector('[aria-label=\"Models for llama.cpp\"]').scrollIntoView()")
            await page.shot(f"llama-one-{theme}")
            await show(theme, "llama-noollama", build(reachable=False))
            results[f"{theme}/llama without Ollama: the card is still there"] = await page.js(f"!!{lrow(Q4)} && document.body.textContent.includes('Ollama is not running')")

        await show("dark", "llama-two", build(gpu="two12"))
        results["llama/two cards: Qwen4 is split across both and can be installed"] = await page.js(f"{lrow(Q4)}.querySelector('[data-place=allCards]').textContent.includes('Split across 2 cards') && {lbtn(Q4, 'Install')}.disabled === false")
        await page.js(f"{lbtn(Q4, 'Install')}.click()")
        await got('POST /api/local-models/downloads {"repo": "unsloth/Qwen4-35B-A3B-GGUF", "file": "UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf"}')
        await page.until(f"!!{lrow(Q4)}.querySelector('[role=progressbar]')", "the progress after Install")
        results["llama/install: Install posts the repository and the first shard, and the row shows progress with Cancel"] = await page.js(f"!!{lbtn(Q4, 'Cancel')} && !{lbtn(Q4, 'Install')}")
        two = [{"id": "dl-a", "repo": "unsloth/Qwen4-35B-A3B-GGUF", "file": Q4.split("/", 2)[2], "dest": "/m/a", "sizeBytes": 20 * 2**30, "sha256": "ab" * 32, "doneBytes": 20 * 2**30, "state": "verifying"},
               {"id": "dl-b", "repo": "unsloth/Qwen4-35B-A3B-GGUF", "file": Q4S2, "dest": "/m/b", "sizeBytes": 10 * 2**30, "sha256": "cd" * 32, "doneBytes": 0, "state": "queued"}]
        # The mock answers with the same two rows before the event says so: a read that starts after the event must not bring the old list back.
        local(downloads=two)
        await page.js(f"window.__emit({json.dumps({'type': 'modelDownloadsChanged', 'downloads': two})})")
        await page.until(f"{lrow(Q4)}.querySelector('[role=progressbar]').getAttribute('aria-valuenow') === '67'", "two shards: 20 of 30 GB")
        results["llama/progress: the bar counts every shard (20 of 30 GB)"] = await page.js(f"{lrow(Q4)}.textContent.includes('20.0 GB of 30.0 GB')")
        await page.js("document.querySelector('[aria-label=\"Models for llama.cpp\"]').scrollIntoView()")
        await page.shot("llama-progress")
        # A read of the page that began before a download event answers after it: the event's rows stay (the failed shard keeps its Resume).
        idle_llama = "document.querySelector('.ui-section-actions button[aria-busy]').getAttribute('aria-busy') === 'false'"
        await page.until(idle_llama, "no read of the page running")
        hold("/api/local-models/downloads")
        await page.js("[...document.querySelectorAll('.ui-section-actions button')].find(b => b.textContent.trim() === 'Refresh').click()")
        results["llama/stale read: the read that began before the event is still out"] = await held()
        failed_b = [two[0], dict(two[1], state="failed", error="the connection broke off after 12 MB; Resume continues from there")]
        await page.js(f"window.__emit({json.dumps({'type': 'modelDownloadsChanged', 'downloads': failed_b})})")
        await page.until(f"!!{lbtn(Q4, 'Resume')}", "Resume from the event")
        release()
        await page.until(idle_llama, "every read of the page answered")
        results["llama/stale read: an older read does not put the shard back over the event's failed one"] = await page.js(f"!!{lbtn(Q4, 'Resume')}")
        await page.js(f"window.__emit({json.dumps({'type': 'modelDownloadsChanged', 'downloads': two})})")
        await page.until(f"!!{lbtn(Q4, 'Cancel')}", "Cancel again")
        await page.js(f"{lbtn(Q4, 'Cancel')}.click()")
        await got("DELETE /api/local-models/downloads/dl-b")
        results["llama/cancel: Cancel stops every shard of the model"] = "DELETE /api/local-models/downloads/dl-a" in calls() and "DELETE /api/local-models/downloads/dl-b" in calls()
        paused = [dict(two[1], state="failed", error="the connection broke off after 12 MB; Resume continues from there")]
        local(downloads=paused)
        await page.js(f"window.__emit({json.dumps({'type': 'modelDownloadsChanged', 'downloads': paused})})")
        await page.until(f"!!{lbtn(Q4, 'Resume')}", "Resume on a failed shard")
        results["llama/failed: the shard's error shows with Resume"] = await page.js(f"{lrow(Q4)}.textContent.includes('the connection broke off') && {lrow(Q4)}.textContent.includes('stopped by a failure')")
        await page.js(f"{lbtn(Q4, 'Resume')}.click()")
        await got("POST /api/local-models/downloads/dl-b/resume")
        results["llama/resume: Resume asks for the failed shard again"] = True

        await show("dark", "llama-partial", build(gpu="two12", partial={Q4: 1}))
        results["llama/incomplete: one of two parts is named, Install downloads the rest and Remove frees the part that is there"] = await page.js(f"{lrow(Q4)}.textContent.includes('Incomplete: 1 of 2 parts') && !!{lbtn(Q4, 'Install')} && !!{lbtn(Q4, 'Remove')}")
        await show("dark", "llama-installed", build(gpu="two12", installed=[Q4]))
        results["llama/installed: Installed with the router id and Remove"] = await page.js(f"{lrow(Q4)}.dataset.installed === '1' && {lrow(Q4)}.textContent.includes('router id qwen4-35b-a3b-ud-iq4_xs') && !!{lbtn(Q4, 'Remove')} && !{lbtn(Q4, 'Install')}")
        await page.js(f"{lbtn(Q4, 'Remove')}.click()")
        await page.until("!!document.querySelector('.ui-confirm')", "the confirmation")
        results["llama/remove: the confirmation names the size and both files"] = await page.js("document.body.textContent.includes('Remove Qwen4 35B-A3B (UD-IQ4_XS)?') && document.body.textContent.includes('29.8 GB') && document.body.textContent.includes('2 files are deleted')")
        await page.shot("llama-remove")
        await page.js("document.querySelector('.ui-confirm button.danger').click()")
        await got('DELETE /api/local-models/catalog {"id": "' + Q4 + '", "sizeMb": 30553}')
        await page.until(f"!!{lbtn(Q4, 'Install')}", "Install again after Remove")
        results["llama/remove: Remove deletes by id with the size shown, and the row offers Install again"] = True

        # ---- the move from Ollama to llama.cpp
        card = "document.querySelector('[aria-label=\"Move from Ollama\"]')"
        for theme in ("dark", "light"):
            MIG["runs"] = []
            await show(theme, "migrate", build(installed=["qwen2.5:7b-instruct"]))
            t = f"{theme}/move from Ollama"
            await page.until(f"!!{card}", "the move card")
            results[f"{t}: the card is there and nothing asked for a preview (Ollama's folder is read only after Preview)"] = await page.js("document.body.textContent.includes(\"Move Ollama's models to llama.cpp\")") and not any(c.startswith("GET /api/local-models/migrate ") or c == "GET /api/local-models/migrate" for c in calls())
            await press(page, card, "Preview")
            await page.until(f"!!{card}.querySelector('.lm-migrate-table')", "the preview")
            results[f"{t}: a model to link, one kept on Ollama, the merged projector and the copy are each said"] = await page.js(f"(() => {{ const c = {card}; const r = (n) => c.querySelector(`tr[data-model=\"${{n}}\"]`); return r('qwen2.5:7b-instruct').dataset.action === 'link' && r('nomic-embed-text:latest').textContent.includes('Stays on Ollama') && r('gemma3:4b').textContent.includes('without vision') && r('big:70b').textContent.includes('Copy if allowed'); }})()")
            results[f"{t}: each reference with its new value or why it stays, the owner's values and the provider that stays on"] = await page.js(f"(() => {{ const c = {card}.textContent; return c.includes('local::qwen2.5-7b-instruct') && c.includes('embeddings stay on Ollama') && c.includes('not carried over') && c.includes('contextWindow') && c.includes('Ollama stays on') && c.includes('/home/me/code/kagent'); }})()")
            results[f"{t}: the copy switch says what it needs and what is free"] = await page.js(f"{card}.textContent.includes('39.1 GB needed, 117.2 GB free')")
            await page.shot(f"migrate-preview-{theme}")
            n_before_apply = len(calls())
            await press(page, card, "Apply")
            await page.until("!!document.querySelector('.ui-confirm')", "the apply confirmation")
            results[f"{t}: Apply asks first and names what changes (the models, the references, what is turned off), and posts nothing yet"] = await page.js("(() => { const c = document.querySelector('.ui-confirm').textContent; return c.includes('Move these models to llama.cpp?') && c.includes('qwen2.5:7b-instruct') && c.includes('1 reference') && c.includes('Nothing is turned off') && c.includes(\"Ollama's folder is not changed\"); })()") and not any(c.startswith("POST /api/local-models/migrate {") for c in calls()[n_before_apply:])
            await page.js("document.querySelector('.ui-confirm button.primary').click()")
            await got('POST /api/local-models/migrate {"planId": "p1", "copy": false}')
            running = mig_run("running", progress={"model": "qwen2.5:7b-instruct", "doneBytes": 1 << 30, "totalBytes": 4 << 30})
            await page.js(f"window.__emit({json.dumps({'type': 'ollamaMigrationChanged', 'run': running})})")
            await page.until(f"{card}.querySelector('[role=progressbar]')?.getAttribute('aria-valuenow') === '25'", "the progress of the files")
            results[f"{t}: Apply posts the plan id and the run shows its progress with Cancel"] = await page.js(f"!!{card}.querySelector('[data-state=running]') && [...{card}.querySelectorAll('button')].some(b => b.textContent === 'Cancel') && ![...{card}.querySelectorAll('button')].some(b => b.textContent === 'Undo')")
            await press(page, card, "Cancel")
            await got("POST /api/local-models/migrate/ollama-20261223-090000/cancel")
            await page.until(f"[...{card}.querySelectorAll('button')].every(b => !b.disabled)", "the cancel's own read")
            done = mig_run("done", step="end", report=REPORT)
            MIG["runs"] = [done]
            await page.js(f"window.__emit({json.dumps({'type': 'ollamaMigrationChanged', 'run': done})})")
            await page.until(f"!!{card}.querySelector('[data-state=done]')", "the done run")
            results[f"{t}: the report says what moved, what was kept and why, and how to restore by hand"] = await page.js(f"(() => {{ const c = {card}; return c.querySelector('[data-ref=chatModel]').dataset.result === 'rewritten' && c.textContent.includes('failed to load') && c.querySelector('pre').textContent.includes('cp -p'); }})()")
            await page.shot(f"migrate-done-{theme}")
            await press(page, card, "Undo")
            await page.until("!!document.querySelector('.ui-confirm')", "the undo confirmation")
            results[f"{t}: Undo asks first and says the last copy stays"] = await page.js("document.querySelector('.ui-confirm').textContent.includes('a file whose Ollama copy is gone stays')")
            await page.js("document.querySelector('.ui-confirm button.primary').click()")
            await got('POST /api/local-models/migrate/ollama-20261223-090000/undo {"deleteLastCopy": false}')
            # The page reads the runs again after an action: wait for that read before the daemon's next event.
            await page.until(f"[...{card}.querySelectorAll('button')].every(b => !b.disabled)", "the undo's own read")
            # An undo that left something: the page says what was put back and what was left, as text; Continue is not offered (it would
            # apply the move again), Undo again is; and no Cancel while it undoes (the undo does not look at it).
            undoing = mig_run("undoing", step="undo", attempt="undo", report=REPORT)
            MIG["runs"] = [undoing]
            await page.js(f"window.__emit({json.dumps({'type': 'ollamaMigrationChanged', 'run': undoing})})")
            await page.until(f"!!{card}.querySelector('[data-state=undoing]')", "the undoing run")
            results[f"{t}: no Cancel while it undoes"] = await page.js(f"![...{card}.querySelectorAll('button')].some(b => b.textContent === 'Cancel')")
            hostile = "<b id=evil>x</b> the file changed since"
            left = dict(REPORT, undo=[{"kind": "ref", "what": "chatModel", "result": "undone"}, {"kind": "file", "what": "/m/from-ollama/x/x.gguf", "result": "left", "why": hostile}])
            failed_undo = mig_run("failed", step="end", attempt="undo", error="the settings were not put back: refused", report=left)
            MIG["runs"] = [failed_undo]
            await page.js(f"window.__emit({json.dumps({'type': 'ollamaMigrationChanged', 'run': failed_undo})})")
            await page.until(f"!!{card}.querySelector('.lm-migrate-undo')", "the undo report")
            results[f"{t}: the undo report lists what was put back and what was left, with the reason as text only"] = await page.js(f"(() => {{ const u = {card}.querySelector('.lm-migrate-undo'); return u.querySelector('[data-result=undone]').textContent.includes('chatModel') && u.querySelector('[data-result=left]').textContent.includes('the file changed since') && u.textContent.includes('<b id=evil>') && !u.querySelector('b'); }})()")
            results[f"{t}: after a failed undo Continue is not offered and Undo again is"] = await page.js(f"(() => {{ const b = [...{card}.querySelectorAll('button')].map(x => x.textContent); return !b.includes('Continue') && b.includes('Undo again'); }})()")
            interrupted = mig_run("interrupted", error="the daemon stopped during the files step: Continue or Undo")
            MIG["runs"] = [interrupted]
            await page.js(f"window.__emit({json.dumps({'type': 'ollamaMigrationChanged', 'run': interrupted})})")
            await page.until(f"!!{card}.querySelector('[data-state=interrupted]')", "the interrupted run")
            await press(page, card, "Continue")
            await got("POST /api/local-models/migrate/ollama-20261223-090000/continue")
            results[f"{t}: an interrupted run says so and Continue asks for it again"] = await page.js(f"{card}.textContent.includes('the daemon stopped during the files step')")
            n_before_delete = len(calls())
            await press(page, card, "Delete the backup")
            await page.until("!!document.querySelector('.ui-confirm')", "the delete confirmation")
            results[f"{t}: Delete the backup asks first and deletes nothing yet"] = await page.js("document.querySelector('.ui-confirm').textContent.includes('Delete the backup?')") and not any(c.startswith("DELETE ") for c in calls()[n_before_delete:])
            await page.js("document.querySelector('.ui-confirm button.danger').click()")
            await got("DELETE /api/local-models/migrate/ollama-20261223-090000/backup")
            results[f"{t}: after the confirmation the daemon is asked to delete the backup"] = True
        await env.size(700, 500)
        await page.js(f"{card}.scrollIntoView()")
        await press(page, card, "Preview")
        await page.until(f"!!{card}.querySelector('.lm-migrate-table')", "the preview, narrow")
        results["700x500/move from Ollama: the preview stays inside the page"] = await page.js(f"document.documentElement.scrollWidth <= window.innerWidth + 1 && {card}.getBoundingClientRect().right <= window.innerWidth + 1")
        await page.shot("migrate-narrow")

        # ---- Set up llama.cpp
        sc = "document.querySelector('[aria-label=\"Set up llama.cpp\"]')"
        for theme in ("dark", "light"):
            RT["plan"], RT["view"] = PLAN, rt_view()
            await show(theme, "setup", build(installed=["qwen2.5:7b-instruct"]))
            t = f"{theme}/set up llama.cpp"
            await page.until(f"!!{sc} && !!{sc}.querySelector('.lm-setup-plan')", "the setup plan")
            results[f"{t}: before any click it says the tag, the backend and why, the files with sizes, the host, the folder, the disk"] = await page.js(f"(() => {{ const c = {sc}.textContent; return c.includes('b13435') && c.includes('cuda-12.8') && c.includes('older than 13.5') && c.includes('llama-b13435-bin-ubuntu-cuda-12.8-x64.tar.gz') && c.includes('cudart-llama-b13435') && c.includes('232 MB') && c.includes('github.com') && c.includes('/d/llama/builds/b13435-cuda-12.8') && c.includes('2.3 GB needed') && c.includes('64.5 GB free'); }})()")
            results[f"{t}: the pin is said"] = await page.js(f"{sc}.querySelector('[data-pinned=\"1\"]').textContent === 'pinned by KAgent'")
            results[f"{t}: a foreign server is left alone: its program, port, unit, memory and the stop command are text for the owner"] = await page.js(f"(() => {{ const c = {sc}.querySelector('.lm-setup-server'); return {sc}.textContent.includes('is left alone') && c.textContent.includes('port 8080') && c.textContent.includes('llama-cpp-router.service') && c.textContent.includes('20.2 GB') && c.textContent.includes('systemctl --user stop llama-cpp-router.service'); }})()")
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
            results[f"{t}: no other key is ever sent"] = all(set(json.loads(c.split(" ", 3)[3])) == {"planId", "routerAtStart"} for c in posts)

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
            RT["view"] = rt_view(phase="failed")
            await page.js("window.__emit({type: 'llamaSetupChanged'})")
            await page.until(f"!!{sc}.querySelector('[data-failed]')", "the failed phase")
            results[f"{t}: a failed setup is an alert"] = await page.js(f"{sc}.querySelector('[data-failed]').getAttribute('role') === 'alert'")
            report = {"build": {"tag": "b13435", "backend": "cuda-12.8"}, "router": {"state": "running"}, "loadTest": {"result": "passed", "model": "qwen4", "why": None}, "routerAtStart": False, "note": None}
            RT["view"] = rt_view(phase="idle", active={"tag": "b13435", "backend": "cuda-12.8"}, source="kagent", report=report)
            await page.js("window.__emit({type: 'llamaSetupChanged'})")
            await page.until(f"!!{sc}.querySelector('.lm-setup-report')", "the report")
            results[f"{t}: the report says the router and the load test, and Set up is gone"] = await page.js(f"(() => {{ const c = {sc}; return c.querySelector('[data-load=passed]').textContent.includes('qwen4') && c.querySelector('[data-router=running]') && ![...c.querySelectorAll('button')].some(x => x.textContent === 'Set up llama.cpp'); }})()")
            report["loadTest"] = {"result": "skipped", "model": None, "why": "no model in the library yet: <b>x</b>"}
            RT["view"] = rt_view(active={"tag": "b13435", "backend": "cuda-12.8"}, previous={"tag": "b13000", "backend": "cuda-12.8"}, source="kagent", report=report)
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
            await page.js("document.querySelector('.ui-confirm button.primary').click()")
            await got("POST /api/local-models/runtime/rollback")
            results[f"{t}: Roll back asks first and calls the rollback route"] = True
            await page.until(f"[...{sc}.querySelectorAll('button')].every(b => !b.disabled)", "the rollback's own read")
            n0 = len(calls())
            await press(page, sc, "Remove")
            await page.until("!!document.querySelector('.ui-confirm')", "the remove confirmation")
            results[f"{t}: Remove asks first and says PATH, your own server and the models are not touched"] = await page.js("document.querySelector('.ui-confirm').textContent.includes('your own server') && document.querySelector('.ui-confirm').textContent.includes('not touched')") and not any(c.startswith("DELETE") for c in calls()[n0:])
            await page.js("document.querySelector('.ui-confirm button.danger').click()")
            await got("DELETE /api/local-models/runtime")
            results[f"{t}: after the confirmation the daemon is asked to remove"] = True
        RT["plan"], RT["view"] = PLAN, rt_view()

        # ---- narrow
        for theme in ("dark", "light"):
            await show(theme, "narrow", build(installed=["qwen2.5:7b-instruct"], pulls=[{"id": "gemma3:4b", "state": "pulling", "doneMb": 900, "totalMb": 3300}]), w=700, h=500)
            results[f"{theme}/700x500: no horizontal scroll"] = await page.js("document.documentElement.scrollWidth <= window.innerWidth + 1 && document.querySelector('.ui-section-scroll').scrollWidth <= document.querySelector('.ui-section-scroll').clientWidth + 1")
            results[f"{theme}/700x500: rows stay inside the page"] = await page.js("[...document.querySelectorAll('.lm-row')].every(r => r.getBoundingClientRect().right <= window.innerWidth + 1)")

        results["no console errors"] = not page.errors
        if page.errors:
            print("ERRORS", page.errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
