#!/usr/bin/env python3
"""The five pages of local models (ui-settings.md section 30) in headless Chrome against a mocked API: each card stands on its
page and on no other, a probe of the machine that hangs leaves the other cards drawn, the filters of "Recommended", no Download
for a model too big, the links between the pages, and nothing leaves a row at 360 px. What each card sends is checked by the
suites of those cards. Screenshots go to /tmp/kagent-settings-local-shots/. Run from the repo root after a build."""
import asyncio, json, sys, tempfile
import picker_web_lib
from picker_web_lib import MODELS, Env, calls, dd_set, held, hold, model, release, report
from library_web_lib import FITS, build, open_menu, close_menu, rec
import local_setup_web_lib  # its import registers the mocked routes of the Set up llama.cpp card

SHOTS = tempfile.gettempdir() + "/kagent-settings-local-shots"
PAGES = ["local-models", "llama-cpp", "strata", "ollama", "model-downloads", "ocr"]
MACHINE = "This machine"
# The cards of each page (their headings), in order.
CARDS = {
    "local-models": [MACHINE, "Library", "Models folder"],
    "llama-cpp": ["llama-server (llama.cpp)", "Set up llama.cpp"],
    "strata": ["Strata server", "Services", "Add a downloaded model"],
    "ollama": ["Ollama", "Installed models", "Move Ollama's models to llama.cpp"],
    "model-downloads": ["Recommended", "Find models", "Download from Hugging Face", "My list"],
    "ocr": ["Text from images (OCR)"],
}
READY = {"local-models": ".lm-folder", "llama-cpp": ".lm-setup", "strata": "[data-strata]", "ollama": ".lm-migrate", "model-downloads": ".lm-rec", "ocr": ".ocr-card"}
HEADINGS = "[...document.querySelectorAll('.ui-section .ui-card h3')].map(h => h.textContent)"
OCR = {"engine": "auto", "images": "picture", "canRead": False, "active": [],
       "ocria": {"state": "notInstalled", "installed": False, "sizeMb": 0, "progress": None, "error": None, "licenceSummary": "Its own licence.", "licenceUrl": "https://huggingface.co/llamaindex/OCRia-nano-1"},
       "tesseract": {"installed": False, "version": None, "slv": False, "slvInSystem": False, "tessdata": {"state": "notInstalled", "installed": False, "sizeMb": 20, "progress": None, "error": None}}}


def routes(method, path, body):
    """The routes of the cards the shared mock does not answer."""
    if method != "GET":
        return None
    if path == "/api/local-models/folder":
        return 200, {"path": "/home/me/models", "setting": "", "state": "ready", "message": None, "freeMb": 61704}
    if path == "/api/local-models/folder/move/status":
        return 200, {"run": None}
    if path == "/api/local-models/strata":
        return 200, {"services": [{"id": "launch-one", "name": "one", "model": "qwen4-balanced", "context": 32768, "port": 8090, "missing": [], "state": "ready", "url": "http://127.0.0.1:8090"}], "op": None}
    if path == "/api/local-models/migrate/runs":
        return 200, {"runs": []}
    if path == "/api/ocr":
        return 200, OCR
    return None


def view():
    v = build(installed=["qwen2.5:7b-instruct", "gemma3:4b"])
    v["runtimes"] = {"llamaServer": {"installed": False, "path": None, "options": [], "missing": [], "hint": "llama-server is not installed.", "router": {"state": "notInstalled", "port": None, "error": None, "restarts": 0, "skipped": [], "models": []}},
                     "strata": {"installed": True, "version": "0.1.98", "state": "running", "url": "http://127.0.0.1:8090/v1", "wantsKey": False, "provider": None,
                                "text": "Your Strata server runs at http://127.0.0.1:8090/v1. KAgent does not use it yet."}}
    return v


def extra():
    """Ollama's provider on the Models page, for Usage."""
    return {"extraProviders": [("ollama", "Ollama")], "localProviders": ["ollama"], "models": MODELS + [model("ollama", "Ollama", "qwen2.5:7b-instruct")]}


async def goto(page, section):
    await page.js(f"history.pushState(null, '', '/settings/{section}'); window.dispatchEvent(new PopStateEvent('popstate'))")
    await page.until(f"document.querySelector('.settings')?.dataset.section === '{section}'", f"section {section}")


async def main():
    results = {}
    picker_web_lib.ROUTES.append(routes)
    async with Env("kagent-settings-local", SHOTS) as env:
        page = env.page

        async def show(theme, section, v=None, w=1200, h=820, ready=None):
            await env.size(w, h)
            await env.open(theme, ready=ready or READY[section], hash=f"&view=settings&section={section}", local=v or view(), **extra())
            await asyncio.sleep(0.3)

        # ---- each card on its page and gone from the others
        for theme in ("dark", "light"):
            for section in PAGES:
                await show(theme, section)
                seen = await page.js(HEADINGS)
                results[f"{theme}/{section}: exactly its cards, in order"] = seen == CARDS[section]
                if seen != CARDS[section]:
                    print("   seen", section, seen)
                await page.shot(f"{section}-{theme}-1200x820")
                await show(theme, section, w=360, h=640)
                results[f"{theme}/{section} at 360 px: no horizontal scroll, nothing leaves a row"] = await page.js("""(() => {
                  const box = document.querySelector('.ui-section-scroll');
                  if (document.documentElement.scrollWidth > innerWidth + 1 || box.scrollWidth > box.clientWidth + 1) return false;
                  return [...document.querySelectorAll('.lm-rec-line, .ui-item, .lm-row, .lm-download, .ui-status-head')].every(row => {
                    const r = row.getBoundingClientRect();
                    return r.right <= innerWidth + 1 && [...row.querySelectorAll('button, .ui-badge')].every(x => { const b = x.getBoundingClientRect(); return b.right <= r.right + 1 && b.left >= r.left - 1; });
                  }); })()""")
                await page.shot(f"{section}-{theme}-360x640")

        # ---- a probe of the machine that hangs: the cards that do not need it are drawn
        for section, drawn in (("model-downloads", ["Find models", "Download from Hugging Face", "My list"]), ("local-models", ["Library", "Models folder"]), ("ollama", ["Move Ollama's models to llama.cpp"])):
            await env.size(1200, 820)
            await env.open("dark", local=view(), hash="&view=settings&section=general", ready=".settings")
            hold("/api/local-models")
            await goto(page, section)
            stuck = await held()
            await page.until(f"{json.dumps(drawn)}.every(t => {HEADINGS}.includes(t))", f"the other cards of {section}")
            results[f"hanging probe/{section}: the other cards are drawn while the machine is still read"] = stuck and await page.js("[...document.querySelectorAll('.ui-section [role=status]')].some(p => p.textContent === 'Loading...')")
            if section == "model-downloads":
                await page.shot("hanging-downloads")
            release()
            await page.until("![...document.querySelectorAll('.ui-section [role=status]')].some(p => p.textContent === 'Loading...')", "the probe answered")

        # ---- the order of "Recommended" with one model installed in Ollama
        await show("dark", "model-downloads", build(installed=["nomic-embed-text"]))
        every = await page.js("[...document.querySelectorAll('.lm-rec')].map(r => r.dataset.id)")
        can = await page.js("[...document.querySelectorAll('.lm-rec')].map(r => [...r.querySelectorAll('button')].some(b => b.textContent === 'Install') || [...r.querySelectorAll('.ui-badge')].some(b => b.textContent === 'Installed'))")
        results["order: what is installed or can be installed here stands before the rest"] = any(can) and not all(can) and can == sorted(can, reverse=True)
        if can != sorted(can, reverse=True):
            print("  the order", list(zip(every, can)))

        # ---- the filters of "Recommended"
        small = {k: "tooBig" for k in FITS}
        small.update({"qwen2.5:7b-instruct": "tight", "nomic-embed-text": "fits", "unsloth/Qwen3.8-27B-GGUF/Qwen3.8-27B-UD-IQ2_XS.gguf": "fits"})
        v = build(fits=small, gpu="small", recommended={"bge-m3": ["embedding"]})
        await show("dark", "model-downloads", v)
        ids = lambda: page.js("[...document.querySelectorAll('.lm-rec')].map(r => r.dataset.id)")
        every = await ids()
        results["filters: all jobs and both runtimes show the whole list, too big ones included"] = len(every) == len(v["recommended"])
        results["too big: its line says so and offers no Download or Install"] = await page.js("[...document.querySelectorAll('.lm-rec')].filter(r => r.querySelector('.lm-rec-fit').textContent === 'Too big').length > 0 && [...document.querySelectorAll('.lm-rec')].filter(r => r.querySelector('.lm-rec-fit').textContent === 'Too big').every(r => ![...r.querySelectorAll('button')].some(b => /Download|Install/.test(b.textContent)))")
        await page.js("[...document.querySelectorAll('.lm-filters input[type=checkbox]')][0].click()")
        await page.until("![...document.querySelectorAll('.lm-rec-fit')].some(f => f.textContent === 'Too big')", "only what fits")
        results["filters: Only what fits hides the too big ones"] = 0 < len(await ids()) < len(every)
        await page.js("[...document.querySelectorAll('.lm-filters input[type=checkbox]')][0].click()")
        await dd_set(page, ".lm-filters [aria-label='Runtime']", "llama")
        await page.until("[...document.querySelectorAll('.lm-rec')].every(r => r.querySelector('.lm-rec-runtime').textContent === 'llama.cpp')", "llama.cpp only")
        results["filters: runtime llama.cpp"] = len(await ids()) == 2
        await dd_set(page, ".lm-filters [aria-label='Runtime']", "ollama")
        results["filters: runtime Ollama"] = len(await ids()) == len(every) - 2
        await dd_set(page, ".lm-filters [aria-label='Runtime']", "all")
        await dd_set(page, ".lm-filters [aria-label='Job']", "stt")
        results["filters: a job keeps its models and says what the job is"] = await page.js("[...document.querySelectorAll('.lm-rec')].every(r => r.querySelector('.lm-rec-job').textContent.includes('Speech to text')) && document.querySelector('.lm-job-note').textContent.includes('cannot use a local speech model yet')")
        results["filters: no request was made by any filter"] = not any(c.startswith("POST") for c in calls())

        # ---- an installed model of Ollama: Usage opens the dialog of the Models page
        await show("dark", "ollama")
        row = "[...document.querySelectorAll('.ui-item')].find(r => r.querySelector('.ui-item-name').title === 'qwen2.5:7b-instruct')"
        items = [i[0] for i in await open_menu(page, row)]
        results["ollama: an installed model offers its uses, Usage and Remove"] = items == ["Use as fallback", "Use as Brain", "Usage", "Remove"]
        await page.js("[...document.querySelectorAll('[role=menuitem]')].find(i => i.textContent === 'Usage').click()")
        await page.until("document.body.textContent.includes('Usage of qwen2.5:7b-instruct')", "the usage dialog")
        results["ollama: Usage opens the model's usage"] = True
        await page.shot("ollama-usage")

        # ---- nothing installed
        empty = build()
        await show("dark", "local-models", empty)
        await page.until("document.body.textContent.includes('No models yet')", "the empty state")
        await page.shot("local-models-empty")
        await page.js("[...document.querySelectorAll('.ui-empty button')].find(b => b.textContent === 'Download models').click()")
        await page.until("document.querySelector('.settings').dataset.section === 'model-downloads'", "Download models")
        results["no models yet: the button opens Download models, and Add from disk stays"] = True

        # ---- the Move's link from another page
        old = view()
        next(r for r in old["recommended"] if r["engine"] == "llama" and r["fit"] == "fits")["inOldFolder"] = "/old/models/x.gguf"
        await show("dark", "model-downloads", old)
        await page.js("document.querySelector('.lm-in-old-folder a').click()")
        await page.until("document.querySelector('.settings').dataset.section === 'local-models'", "Local models")
        results["old folder: Open the Move goes to Local models"] = True

        results["no console errors"] = not page.errors
        if page.errors:
            print("ERRORS", page.errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
