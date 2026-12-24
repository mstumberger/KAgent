"""Showcase scenes of local models without Ollama: the models for llama.cpp, setting llama.cpp up, and the move of Ollama's models.
All of them are on Settings -> Local models; the answers are those of the UI suites test-local-models-web.py and test-local-setup-web.py."""
import json
from library_web_lib import build, press
from showcase import borrow, scene

lm, MIGRATE_ROUTES = borrow("test-local-models-web.py")
setup, SETUP_ROUTES = borrow("local_setup_web_lib.py")
HASH = "&view=settings&section=local-models"
READY = ".lm-row, .lm-help, .ui-empty"
Q4 = "unsloth/Qwen4-35B-A3B-GGUF/UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf"
FOREIGN = dict(setup.FOREIGN, program="/opt/llama/bin/llama-server")  # the suite's program name is hostile text on purpose; a picture shows an ordinary one


def scroll(label, block="start"):
    return f"(() => {{ const e = document.querySelector('[aria-label=\"{label}\"]'); (e.closest('.ui-card') || e).scrollIntoView({{block: '{block}'}}); }})()"


async def to_llama(page):
    await page.until("!!document.querySelector('[aria-label=\"Models for llama.cpp\"] .lm-llama')", "the card of models for llama.cpp")
    await page.js(scroll("Models for llama.cpp"))


def plan():
    setup.RT["plan"] = dict(setup.PLAN, foreign=[FOREIGN])
    setup.RT["view"] = setup.rt_view(foreign=[FOREIGN])


async def to_setup(page):
    await page.until("!!document.querySelector('[aria-label=\"Set up llama.cpp\"] .lm-setup-plan')", "the setup plan")
    await page.js(scroll("Set up llama.cpp", "end"))


def migrate():
    lm.MIG["runs"] = []


async def to_migrate(page):
    card = "document.querySelector('[aria-label=\"Move from Ollama\"]')"
    await page.until(f"!!{card}", "the move card")
    await press(page, card, "Preview")
    await page.until(f"!!{card}.querySelector('.lm-migrate-table')", "the preview")
    await page.js(scroll("Move from Ollama"))


ALL = SETUP_ROUTES + MIGRATE_ROUTES  # the page reads every card of the view, so each scene answers all of them
SCENES = [
    scene("llama-models-1", "Qwen4", hash=HASH, ready=READY, after=to_llama, handlers=ALL, sidebar=False, local=build(gpu="two12")),
    scene("llama-setup-1", "is left alone", hash=HASH, ready=READY, before=plan, after=to_setup, handlers=ALL, sidebar=False, local=build(installed=["qwen2.5:7b-instruct"])),
    scene("llama-migrate-1", "qwen2.5:7b-instruct", hash=HASH, ready=READY, before=migrate, after=to_migrate, handlers=ALL, sidebar=False, local=build(installed=["qwen2.5:7b-instruct"])),
]
