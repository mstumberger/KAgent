#!/usr/bin/env python3
"""S47: the Local models page in headless Chrome against a mocked API.

The mock and the page driver are picker_web_lib.py (its local models routes answer the view, a download, a cancel, a removal and
the "Use for ..." save). Checks: each fit chip, the Recommended badge, no Download into Ollama's store (its sentence instead,
models-folder.md section 12), a running download of an older daemon with progress and Cancel, a failed one with Dismiss and no Retry, Remove, "Use for vision", the no-GPU state and the no-Ollama state, and the
move of Ollama's models to llama.cpp (local-models.md section 13D: no preview until the owner presses Preview, Apply with the plan id,
progress, Cancel, the report, Undo and Continue; its routes are answered by the mock alone); dark and light at 1200x820 and 700x500. Screenshots
go to /tmp/kagent-s47-shots/ (the library, the Hub and the runtimes are in test-library-web.py). Run from the repo root after a build of the current tree (KAGENT_DIST=<dir> names a build elsewhere,
so the owner's web/dist is left alone)."""
import tempfile
import asyncio, json, sys
import picker_web_lib
from picker_web_lib import Env, calls, configure, dd_set, held, hold, local, release, report
from library_web_lib import CARDS, DOWNLOADS, FITS, HASH, OLLAMA, RECOMMENDED, SHIPPED, build, got, open_menu, close_menu, pick, place, press, rec, rec_btn


SHOTS = tempfile.gettempdir() + "/kagent-s47-shots"


def STORE(mid):
    """The row says Ollama's store is outside the models folder, where Download was (models-folder.md section 12)."""
    return f"!!{rec(mid)}.querySelector('[data-ollama-store]')"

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


async def main():
    results = {}
    async with Env("kagent-s47", SHOTS) as env:
        page = env.page

        async def show(theme, name, view, w=1200, h=820, hash=DOWNLOADS, ready=".lm-rec, .lm-help", **cfg):
            await env.size(w, h)
            await env.open(theme, ready=ready, hash=hash, local=view, **cfg)
            await page.shot(f"{name}-{theme}-{w}x{h}")

        LOCAL_PAGE = {"hash": HASH, "ready": ".ui-status-card"}
        for theme in ("dark", "light"):
            # ---- the machine with a 12 GB card: on Local models
            view = build(installed=["qwen2.5:7b-instruct", "gemma3:4b"], others=["mistral:7b"])
            await show(theme, "rtx", view, **LOCAL_PAGE)
            t = f"{theme}/rtx"
            results[f"{t}: the page is the Local models section"] = await page.js("document.querySelector('.settings').dataset.section === 'local-models' && document.querySelector('.ui-section-head h2').textContent === 'Local models'")
            results[f"{t}: the machine card names the card, its free memory and RAM"] = await page.js("(() => { const t = document.body.textContent; return t.includes('NVIDIA GeForce RTX 3060') && t.includes('9.3 GB free of 12.0 GB') && t.includes('62.5 GB') && !t.includes('Running 0.9.1'); })()")
            results[f"{t}: no recommended list and no Ollama card on Local models"] = await page.js("!document.querySelector('.lm-rec') && !document.querySelector('[aria-label=\"Filters\"]') && ![...document.querySelectorAll('.ui-card h3')].some(h => h.textContent === 'Ollama')")
            await show(theme, "rec", view)
            results[f"{t}: one list for both runtimes, with the four jobs as a filter"] = await page.js("document.querySelectorAll('.lm-recs').length === 1 && !!document.querySelector('.lm-rec[data-id^=\"unsloth/\"]') && !!document.querySelector('.lm-rec[data-id=\"qwen2.5:7b-instruct\"]') && !!document.querySelector('[aria-label=\"Job\"]')")
            chips = await page.js("[...document.querySelectorAll('.lm-rec[data-fit]')].filter(r => !r.dataset.id.startsWith('unsloth/')).map(r => r.dataset.fit + ':' + r.querySelector('.lm-rec-fit .ui-badge').textContent)")
            results[f"{t}: a chip per row says Fits or Tight"] = all(c in ("fits:Fits", "tight:Tight") for c in chips) and "tight:Tight" in chips and "fits:Fits" in chips
            await dd_set(page, ".lm-filters [aria-label='Job']", "chat")
            results[f"{t}: Recommended sits first of Chat (Llama 3.1)"] = await page.js("document.querySelector('.lm-rec').dataset.id === 'llama3.1:8b' && document.querySelector('.lm-rec').textContent.includes('Recommended')")
            await dd_set(page, ".lm-filters [aria-label='Job']", "all")
            for job, first in (("vision", "gemma3:4b"), ("embedding", "bge-m3")):
                await dd_set(page, ".lm-filters [aria-label='Job']", job)
                await page.until(f"document.querySelector('.lm-rec').dataset.id === '{first}'", f"the {job} filter")
                results[f"{t}: Recommended sits first in the {job} filter"] = await page.js("[...document.querySelectorAll('.lm-rec')].every(r => r.querySelector('.lm-rec-job').textContent.toLowerCase().includes(" + json.dumps(job) + "))")
            await dd_set(page, ".lm-filters [aria-label='Job']", "all")
            results[f"{t}: only the picks carry the badge"] = await page.js("[...document.querySelectorAll('.lm-rec')].filter(r => r.textContent.includes('Recommended')).length === 3")
            results[f"{t}: a tight model says what the other programs hold, in the fit's tooltip"] = await page.js(f"{rec('qwen2.5:14b-instruct')}.querySelector('.lm-rec-fit').title.includes('2738 MB are in use by other programs')")
            items = [i[0] for i in await open_menu(page, rec("qwen2.5:7b-instruct"))]
            await close_menu(page)
            results[f"{t}: an installed chat model offers fallback, Brain, Usage and Remove in its menu"] = items == ["Use as fallback", "Use as Brain", "Usage", "Remove"]
            items = [i[0] for i in await open_menu(page, rec("gemma3:4b"))]
            await close_menu(page)
            results[f"{t}: a model without tools is not offered as the Brain, a vision model offers Use for vision"] = "Use for vision" in items and "Use as Brain" not in items
            results[f"{t}: a speech model is listed with its note and no action"] = await page.js(f"{rec('whisper-small')}.querySelector('.lm-rec-text').title.includes('cannot use a local speech model yet') && {rec('whisper-small')}.querySelectorAll('button').length === 0 && {rec('whisper-small')}.textContent.includes('Not usable yet')")
            await page.shot(f"rec-{theme}-1200x820")
            await show(theme, "ollama", view, hash=OLLAMA, ready=".ui-items")
            results[f"{theme}/ollama: the page says it runs, its version and address"] = await page.js("(() => { const c = document.querySelector('.ui-status-card').textContent; return c.includes('Running 0.9.1') && c.includes('http://127.0.0.1:11434'); })()")
            results[f"{theme}/ollama: a model that is not on the list is one line with no actions"] = await page.js("(() => { const r = [...document.querySelectorAll('.ui-item')].find(x => x.textContent.includes('mistral:7b')); return !!r && r.querySelectorAll('button').length === 0; })()")
            results[f"{theme}/ollama: every installed model is listed once"] = await page.js("document.querySelectorAll('.ui-item').length") == 3

            # ---- too big: no Download anywhere, the reason in the tooltip
            tooBig = dict(FITS, **{k: "tooBig" for k in ("qwen2.5:7b-instruct", "qwen2.5:14b-instruct", "llama3.1:8b", "gemma3:12b", "llama3.2-vision:11b", "whisper-large-v3-turbo")}, **{"gemma3:4b": "tight"})
            await show(theme, "small", build(fits=tooBig, gpu="small", recommended={"bge-m3": ["embedding"]}))
            t = f"{theme}/4 GB"
            results[f"{t}: Too big is a grey chip; no Download, the tooltips keep the reason"] = await page.js(f"(() => {{ const r = {rec('qwen2.5:14b-instruct')}; return r.dataset.fit === 'tooBig' && r.querySelector('.lm-rec-fit .ui-badge').textContent === 'Too big' && r.querySelectorAll('button').length === 0 && r.querySelector('.lm-rec-fit').title.includes('this card has 4.0 GB') && !!r.querySelector('[data-ollama-store]'); }})()")
            results[f"{t}: no model is Recommended for chat"] = await page.js("![...document.querySelectorAll('.lm-rec')].some(r => r.querySelector('.lm-rec-job').textContent.includes('Chat') && r.textContent.includes('Recommended'))")
            results[f"{t}: a tight model is not downloaded into Ollama's store either"] = await page.js(f"!{rec_btn('gemma3:4b', 'Download')} && {STORE('gemma3:4b')}")

            # ---- no graphics card
            slow = {k: ("slow" if k.startswith(("qwen2.5:7b", "llama3.1", "gemma3:4b", "nomic", "bge")) else "tooBig") for k in FITS}
            await show(theme, "nogpu", build(fits=slow, gpu=None, recommended={}), **LOCAL_PAGE)
            t = f"{theme}/no GPU"
            results[f"{t}: the card says no graphics card was found"] = await page.js("document.body.textContent.includes('No graphics card found: models run on the processor and are slow.')")
            await show(theme, "nogpu-rec", build(fits=slow, gpu=None, recommended={}))
            results[f"{t}: a model that fits RAM is a Slow chip"] = await page.js(f"{rec('llama3.1:8b')}.dataset.fit === 'slow' && {rec('llama3.1:8b')}.querySelector('.lm-rec-fit .ui-badge').textContent === 'Slow'")

            # ---- two 8 GB cards: both listed with their total; what fits only across both says so in the fit's tooltip
            two = dict(FITS, **{"qwen2.5:7b-instruct": "fits", "llama3.1:8b": "fits", "qwen2.5:14b-instruct": "tooBig", "gemma3:12b": "tooBig", "llama3.2-vision:11b": "tooBig", "gemma3:4b": "fits"})
            await show(theme, "two", build(fits=two, gpu="two"), **LOCAL_PAGE)
            t = f"{theme}/two cards"
            results[f"{t}: the machine card lists both cards and their total"] = await page.js("(() => { const t = document.body.textContent; return t.includes('Graphics cards (2)') && t.includes('NVIDIA GeForce RTX 3070') && t.includes('NVIDIA GeForce RTX 3060') && t.includes('All cards together: 16.0 GB'); })()")
            results[f"{t}: each card has its own bar"] = await page.js("document.querySelectorAll('.lm-gpus .lm-gpu').length === 2 && document.querySelectorAll('.lm-gpus .lm-bar').length === 2")
            results[f"{t}: the offload switch is there and off"] = await page.js("(() => { const s = [...document.querySelectorAll('.ui-row')].find(r => r.textContent.includes('Offload to RAM')); return !!s && s.querySelector('input[type=checkbox]') !== null && !s.querySelector('input[type=checkbox]').checked; })()")
            await page.shot(f"two-{theme}-1200x820")
            await show(theme, "two-rec", build(fits=two, gpu="two"))
            results[f"{t}: a model that fits only across both says so, with no Download"] = await page.js(f"{rec('qwen2.5:14b-instruct')}.querySelector('.lm-rec-fit').title.includes('Split across 2 cards') && !{rec_btn('qwen2.5:14b-instruct', 'Download')} && {STORE('qwen2.5:14b-instruct')}")
            results[f"{t}: a model that fits one card says nothing of splitting"] = await page.js(f"!{rec('llama3.1:8b')}.querySelector('.lm-rec-fit').title.includes('Split')")

            # ---- no Ollama: how to start it is on its page; the machine, the library and the llama.cpp models stay
            await show(theme, "noollama", build(reachable=False))
            t = f"{theme}/no Ollama"
            results[f"{t}: no Ollama models in the list, the llama.cpp ones and the way to the Ollama page"] = await page.js("document.querySelectorAll('.lm-rec').length === 2 && [...document.querySelectorAll('.lm-rec')].every(r => r.dataset.id.startsWith('unsloth/')) && document.querySelector('.ui-link-row a').getAttribute('href') === '/settings/ollama'")
            await show(theme, "noollama-local", build(reachable=False), **LOCAL_PAGE)
            results[f"{t}: the machine card and the library stay"] = await page.js("(() => { const s = document.querySelector('.ui-section').textContent; return s.includes('This machine') && s.includes('Library'); })()")
            await show(theme, "noollama-page", build(reachable=False), hash=OLLAMA, ready=".lm-help")
            results[f"{t}: the Ollama page says how to start Ollama"] = await page.js("document.body.textContent.includes('Ollama is not running') && document.body.textContent.includes('ollama serve') && document.body.textContent.includes('does not install either') && document.querySelector('.ui-status-card').textContent.includes('Not running') && !document.querySelector('.ui-items')")

        # ---- behaviour (dark): no new download into Ollama's store (models-folder.md section 12); a pull an older daemon started still
        # shows its progress and can be cancelled, a failed one can be dismissed, never retried
        bar = lambda mid: f"document.querySelector('.lm-download[data-pull=\"{mid}\"]')"
        dbtn = lambda mid, text: f"[...{bar(mid)}.querySelectorAll('button')].find(b => b.textContent === {json.dumps(text)})"
        await show("dark", "behave", build(installed=["qwen2.5:7b-instruct"]))
        results["store: a model Ollama does not have says why instead of Download"] = await page.js(f"!{rec_btn('gemma3:4b', 'Download')} && {STORE('gemma3:4b')} && {rec('gemma3:4b')}.querySelector('[data-ollama-store]').title.includes('Ollama keeps its own store outside the models folder') && document.querySelector('.lm-store-note').textContent.includes('Ollama keeps its own store outside the models folder')")
        results["store: nothing on the page posts a pull"] = not any(c.startswith("POST /api/local-models/pull") for c in calls())
        results["downloading: nothing is shown while nothing comes down"] = await page.js("!document.querySelector('.lm-download')")
        await page.shot("behave-store")
        pulls = [{"id": "gemma3:4b", "state": "pulling", "doneMb": 1650, "totalMb": 3300}]
        local(pulls=pulls)
        await page.js(f"window.__emit({json.dumps({'type': 'localModelsChanged', 'pulls': pulls})})")
        await page.until(f"{bar('gemma3:4b')}?.querySelector('[role=progressbar]')?.getAttribute('aria-valuenow') === '1650'", "half of the pull after the event")
        results["progress: a pull that runs still moves its bar and says how much"] = await page.js(f"{bar('gemma3:4b')}.textContent.includes('1.6 GB of 3.2 GB') && {bar('gemma3:4b')}.textContent.includes('50 %') && !{STORE('gemma3:4b')}")
        results["progress: the model's line says it is downloading and the bar is first on the page"] = await page.js(f"{rec('gemma3:4b')}.textContent.includes('Downloading') && document.querySelector('.ui-section .ui-card h3').textContent === 'Downloading'")
        await page.shot("behave-progress")
        await page.js(f"{dbtn('gemma3:4b', 'Cancel')}.click()")
        await page.until(f"!{bar('gemma3:4b')}", "the bar gone after Cancel")
        results["cancel: Cancel deletes the pull and the row says why there is no Download"] = "DELETE /api/local-models/pull/gemma3%3A4b" in calls() and await page.js(f"!{rec_btn('gemma3:4b', 'Download')} && {STORE('gemma3:4b')}")

        # ---- a queued one, and a failed one: its error and Dismiss, no Retry
        queued = [{"id": "gemma3:4b", "state": "pulling", "doneMb": 100, "totalMb": 3300}, {"id": "bge-m3", "state": "queued", "doneMb": 0, "totalMb": 1200}]
        local(pulls=queued)
        await page.js(f"window.__emit({json.dumps({'type': 'localModelsChanged', 'pulls': queued})})")
        await page.until(f"{bar('bge-m3')}?.textContent.includes('Waiting')", "the queued row")
        results["queue: a waiting download says so and can be cancelled"] = await page.js(f"!!{dbtn('bge-m3', 'Cancel')}")
        idle = "document.querySelector('.ui-section-actions button[aria-busy]').getAttribute('aria-busy') === 'false'"
        await page.until(idle, "no read of the page running")
        failed = [{"id": "bge-m3", "state": "failed", "doneMb": 0, "totalMb": 1200, "error": "pull model manifest: Get registry: connection reset"}]
        local(pulls=failed)
        # The read of the machine the failed event starts (a pull left the list) answers only after Dismiss, as on a loaded machine, and still carries the failed row.
        hold("/api/local-models")
        await page.js(f"window.__emit({json.dumps({'type': 'localModelsChanged', 'pulls': failed})})")
        await page.until(f"{bar('bge-m3')}?.textContent.includes('Download failed')", "the failed row")
        results["failed: the error stays with Dismiss, no Retry, and the store's sentence"] = await page.js(f"{bar('bge-m3')}.textContent.includes('connection reset') && !{dbtn('bge-m3', 'Retry')} && !!{dbtn('bge-m3', 'Dismiss')} && {rec('bge-m3')}.textContent.includes('Download failed')")
        await page.shot("behave-failed")
        results["failed: the read of the failed event is still out when Dismiss is pressed"] = await held()
        await page.js(f"{dbtn('bge-m3', 'Dismiss')}.click()")
        await asyncio.sleep(0.5)
        results["failed: Dismiss deletes the failed row"] = "DELETE /api/local-models/pull/bge-m3" in calls()
        release()
        await page.until(idle, "every read of the page answered")
        results["failed: the older read does not put the failed row back over the Dismiss"] = await page.js(f"!document.body.textContent.includes('Download failed')")
        results["store: still no pull was posted"] = not any(c.startswith("POST /api/local-models/pull") for c in calls())

        # ---- Use for vision, then Remove is blocked while the setting names it
        await show("dark", "use", build(installed=["gemma3:4b"]))
        await pick(page, rec("gemma3:4b"), "Use for vision")
        await got('PUT /api/settings {"visionModel": "ollama::gemma3:4b"}')
        results["use: Use for vision saves visionModel with the model's reference"] = True
        await page.until(f"{rec('gemma3:4b')}.textContent.includes('vision')", "the badge")
        items = await open_menu(page, rec("gemma3:4b"))
        await close_menu(page)
        results["use: the menu then says in use, and Remove is off with the reason"] = ["Use for vision (in use)", True, ""] in items and any(i[0] == "Remove" and i[1] and "choose another model" in i[2] for i in items)
        await page.shot("use-after")
        await pick(page, rec("gemma3:4b"), "Use as fallback")
        await got('PUT /api/settings {"fallbackModel": "ollama::gemma3:4b"}')
        results["use: Use as fallback saves fallbackModel"] = True

        # ---- Remove asks first, then deletes
        await show("dark", "remove", build(installed=["qwen2.5:7b-instruct"]))
        await pick(page, rec("qwen2.5:7b-instruct"), "Remove")
        await page.until("!!document.querySelector('.ui-confirm')", "the confirmation")
        results["remove: a confirmation names the model"] = await page.js("document.body.textContent.includes('Remove Qwen 2.5 7B Instruct?')")
        await page.shot("remove-confirm")
        await page.js("document.querySelector('.ui-confirm button.danger').click()")
        await page.until(f"{STORE('qwen2.5:7b-instruct')}", "the row says why there is no Download after Remove")
        results["remove: the confirmed removal deletes the model by id"] = "DELETE /api/local-models/qwen2.5%3A7b-instruct" in calls()

        # ---- the models for llama.cpp (local-models.md section 13B.5): rows of the one list, with or without Ollama
        Q4 = "unsloth/Qwen4-35B-A3B-GGUF/UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf"
        Q4S2 = "UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00002-of-00002.gguf"
        IQ2 = "unsloth/Qwen3.8-27B-GGUF/Qwen3.8-27B-UD-IQ2_XS.gguf"
        lrow = rec
        lbtn = rec_btn
        Q4DL = "document.querySelector('.lm-download[data-name^=\"Qwen4\"]')"
        qbtn = lambda text: f"(s => s ? [...s.querySelectorAll('button')].find(b => b.textContent === {json.dumps(text)}) : undefined)({Q4DL})"
        for theme in ("dark", "light"):
            await show(theme, "llama-one", build())
            t = f"{theme}/llama on one card"
            results[f"{t}: the list has both llama entries, each as llama.cpp"] = await page.js(f"{lrow(Q4)}.textContent.includes('llama.cpp') && {lrow(IQ2)}.textContent.includes('llama.cpp')")
            results[f"{t}: Qwen4 is Too big, says what it needs, and offers no Download"] = await page.js(f"{lrow(Q4)}.querySelector('.lm-rec-fit').textContent === 'Too big' && {lrow(Q4)}.querySelector('.lm-rec-fit').title.includes('This machine has one card of 12.0 GB; it needs 2 x 12 GB') && {lrow(Q4)}.querySelectorAll('button').length === 0")
            results[f"{t}: a model for one card can be installed"] = await page.js(f"{lbtn(IQ2, 'Install')}.disabled === false")
            await page.shot(f"llama-one-{theme}")
            await show(theme, "llama-noollama", build(reachable=False))
            results[f"{theme}/llama without Ollama: the rows are still there"] = await page.js(f"!!{lrow(Q4)}")

        # A model whose file is in the old folder: the Move brings it, no Install (models-folder.md section 13).
        v = build()
        old = "/old/<b>place</b>/unsloth/Qwen3.8-27B-GGUF/Qwen3.8-27B-UD-IQ2_XS.gguf"
        next(r for r in v["recommended"] if r["id"] == IQ2)["inOldFolder"] = old
        before = len(calls())
        await show("dark", "llama-old-folder", v)
        results["llama/old folder: the row says the Move brings it, the path as text, a link to the Move, and no Install"] = await page.js(
            f"(() => {{ const n = {lrow(IQ2)}.querySelector('.lm-in-old-folder'); return !!n && n.textContent.includes('in the old folder: Move brings it (nothing is downloaded)') && n.querySelector('code').textContent === {json.dumps(old)} && !n.querySelector('code b') && n.querySelector('a').getAttribute('href').includes('section=local-models') && !{lbtn(IQ2, 'Install')}; }})()")
        results["llama/old folder: nothing was posted"] = not any("POST /api/local-models/downloads" in c for c in calls()[before:])

        await show("dark", "llama-two", build(gpu="two12"))
        results["llama/two cards: Qwen4 is split across both and can be installed"] = await page.js(f"{lrow(Q4)}.querySelector('.lm-rec-fit').title.includes('Split across 2 cards') && {lbtn(Q4, 'Install')}.disabled === false")
        await page.js(f"{lbtn(Q4, 'Install')}.click()")
        await got('POST /api/local-models/downloads {"repo": "unsloth/Qwen4-35B-A3B-GGUF", "file": "UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf"}')
        await page.until(f"!!{Q4DL}", "the progress after Install")
        results["llama/install: Install posts the repository and the first shard, the progress has Cancel and the line says Downloading"] = await page.js(f"!!{qbtn('Cancel')} && !{lbtn(Q4, 'Install')} && ({lrow(Q4)}.textContent.includes('Downloading') || {lrow(Q4)}.textContent.includes('Waiting'))")
        two = [{"id": "dl-a", "repo": "unsloth/Qwen4-35B-A3B-GGUF", "file": Q4.split("/", 2)[2], "dest": "/m/a", "sizeBytes": 20 * 2**30, "sha256": "ab" * 32, "doneBytes": 20 * 2**30, "state": "verifying"},
               {"id": "dl-b", "repo": "unsloth/Qwen4-35B-A3B-GGUF", "file": Q4S2, "dest": "/m/b", "sizeBytes": 10 * 2**30, "sha256": "cd" * 32, "doneBytes": 0, "state": "queued"}]
        # The mock answers with the same two rows before the event says so: a read that starts after the event must not bring the old list back.
        local(downloads=two)
        await page.js(f"window.__emit({json.dumps({'type': 'modelDownloadsChanged', 'downloads': two})})")
        await page.until(f"{Q4DL}?.textContent.includes('67 %')", "two shards: 20 of 30 GB")
        results["llama/progress: one row counts every shard (20 of 30 GB)"] = await page.js(f"{Q4DL}.textContent.includes('20.0 GB of 30.0 GB') && document.querySelectorAll('.lm-download').length === 1")
        await page.shot("llama-progress")
        # A read of the page that began before a download event answers after it: the event's rows stay (the failed shard keeps its Resume).
        idle_llama = "document.querySelector('.ui-section-actions button[aria-busy]').getAttribute('aria-busy') === 'false'"
        await page.until(idle_llama, "no read of the page running")
        hold("/api/local-models/downloads")
        await page.js("[...document.querySelectorAll('.ui-section-actions button')].find(b => b.textContent.trim() === 'Refresh').click()")
        results["llama/stale read: the read that began before the event is still out"] = await held()
        failed_b = [two[0], dict(two[1], state="failed", error="the connection broke off after 12 MB; Resume continues from there")]
        await page.js(f"window.__emit({json.dumps({'type': 'modelDownloadsChanged', 'downloads': failed_b})})")
        await page.until(f"!!{qbtn('Resume')}", "Resume from the event")
        release()
        await page.until(idle_llama, "every read of the page answered")
        results["llama/stale read: an older read does not put the shard back over the event's failed one"] = await page.js(f"!!{qbtn('Resume')}")
        await page.js(f"window.__emit({json.dumps({'type': 'modelDownloadsChanged', 'downloads': two})})")
        await page.until(f"!{qbtn('Resume')}", "running again")
        await page.js(f"{qbtn('Cancel')}.click()")
        await got("DELETE /api/local-models/downloads/dl-b")
        results["llama/cancel: Cancel stops every shard of the model"] = "DELETE /api/local-models/downloads/dl-a" in calls() and "DELETE /api/local-models/downloads/dl-b" in calls()
        paused = [dict(two[1], state="failed", error="the connection broke off after 12 MB; Resume continues from there")]
        local(downloads=paused)
        await page.js(f"window.__emit({json.dumps({'type': 'modelDownloadsChanged', 'downloads': paused})})")
        await page.until(f"!!{qbtn('Resume')}", "Resume on a failed shard")
        results["llama/failed: the shard's error shows with Resume"] = await page.js(f"{Q4DL}.textContent.includes('the connection broke off') && {Q4DL}.textContent.includes('stopped by a failure')")
        await page.js(f"{qbtn('Resume')}.click()")
        await got("POST /api/local-models/downloads/dl-b/resume")
        results["llama/resume: Resume asks for the failed shard again"] = True

        await show("dark", "llama-partial", build(gpu="two12", partial={Q4: 1}))
        items = [i[0] for i in await open_menu(page, lrow(Q4))]
        await close_menu(page)
        results["llama/incomplete: one of two parts is named, Install downloads the rest and Remove frees the part that is there"] = await page.js(f"{lrow(Q4)}.textContent.includes('Incomplete: 1 of 2 parts') && !!{lbtn(Q4, 'Install')}") and items == ["Remove"]
        await show("dark", "llama-installed", build(gpu="two12", installed=[Q4]))
        results["llama/installed: Installed with the router id and no Install"] = await page.js(f"{lrow(Q4)}.dataset.installed === '1' && {lrow(Q4)}.querySelector('.lm-rec-text').title.includes('router id qwen4-35b-a3b-ud-iq4_xs') && !{lbtn(Q4, 'Install')}")
        await pick(page, lrow(Q4), "Remove")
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
            await show(theme, "migrate", build(installed=["qwen2.5:7b-instruct"]), hash=OLLAMA, ready=".ui-items")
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

        # ---- narrow
        for theme in ("dark", "light"):
            await show(theme, "narrow", build(installed=["qwen2.5:7b-instruct"], pulls=[{"id": "gemma3:4b", "state": "pulling", "doneMb": 900, "totalMb": 3300}]), w=700, h=500)
            results[f"{theme}/700x500: no horizontal scroll"] = await page.js("document.documentElement.scrollWidth <= window.innerWidth + 1 && document.querySelector('.ui-section-scroll').scrollWidth <= document.querySelector('.ui-section-scroll').clientWidth + 1")
            results[f"{theme}/700x500: rows stay inside the page"] = await page.js("[...document.querySelectorAll('.lm-rec, .lm-download')].every(r => r.getBoundingClientRect().right <= window.innerWidth + 1)")

        results["no console errors"] = not page.errors
        if page.errors:
            print("ERRORS", page.errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
