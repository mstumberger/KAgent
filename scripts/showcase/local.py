"""Showcase scenes of local models without Ollama: the models for llama.cpp, setting llama.cpp up, and the move of Ollama's models.
All of them are on Settings -> Local models; the answers are those of the UI suites test-local-models-web.py and test-local-setup-web.py."""
import json
from library_web_lib import build, press
from showcase import borrow, scene

dk, _ = borrow("test-disk-web.py")
_, FOOTPRINT_ROUTES = borrow("footprint_web_mock.py")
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
GB = 1_000_000_000
MODELS_LIST = dk.lst([
    dk.item("models:kagent:qwen2.5-vl-7b", "Qwen2.5-VL-7B-Instruct-Q4_K_M.gguf", int(4.7 * GB), "inUse", "", False, "in use by KAgent: the vision model of the settings", last=dk.NOW - 3600),
    dk.item("models:kagent:qwen2.5-vl-proj", "mmproj-Qwen2.5-VL-7B-Instruct-f16.gguf (projector)", int(1.4 * GB), "inUse", "", False, "in use by KAgent: the projector of the vision model", last=dk.NOW - 3600),
    dk.item("models:kagent:qwen3.8-27b", "Qwen3.8-27B-UD-IQ2_XS.gguf", int(7.1 * GB), "warn", warning="Downloaded again at the model's size, if you want it back.", last=dk.NOW - 86400 * 21),
    dk.item("models:kagent:prompt-cache", "llama.cpp prompt cache", int(1.2 * GB), "listOnly", "", False, "The prompt cache is listed only: the router empties it by itself.", last=dk.NOW - 600)])


async def to_models_list(page):
    await page.until("!!document.querySelector('.sys-tabs')", "the System tabs")
    await page.js("document.querySelector('.sys-tabs [data-tab=disk]').click()")
    await page.until("document.querySelectorAll('.cl-card').length === 6", "the six cards")
    await dk.open_card(page, "models")
    await dk.press_list(page, "models")
    await page.js("document.querySelector('.cl-card[data-group=models]').scrollIntoView({block: 'start'})")


SCENES = [
    scene("llama-models-1", "Qwen4", hash=HASH, ready=READY, after=to_llama, handlers=ALL, sidebar=False, local=build(gpu="two12")),
    scene("llama-setup-1", "is left alone", hash=HASH, ready=READY, before=plan, after=to_setup, handlers=ALL, sidebar=False, local=build(installed=["qwen2.5:7b-instruct"])),
    scene("llama-migrate-1", "qwen2.5:7b-instruct", hash=HASH, ready=READY, before=migrate, after=to_migrate, handlers=ALL, sidebar=False, local=build(installed=["qwen2.5:7b-instruct"])),
    scene("llama-callers-1", "mmproj-Qwen2.5-VL-7B", hash="&view=system", after=to_models_list, sidebar=False, handlers=FOOTPRINT_ROUTES, disk=dk.DISK, health=None,
          cleanup={"models": {"list": MODELS_LIST}}),
]
