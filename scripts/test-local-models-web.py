#!/usr/bin/env python3
"""S47: the Local models page in headless Chrome against a mocked API.

The mock and the page driver are picker_web_lib.py (its local models routes answer the view, a download, a cancel, a removal and
the "Use for ..." save). Checks: each fit chip, the Recommended badge, a running download with progress, Cancel, a failed one
with Retry (a read that began before it does not put the failed row back), Remove, "Use for vision", the no-GPU state and the no-Ollama state; dark and light at 1200x820 and 700x500. Screenshots
go to /tmp/kagent-s47-shots/ (the library, the Hub and the runtimes are in test-library-web.py). Run from the repo root after a build of the current tree (KAGENT_DIST=<dir> names a build elsewhere,
so the owner's web/dist is left alone)."""
import tempfile
import asyncio, json, sys
from picker_web_lib import Env, calls, configure, held, hold, local, release, report
from library_web_lib import CARDS, FITS, HASH, RECOMMENDED, SHIPPED, build, btn, got, place, press, row


SHOTS = tempfile.gettempdir() + "/kagent-s47-shots"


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
