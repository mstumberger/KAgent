"""Models and providers (what runs on this machine): local models and llama.cpp, the models folder, reading text, training."""
import asyncio, hashlib, json, os, struct

import live_lib
from whats_new_live.chat import chat_page, set_files
from whats_new_live.harness import NotLive, check


def make_gguf(path, size=2_000_000):
    """A file with a GGUF header and filler: enough to be listed, never to be loaded."""
    with open(path, "wb") as f:
        f.write(b"GGUF" + struct.pack("<IQQ", 3, 0, 0) + os.urandom(32) + bytes(size))


def fake_ollama(folder):
    """An Ollama models folder with one model `walk:latest`: a manifest and its blob."""
    blobs = os.path.join(folder, "blobs")
    os.makedirs(blobs)
    tmp = os.path.join(folder, "m.gguf")
    make_gguf(tmp)
    digest = hashlib.sha256(open(tmp, "rb").read()).hexdigest()
    os.rename(tmp, os.path.join(blobs, f"sha256-{digest}"))
    size = os.path.getsize(os.path.join(blobs, f"sha256-{digest}"))
    manifests = os.path.join(folder, "manifests", "registry.ollama.ai", "library", "walkmodel")
    os.makedirs(manifests)
    with open(os.path.join(manifests, "latest"), "w") as f:
        json.dump({"schemaVersion": 2, "mediaType": "application/vnd.docker.distribution.manifest.v2+json",
                   "layers": [{"mediaType": "application/vnd.ollama.image.model", "digest": f"sha256:{digest}", "size": size}]}, f)


async def llama_setup(s):
    await s.settings("local-models")
    await s.sees("set up llama.cpp", "official llama-server", "left alone")
    raise NotLive("downloads the official llama.cpp build from GitHub and runs it on a graphics card", "the Set up llama.cpp card says what it fetches and that a server of your own is left alone, against the real daemon (no card driver in the walk, so its button is off)")


async def llama_models(s):
    await s.settings("local-models")
    await s.sees("models for llama.cpp", "qwen4 35b-a3b", "needs 2 x 12 gb", "install")
    raise NotLive("Install downloads many GB from the Hugging Face Hub and needs llama-server", "the card lists the llama.cpp models with their sizes and card needs and an Install button, against the real daemon")


async def llama_callers(s):
    await s.settings("models")
    await s.sees("vision")
    folder = os.path.join(s.home, "home", "models-folder")
    os.makedirs(folder, mode=0o700, exist_ok=True)
    await s.open("/system", ready="main")
    await s.click("Disk", "button")
    await s.sees("models", "find duplicate model files")
    await s.click("Models", ".cl-head", seconds=10)
    await s.sees("models", seconds=10)
    raise NotLive("needs a model loaded in a llama.cpp router on a graphics card (screen watch, headlines, the trained model)", "the Vision model choice in Settings -> Models and the Models group of the Disk page")


async def llama_migrate(s):
    ollama = os.path.join(s.work, "ollama")
    fake_ollama(ollama)
    await s.settings("local-models")
    await s.fill('input[aria-label="Ollama\'s models folder"]', ollama)
    await s.click("Preview", "button")
    await s.sees("walkmodel", seconds=30)
    await s.shot("llama-migrate-preview")
    check(sorted(os.listdir(os.path.join(ollama, "blobs"))) and not os.path.exists(os.path.join(ollama, "kagent")), "Ollama's folder is left as it was")
    raise NotLive("Apply and Undo need llama-server to load the model on a graphics card", "Preview against a made Ollama folder lists its model and changes nothing")


async def models_folder(s):
    old = os.path.join(s.home, "home", "models")
    os.makedirs(old, mode=0o700, exist_ok=True)
    new = os.path.join(s.work, "bigdisk")
    os.makedirs(new, mode=0o700)
    make_gguf(os.path.join(old, "old-model.gguf"))
    await s.settings("local-models")
    await s.sees("models folder", "folder in use")
    await s.fill('input[aria-label="New models folder"]', new)
    await s.click("Save folder", "button")
    await s.click("Use this folder", "button")
    await s.wait(lambda: new in json.dumps(s.api("GET", "/api/local-models")), "the new folder to be in use")
    await s.sees(new)
    await s.click("Look what would move", "button")
    await s.sees("files", "the folder before", seconds=20)
    check(os.path.exists(os.path.join(old, "old-model.gguf")), "nothing moved without Start")
    await s.open("/system", ready="main")
    await s.click("Disk", "button")
    await s.click("Find duplicate model files", "button")
    await s.sees("duplicate", seconds=20)
    await s.restart()
    return "another folder is saved after a confirmation, Look what would move reads the old one and moves nothing, Disk looks for files stored twice (moving downloaded files needs a download from the Hub)"


async def local_models_ocr(s):
    await s.settings("local-models")
    await s.sees("graphics card", "text from images", "tesseract", "i have read the licence")
    await s.page.js("[...document.querySelectorAll('label')].find(l => l.textContent.includes('I have read the licence')).querySelector('input').click()")
    await s.page.until("[...document.querySelectorAll('button')].some(b => b.textContent === 'Install' && !b.disabled)", "Install enabled after the licence")
    await s.fake_ocr("INVOICE 4711 total 12 euro")
    try:
        s.api("PUT", "/api/settings", {"vision": {"images": "textOnly"}})
        png = os.path.join(s.work, "scan.png")
        live_lib.make_png(png, 320, 200)
        s.model.say("what does it say", "It says invoice 4711.")
        await chat_page(s, "ocr chat")
        await set_files(s, "Attach images", [png])
        await s.send("what does it say?")
        await s.sees("it says invoice 4711", seconds=30)
        check("INVOICE 4711 total 12 euro" in json.dumps(s.model.requests[-1]), "the text read from the picture reached the model")
    finally:
        s.api("PUT", "/api/settings", {"vision": {"images": "picture"}})
        await s.restart(KAGENT_FAKE_OCR=None)
    raise NotLive("downloading a recommended model or the reading engines needs the real download hosts", "the card shows the graphics card and the licence tick enables Install; with fake engines a screenshot's text reaches the model")


async def ocr_slovenian_better(s):
    await s.fake_ocr("Čokolada je na sliki in še žemlja za malico", tesseract="Čokolada je na sliki, še žemlja in kruh za malico")
    try:
        png = os.path.join(s.work, "slo.png")
        live_lib.make_png(png, 320, 200)
        s.model.tool("read the picture", "read_text", {"image": {"file": png}}, "Read.")
        await chat_page(s, "slovenian")
        await s.send("read the picture")
        await s.sees("read.", seconds=30)
        results = [str(m.get("content")) for r in s.model.requests for m in r["messages"] if m.get("role") == "tool" and "žemlja" in str(m.get("content"))]
        check(results, "the model got the text")
        check("Tesseract" in results[-1] and "kruh" in results[-1], f"the better reading and why: {results[-1][:400]}")
        await s.page.js("[...document.querySelectorAll('.tool-head')].at(-1).click()")
        await s.sees("read again with tesseract")
    finally:
        await s.restart(KAGENT_FAKE_OCR=None)
    return "Slovenian text is read twice, Tesseract's reading is kept and the note says why (fake engines)"


async def training(s):
    await s.settings("training")
    await s.sees("teacher", "new run", "try the pipeline")
    await s.click("New run", "button")
    await s.sees("area and sources", "teacher and budget", "student and name", "when", "summary")
    await s.click("Next", "button")
    await s.sees("teacher")
    raise NotLive("a run needs cargo in a sandbox, a graphics card and the trainer to teach and compare a model", "Settings -> Training opens the New run steps (area, teacher and budget) against the real daemon")


async def training_datasets(s):
    await s.settings("training")
    await s.sees("datasets from hugging face", "look at it", "licence")
    await s.fill('input[aria-label="Dataset"], input[placeholder*="author/name"]', "walk/dataset")
    await s.click("Look at it", "button")
    await s.page.until("document.querySelector('[role=alert], .ui-inline-bad, .ui-note.warn-text') !== null", "the refusal when the Hub cannot be reached", 30)
    raise NotLive("looking at and downloading a dataset needs the Hugging Face Hub", "the card takes a dataset name and says in words that the Hub could not be reached")


WALKS = {"llama-setup": llama_setup, "llama-models": llama_models, "llama-callers": llama_callers, "llama-migrate": llama_migrate,
         "models-folder": models_folder, "local-models-ocr": local_models_ocr, "ocr-slovenian-better": ocr_slovenian_better,
         "training": training, "training-datasets": training_datasets}
