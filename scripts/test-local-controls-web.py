#!/usr/bin/env python3
"""The owner's controls of the local servers and the tags editor in headless Chrome against a mocked API: the card "Router service" of the
page llama.cpp (docs/specs/local-models.md 13.7a), Strata's services and "Add a downloaded model" (13H.2), and "Edit tags" of a model
(docs/specs/models.md 14.0). Run from the repo root after a build of web/ (KAGENT_DIST=<dir> names a build elsewhere); screenshots go to
/tmp/kagent-controls-shots/."""
import asyncio, json, sys, tempfile
import picker_web_lib as lib
from picker_web_lib import Env, report
from library_web_lib import build
from models_web_lib import open_provider
from picker_web_lib import model_menu

SHOTS = tempfile.gettempdir() + "/kagent-controls-shots"
CALLS = []
UP = {"on": False, "missing": False}


def service():
    return {"id": "launch-one", "name": "one", "model": "qwen4-balanced", "context": 32768, "port": 8090, "missing": ["/m/a.gguf"] if UP["missing"] else [], "state": "ready" if UP["on"] else "stopped", "url": "http://127.0.0.1:8090" if UP["on"] else None}


CONFIG = {"enabled": True, "contextWindow": 128000, "maxOutputTokens": 8192, "supportsToolCall": True, "supportsImage": False, "reasoningLevels": [], "reasoningPatches": {}, "supportsLive": False, "supportsJsonSchema": False, "liveProtocol": None, "requestPatch": {}, "roles": ["chat"]}


def row(mid, **tags):
    return {"id": mid, "name": "", "enabled": True, "roles": ["chat"], "smart": True, "apiType": None, "effectiveApiType": "openai-chat-completions", "config": {}, "inherited": CONFIG, "effective": CONFIG, **tags}


PROVIDER = {"id": "gw", "name": "Router", "templateId": "custom", "enabled": True, "local": True, "tightestLimit": None, "api": {"type": "openai-chat-completions", "baseUrl": "http://127.0.0.1:9/v1", "headers": {}}, "apiKeyMasked": "", "hasKey": False, "modelsFetchedAt": None, "lastError": "",
            "models": [row("m1", tags=["thinking", "35b", "mine"], listedTags=[], autoTags=["thinking", "35b", "moe"], ownTags=["mine"], hiddenTags=["moe"]), row("m2", tags=["work"], listedTags=[], autoTags=[], ownTags=["work"], hiddenTags=[])]}


def route(method, path, body):
    if method != "GET":
        CALLS.append((method, path, json.loads(body) if isinstance(body, (str, bytes)) and body else body))
    if path == "/api/local-models/strata":
        return 200, {"services": [service()], "op": None}
    if path.startswith("/api/local-models/strata/"):
        what = path.rsplit("/", 1)[1]
        if what == "plan":
            return 200, {"service": "launch-mine", "title": "Mine", "port": 8081, "downloadGb": 1.5, "text": "About 1.5 GB to download."}
        UP["on"] = what in ("start", "restart", "free")
        return 204, None
    if path == "/api/local-models/router/free":
        return 200, {"unloaded": ["tiny"], "failed": []}
    if path == "/api/local-models/router/restart":
        return 200, {"waiting": True}
    if path in ("/api/local-models/router/stop", "/api/local-models/router/start"):
        return 204, None
    if path == "/api/providers" and method == "GET":
        return 200, {"providers": [PROVIDER]}
    if path == "/api/providers/gw" and method == "PUT":
        return 200, PROVIDER
    if path == "/api/media/budget":
        return 200, {"budgets": [], "unpriced": {"today": 0, "month": 0}, "day": "2026-12-28", "month": "2026-12"}
    if path == "/api/media/recipes":
        return 200, {"recipes": []}
    if path == "/api/telegram":
        return 200, {"enabled": False, "configured": False, "status": "off", "paired": False, "botUsername": None, "chatId": None, "pendingCode": None, "lastError": None, "pairedAt": None}
    return None


def view(state="running"):
    v = build()
    models = [{"id": "tiny", "path": "/m/tiny.gguf", "status": "loaded" if state == "running" else "unloaded", "failed": False, "exitCode": None}]
    v["runtimes"] = {"llamaServer": {"installed": True, "path": "/b/llama-server", "options": [], "missing": [], "hint": None, "router": {"state": state, "port": 4001, "error": None, "restarts": 0, "skipped": [], "models": models}},
                     "strata": {"installed": True, "version": "0.1.98", "state": "stopped", "url": None, "wantsKey": False, "provider": None, "text": "Strata is installed and no server of it runs."}}
    return v


def sent(method, path):
    return [b for m, p, b in CALLS if (m, p) == (method, path)]


def button(scope, text):
    return f"[...document.querySelectorAll('{scope} button')].find(b => b.textContent.trim() === '{text}')"


async def press(page, scope, text):
    b = button(scope, text)
    await page.until(f"!!({b}) && !({b}).disabled", f"the button {text}")
    await page.js(f"({b}).click()")


async def until_sent(method, path):
    for _ in range(100):
        if sent(method, path):
            return sent(method, path)[-1]
        await asyncio.sleep(0.05)
    raise TimeoutError(f"no {method} {path}: {CALLS}")


FITS = "document.documentElement.scrollWidth <= innerWidth + 1 && [...document.querySelectorAll('.ui-section-scroll button, .ui-section-scroll input')].every(b => b.getBoundingClientRect().right <= innerWidth + 1)"
R = "/api/local-models/router/"
S = "/api/local-models/strata/"


async def router_checks(env, results, t):
    page = env.page
    CALLS.clear()
    await env.open(t.split()[0], hash="&view=settings&section=llama-cpp", ready="[data-in-memory]", local=view())
    results[f"{t}, router: it names the models in memory"] = "tiny" in await page.js("document.querySelector('[data-in-memory]').textContent")
    results[f"{t}, router: nothing leaves the page"] = await page.js(FITS)
    await page.shot(f"router-{t.replace(' ', '-')}")
    await press(page, ".ui-section", "Free memory")
    await until_sent("POST", R + "free")
    await press(page, ".ui-section", "Restart")
    await until_sent("POST", R + "restart")
    await press(page, ".ui-section", "Stop")
    await page.until("document.body.textContent.includes('Stop the router?')", "the question")
    results[f"{t}, router: Stop asks first"] = not sent("POST", R + "stop")
    await press(page, "[role=dialog], [role=alertdialog]", "Stop")
    results[f"{t}, router: a confirmed Stop ends it"] = await until_sent("POST", R + "stop") == {"force": True}
    await env.open(t.split()[0], hash="&view=settings&section=llama-cpp", ready="[data-in-memory]", local=view("stopped"))
    results[f"{t}, router: a stopped one offers Start only"] = await page.js(f"!!({button('.ui-section', 'Start')}) && !({button('.ui-section', 'Free memory')}) && !({button('.ui-section', 'Stop')})")


async def strata_checks(env, results, t):
    page = env.page
    CALLS.clear()
    UP.update(on=False, missing=False)
    await env.open(t.split()[0], hash="&view=settings&section=strata", ready=".lm-service", local=view())
    results[f"{t}, strata: nothing leaves the page"] = await page.js(FITS)
    await page.shot(f"strata-{t.replace(' ', '-')}")
    await press(page, ".lm-service", "Start")
    results[f"{t}, strata: Start names the service"] = await until_sent("POST", S + "start") == {"service": "launch-one"}
    await press(page, ".lm-service", "Free memory")
    await until_sent("POST", S + "free")
    await press(page, ".lm-service", "Stop")
    results[f"{t}, strata: Stop asks first"] = not sent("POST", S + "stop")
    await press(page, "[role=dialog], [role=alertdialog]", "Stop")
    await until_sent("POST", S + "stop")
    for n, text in ((0, "/m/own.gguf"), (1, "Mine")):
        await page.js(f"document.querySelectorAll('.lm-add-service input[type=text]')[{n}].focus()")
        await page.send("Input.insertText", text=text)
    await press(page, ".lm-add-service", "Check and add")
    await page.until("document.body.textContent.includes('About 1.5 GB to download.')", "the plan")
    results[f"{t}, strata: a file is added only after its download size was shown"] = not sent("POST", S + "add") and sent("POST", S + "plan")[-1] == {"path": "/m/own.gguf", "name": "Mine", "context": 32768}
    await press(page, "[role=dialog], [role=alertdialog]", "Download 1.5 GB and start")
    results[f"{t}, strata: the add carries that size"] = (await until_sent("POST", S + "add"))["downloadGb"] == 1.5
    UP.update(on=False, missing=True)
    await env.open(t.split()[0], hash="&view=settings&section=strata", ready=".lm-service", local=view())
    results[f"{t}, strata: a service whose file is gone cannot start"] = await page.js(f"({button('.lm-service', 'Start')}).disabled && document.querySelector('.lm-service').textContent.includes('Files missing')")


DROP = """((tag, side) => {
  const chip = [...document.querySelectorAll('.tg-chip')].find(c => c.querySelector('span').textContent === tag), box = document.querySelector(`[data-tags=${side}]`), dataTransfer = new DataTransfer();
  const fire = (el, type) => el.dispatchEvent(new DragEvent(type, {bubbles: true, cancelable: true, dataTransfer}));
  fire(chip, 'dragstart'); fire(box, 'dragover'); fire(box, 'drop'); fire(chip, 'dragend');
})(%s, %s)"""


async def tag_checks(env, results, t):
    page = env.page
    CALLS.clear()
    await env.open(t.split()[0], hash="&view=settings&section=models", ready=".pv-providers")
    await open_provider(page)
    await model_menu(page, "m1", "Edit tags")
    await page.until("!!document.querySelector('.tg-boxes')", "the tags dialog")
    tags = lambda side: page.js(f"[...document.querySelectorAll('[data-tags={side}] .tg-chip span')].map(e => e.textContent)")
    results[f"{t}, tags: shown and not shown, with the tags of other models"] = [await tags("shown"), await tags("hidden")] == [["thinking", "35b", "mine"], ["moe", "work"]]
    await page.shot(f"tags-{t.replace(' ', '-')}")
    await page.js(DROP % ('"moe"', '"shown"'))
    await page.until("[...document.querySelectorAll('[data-tags=shown] .tg-chip span')].some(e => e.textContent === 'moe')", "the dragged tag")
    await page.js(DROP % ('"thinking"', '"hidden"'))
    await page.js("document.querySelector('[aria-label=\"Take mine off\"]').click()")
    await page.js("document.querySelector('[aria-label=\"New tag\"]').focus()")
    await page.send("Input.insertText", text="My Pick")
    await press(page, ".tg-add", "Add")
    await page.until("[...document.querySelectorAll('[data-tags=shown] .tg-chip span')].some(e => e.textContent === 'my-pick')", "the typed tag")
    results[f"{t}, tags: nothing is saved before Save"] = not sent("PUT", "/api/providers/gw")
    await page.js("document.querySelector('[aria-label=\"New tag\"]').focus()")
    await page.send("Input.insertText", text="a/b")
    await press(page, ".tg-add", "Add")
    results[f"{t}, tags: a wrong tag is refused with the rule"] = "1 to 24" in (await page.js("document.querySelector('[role=dialog] [role=alert]')?.textContent") or "")
    results[f"{t}, tags: the dialog fits"] = await page.js("[...document.querySelectorAll('.tg-box, .tg-add button')].every(e => e.getBoundingClientRect().right <= innerWidth + 1)")
    await press(page, "[role=dialog]", "Save")
    body = await until_sent("PUT", "/api/providers/gw")
    results[f"{t}, tags: Save sends the own and the hidden tags"] = body == {"models": [{"id": "m1", "ownTags": ["my-pick"], "hiddenTags": ["thinking"]}]}
    if body["models"][0]["ownTags"] != ["my-pick"]:
        print("   sent", body)


async def main():
    results = {}
    lib.ROUTES.append(route)
    async with Env("kagent-controls", SHOTS) as env:
        for theme, w, h in (("dark", 1200, 820), ("light", 360, 640)):
            await env.size(w, h)
            for checks in (router_checks, strata_checks, tag_checks):
                await checks(env, results, f"{theme} {w}x{h}")
        results["no console errors"] = not env.page.errors
        if env.page.errors:
            print("ERRORS", env.page.errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
