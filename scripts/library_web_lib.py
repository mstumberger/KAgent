"""The helpers the Local models suites share (S47 and the model library): the shipped list, the cards, the view of
GET /api/local-models for them, and the waits on the mock."""
import asyncio, json
from picker_web_lib import calls

SHIPPED = json.load(open("config/local-models.json"))["models"]
HASH = "&view=settings&section=local-models"
LLAMA = "&view=settings&section=llama-cpp"
OLLAMA = "&view=settings&section=ollama"
FITS = {"qwen2.5:7b-instruct": "fits", "llama3.1:8b": "fits", "qwen2.5:14b-instruct": "tight", "gemma3:4b": "fits", "gemma3:12b": "tight", "llama3.2-vision:11b": "tight",
        "nomic-embed-text": "fits", "bge-m3": "fits", "whisper-large-v3-turbo": "fits", "whisper-small": "fits",
        "unsloth/Qwen4-35B-A3B-GGUF/UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf": "tooBig", "unsloth/Qwen3.8-27B-GGUF/Qwen3.8-27B-UD-IQ2_XS.gguf": "fits"}
RECOMMENDED = {"llama3.1:8b": ["chat"], "gemma3:4b": ["vision"], "bge-m3": ["embedding"]}
GIB = 1024


CARDS = {"rtx": [{"name": "NVIDIA GeForce RTX 3060", "vramTotalMb": 12288, "vramFreeMb": 9550, "source": "nvidia-smi"}],
         "small": [{"name": "NVIDIA GeForce GTX 1650", "vramTotalMb": 4096, "vramFreeMb": 3900, "source": "nvidia-smi"}],
         "two": [{"name": "NVIDIA GeForce RTX 3070", "vramTotalMb": 8192, "vramFreeMb": 8000, "source": "nvidia-smi"}, {"name": "NVIDIA GeForce RTX 3060", "vramTotalMb": 8192, "vramFreeMb": 7000, "source": "nvidia-smi"}],
         "two12": [{"name": "NVIDIA GeForce RTX 3060", "vramTotalMb": 12288, "vramFreeMb": 12000, "source": "nvidia-smi"}, {"name": "NVIDIA GeForce RTX 3060", "vramTotalMb": 12288, "vramFreeMb": 10225, "source": "nvidia-smi"}]}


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


def llama_fields(e, installed, have=None):
    """What a llama entry adds to its row (local-models.md section 13B.2): the repository, the file, every shard, how many are found."""
    author, name, file = e["id"].split("/", 2)
    if "-00001-of-" in file:
        stem, tail = file.rsplit("-00001-of-", 1)
        files = [f"{stem}-{k:05d}-of-{tail}" for k in range(1, int(tail[:5]) + 1)]
    else:
        files = [file]
    n = len(files) if installed else (have or 0)
    paths = [f"/home/me/models/{author}/{name}/{f.rsplit('/', 1)[-1]}" for f in files[:n]]
    return {"repo": f"{author}/{name}", "file": file, "files": files, "parts": len(files) if len(files) > 1 else None, "have": n, "installed": bool(installed),
            "paths": paths, "installedMb": e["sizeMb"] if installed else 0, "preset": file.rsplit("/", 1)[-1].lower().replace(".gguf", "").split("-00001-of-")[0] if installed else None}


def build(fits=FITS, gpu="rtx", reachable=True, installed=(), used=None, pulls=(), recommended=RECOMMENDED, others=(), partial=None):
    """The view of GET /api/local-models for the shipped list: `installed` are ids, `used` maps an id to the settings that name it, `partial`
    maps a llama id to the shards found."""
    used = used or {}
    partial = partial or {}
    rec = []
    cards = CARDS.get(gpu, [])
    for e in SHIPPED:
        have = e["id"] in installed
        if e["engine"] == "llama":
            rec.append(dict(e, downloadable=True, fit=fits[e["id"]], placement=place(e["vramMb"], cards), sparse=False, fitNote=None, recommendedFor=[], installedId=None,
                            ref=None, usedFor=used.get(e["id"], []), **llama_fields(e, have, partial.get(e["id"]))))
            continue
        rec.append(dict(e, downloadable=e["engine"] == "ollama", fit=fits[e["id"]], placement=place(e["vramMb"], cards), sparse=False, fitNote=("2738 MB are in use by other programs at the moment" if gpu == "rtx" and e["vramMb"] > 9550 else None),
                        recommendedFor=recommended.get(e["id"], []) if gpu else [], installed=have, installedId=e["id"] if have else None,
                        ref=f"ollama::{e['id']}" if have else None, usedFor=used.get(e["id"], [])))
    machine = max(cards, key=lambda c: c["vramTotalMb"]) if cards else None
    return {"ollama": {"reachable": reachable, "version": "0.9.1" if reachable else None, "baseUrl": "http://127.0.0.1:11434"}, "gpu": machine, "gpus": cards, "vramSumMb": sum(c["vramTotalMb"] for c in cards),
            "ramTotalMb": 64000 if gpu else 16000, "ramFreeMb": 50000 if gpu else 12000,
            "installed": [{"id": i, "sizeMb": 3300, "jobs": [], "listed": True, "ref": f"ollama::{i}", "usedFor": used.get(i, [])} for i in installed if "/" not in i] + [{"id": o, "sizeMb": 4100, "jobs": [], "listed": False, "ref": None, "usedFor": []} for o in others],
            "recommended": rec, "pulls": list(pulls)}


async def press(page, scope, text):
    """Click the button `text` inside `scope` (a JS expression for an element) once it is enabled (an action in flight disables them)."""
    # The scope itself may not be drawn yet (a row that renders after the wait before this call): then the answer is "not yet", not an error.
    find = f"(() => {{ const s = {scope}; return s ? [...s.querySelectorAll('button')].find(b => b.textContent === {json.dumps(text)}) : undefined; }})()"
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




# The pages after the split (ui-settings.md section 30).
DOWNLOADS = "&view=settings&section=model-downloads"


def rec(mid):
    """A model's line in "Recommended" on Download models."""
    return f"document.querySelector('.lm-rec[data-id=\"{mid}\"]')"


def rec_btn(mid, text):
    return f"(s => s ? [...s.querySelectorAll('button')].find(b => b.textContent === {json.dumps(text)}) : undefined)({rec(mid)})"


async def open_menu(page, scope):
    """Opens the "..." menu of the row `scope` and answers its items as (label, disabled, title)."""
    await page.until(f"!!{scope} && !!{scope}.querySelector('.lm-more-button')", "the row's menu button")
    await page.js(f"{scope}.querySelector('.lm-more-button').click()")
    await page.until("!!document.querySelector('[role=menu]')", "the menu")
    return await page.js("[...document.querySelectorAll('[role=menu] [role=menuitem]')].map(i => [i.querySelector('.pop-text').textContent, i.getAttribute('aria-disabled') === 'true', i.title])")


async def close_menu(page):
    await page.key("Escape", "Escape", 27)
    await page.until("!document.querySelector('[role=menu]')", "the menu closed")


async def pick(page, scope, label):
    """Picks `label` of the row's menu."""
    await open_menu(page, scope)
    await page.js(f"[...document.querySelectorAll('[role=menu] [role=menuitem]')].find(i => i.querySelector('.pop-text').textContent === {json.dumps(label)}).click()")
