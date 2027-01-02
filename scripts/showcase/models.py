"""Showcase scenes of the area Models and providers: usage, routes, the model chooser, local models and OCR, media, comparisons and training."""
import io, json
import library_web_lib as library
from picker_web_lib import model
from showcase import borrow, scene

usage, _ = borrow("test-usage-page-web.py")
chooser, _ = borrow("test-chooser-web.py")
ocr, OCR_ROUTES = borrow("test-ocr-web.py")
media, _ = borrow("media_web_lib.py")
MEDIA_ROUTES = [media.route]
compare, COMPARE_ROUTES = borrow("test-compare-web.py")
training, TRAINING_ROUTES = borrow("test-training-web.py")
hubds, HUBDS_ROUTES = borrow("training_hub_web_lib.py")
AT = "2026-12-22T{:02d}:00:00Z"

# ---- usage: a week of requests by provider and source
r, ago = usage.row, usage.ago
ROWS = [r(ago(d), "anthropic", "Anthropic", "claude-opus-4-6", src, n, n * 4200, n * 380, round(n * 0.031, 2))
        for d, src, n in ((0, "chat", 14), (1, "chat", 9), (2, "voice", 6), (3, "chat", 17), (4, "task", 5), (5, "chat", 11), (6, "subagent", 8))]
ROWS += [r(ago(d), "gemini", "Google Gemini", "gemini-3.8-flash", src, n, n * 2100, n * 150)
         for d, src, n in ((0, "voice", 22), (1, "chat", 30), (2, "task", 12), (3, "voice", 18), (4, "chat", 25), (5, "task", 9), (6, "chat", 16))]
ROWS += [r(ago(d), "ollama", "Ollama", "qwen2.5:7b-instruct", "subagent", n, n * 1500, n * 200) for d, n in ((0, 7), (2, 12), (5, 4))]


async def to_bars(page):
    await page.until("document.querySelectorAll('.up-bar').length > 0", "the bars")


# ---- routes: a chat route that moves on when a model is out
G, A, O = "gemini::models/gemini-3.8-flash", "anthropic::claude-haiku-4-5", "ollama::qwen2.5:7b-instruct"
ROUTE_MODELS = [model("anthropic", "Anthropic", "claude-opus-4-6", ["low", "medium", "high"], True), model("anthropic", "Anthropic", "claude-haiku-4-5"),
                model("gemini", "Google Gemini", "models/gemini-3.8-flash", [], True), model("ollama", "Ollama", "qwen2.5:7b-instruct", local=True)]
ROUTES = {"everyday": {"job": "chat", "entries": [{"model": G, "credential": "work"}, {"model": G}, {"model": A}, {"model": O}]},
          "eyes": {"job": "vision", "entries": [{"model": G}]}}
STATES = {f"{G}|work": {"state": "out", "why": "is out of Requests per day until 09:00", "until": "2099-01-01T09:00:00Z"}}


def media_cards(method, path, body):
    """The Models page also reads the Media and Recipes cards: the media suite's answers, without its providers."""
    if method == "GET" and path in ("/api/media/budget", "/api/media/recipes"):
        media.STATE.setdefault("recipes", json.loads(json.dumps(media.RECIPES)))
        return media.route(method, path, body)
    return None


async def to_routes(page):
    await page.until("!!document.querySelector('.rt[data-route=everyday]')", "the Routes card")
    await page.js("document.querySelector('.rt[data-route=everyday]').closest('section, .ui-card') .scrollIntoView({block: 'start'})")


async def open_chooser(page):
    await page.js("document.querySelector('.mm-trigger').click()")
    await page.until("!!document.querySelector('.mc')", "the chooser")
    await chooser.type_search(page, "flash")
    await page.until("document.querySelectorAll('.mc-model').length > 0", "the found models")


# ---- local models: the OCR card
def ocr_view():
    ocr.STATE["view"] = ocr.view(canRead=True, tesseract={"tessdata": {"state": "installed", "installed": True, "progress": None, "error": None, "sizeMb": 21}})


async def to_ocr(page):
    await page.until("!!document.querySelector('.ocr-card')", "the OCR card")
    await page.js("document.querySelector('.ocr-card').scrollIntoView({block: 'start'})")


# ---- media: two pictures made in a conversation, drawn here
def lighthouse(w, h, sky, sea):
    from PIL import Image, ImageDraw
    img = Image.new("RGB", (w, h), sky)
    d = ImageDraw.Draw(img)
    for i in range(h // 2):  # the evening sky gets lighter toward the sea
        t = i / (h / 2)
        d.line((0, i, w, i), fill=tuple(int(sky[k] + (255 - sky[k]) * t * 0.5) for k in range(3)))
    d.rectangle((0, h * 0.62, w, h), fill=sea)
    d.polygon([(w * 0.62, h * 0.62), (w * 0.9, h * 0.62), (w * 0.84, h * 0.5), (w * 0.66, h * 0.52)], fill=(60, 52, 48))
    d.rectangle((w * 0.72, h * 0.22, w * 0.78, h * 0.52), fill=(235, 232, 226))
    for y in (0.3, 0.42):
        d.rectangle((w * 0.72, h * y, w * 0.78, h * (y + 0.04)), fill=(196, 60, 52))
    d.rectangle((w * 0.715, h * 0.17, w * 0.785, h * 0.22), fill=(250, 214, 110))
    d.polygon([(w * 0.785, h * 0.18), (w, h * 0.1), (w, h * 0.3)], fill=(252, 236, 170))
    out = io.BytesIO()
    img.save(out, format="PNG")
    return out.getvalue()


MEDIA_CHAT = [
    {"role": "user", "content": "Draw a lighthouse at dusk for the club's poster, two versions."},
    {"role": "assistant", "content": "", "toolCalls": [{"id": "c1", "name": "create_image", "input": {"prompt": "a lighthouse at dusk", "n": 2}}]},
    {"role": "tool", "content": media.RESULT, "toolName": "create_image", "toolCallId": "c1"},
    {"role": "assistant", "content": "Here are two versions. The first has the warmer sky; say which one you want and I make it in poster size."},
]


def pictures():
    media.fresh()
    media.FILES["img1"] = (lighthouse(640, 400, (64, 52, 120), (30, 52, 90)), "image/png")
    media.FILES["img2"] = (lighthouse(300, 300, (150, 70, 60), (40, 60, 92)), "image/png")
    for k in ("img1", "img2"):
        media.METAS[k]["prompt"] = "a lighthouse at dusk"


# ---- compare: three candidates for one task, side by side
def comparisons():
    cands = json.loads(json.dumps(compare.CANDS))
    cands[1]["findings"] = [{"severity": "must", "file": "src/health.rs", "line": 3, "what": "the route answers 500 when the database is down", "why": "a health check must say so, not fail"}]
    compare.STATE["cmps"] = {"cmp_11111111": compare.comparison(cands=cands)}


async def open_compare(page):
    await page.until("!!document.querySelector('[data-compare]')", "the list")
    await page.js("document.querySelector('[data-compare=cmp_11111111]').click()")
    await page.until("document.querySelectorAll('.cmp-table thead th[data-label]').length === 3", "the table")


# ---- training: a finished run with its before and after
def trained():
    training.reset(runs=[training.DONE])
    training.S["extra"] = {training.DONE["id"]: dict(eval=training.EVAL, train={"step": 120, "total": 120, "loss": 0.31, "checkpoint": None}, loss=training.LOSS)}


async def open_trained(page):
    await page.until("!!document.querySelector('[data-testid=sandbox]')", "the Training page")
    await page.js(f"document.querySelector('[data-id={training.DONE['id']}] button').click()")
    await page.until("!!document.querySelector('[data-testid=run-page]')", "the run page")
    await page.js("[...document.querySelectorAll('h3, h4, .ui-card-title')].find(e => e.textContent.trim() === 'Training')?.scrollIntoView({block: 'start'})")


# ---- training datasets: a dataset looked at on the Hub, its licence ticked, nothing downloaded yet
def hub_reset():
    hubds.reset()
    # Ordinary rows: the suite's own rows hold hostile text on purpose, and a picture shows an ordinary dataset.
    rows = [["Write a function that adds two numbers.", "fn add(a: i32, b: i32) -> i32 { a + b }"], ["Reverse a string without allocating.", "fn rev(s: &str) -> impl Iterator<Item = char> + '_ { s.chars().rev() }"]]
    hubds.S["fixtures"]["acme/rust-tasks"]["firstRows"] = dict(hubds.ROWS, rows=[[hubds.cell(c) for c in r] for r in rows])


async def hub_look(page):
    await page.until("!!document.querySelector('[aria-label=\"Dataset on Hugging Face\"]')", "the card of datasets from Hugging Face")
    await page.js("""(() => { const i = document.querySelector('[aria-label="Dataset on Hugging Face"]');
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'acme/rust-tasks'); i.dispatchEvent(new Event('input', {bubbles: true})); })()""")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Look at it').click()")
    await page.until("!!document.querySelector('[data-testid=hub-preview]')", "the preview")
    await page.js("document.querySelector('[data-testid=hub-licence-tick] input').click()")
    await page.js("document.querySelector('[data-testid=hub-licence]').scrollIntoView({block: 'start'})")


SETTINGS = "&view=settings&section="
SCENES = [
    scene("usage-spend-1", "Anthropic", hash=SETTINGS + "usage", ready=".ui-section-head", init=usage.INIT, after=to_bars, report=ROWS, usage=usage.USAGE),
    scene("routes-1", "everyday", hash=SETTINGS + "models", ready=".ui-section-head", after=to_routes, handlers=[media_cards], models=ROUTE_MODELS, default=G, routes=ROUTES,
          route_states=STATES, credentials={"gemini": [{"name": "work", "hasKey": True}]}, session={"model": None}),
    scene("model-chooser-1", "gemini-3.8-flash", ready=".mm-trigger", after=open_chooser, **chooser.CFG),
    scene("local-models-ocr-1", "Tesseract", hash=SETTINGS + "local-models", ready=".lm-row, .lm-help, .ui-empty", before=ocr_view, after=to_ocr,
          handlers=OCR_ROUTES, local=library.build(installed=["qwen2.5:7b-instruct", "gemma3:4b"])),
    scene("media-1", "Here are two versions", ready=".bubble", before=pictures, handlers=MEDIA_ROUTES,
          sessions={"s1": {"title": "Poster for the club", "updatedAt": AT.format(9)}}, messages={"s1": MEDIA_CHAT}),
    scene("compare-1", "Add the health route", hash="&view=runs", before=comparisons, after=open_compare, handlers=COMPARE_ROUTES, sidebar=False, **compare.cfg([])),
    scene("training-1", "rust-coder-v5", hash=SETTINGS + "training", before=trained, after=open_trained, handlers=TRAINING_ROUTES, models=training.MODELS),
    scene("training-datasets-1", "Datasets from Hugging Face", hash=SETTINGS + "training", before=hub_reset, after=hub_look, handlers=HUBDS_ROUTES),
]
