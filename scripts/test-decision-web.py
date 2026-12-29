#!/usr/bin/env python3
"""Decision models (docs/specs/decision.md sections 2 and 5) in headless Chrome against a mocked API: the field "Decision model" of the
Defaults card with its sentence, its chooser that offers the decision models only and marks them, a pick that saves `decisionModel`, a value
that is no decision model any more, the provider card (the badge, the switch, not in "Not used by KAgent"), the model dialog without the
roles, and the chat model's chooser without it.

The mock and the page driver are picker_web_lib.py (its `ROUTES` hook). Every wait is an `until`. Dark and light at 1200x820 and 340x460;
screenshots go to /tmp/kagent-decision-shots/. Run from the repo root after a build of web/ (KAGENT_DIST=<dir> names a build elsewhere)."""
import asyncio, json, sys, tempfile
import picker_web_lib as lib
from picker_web_lib import Env, model_menu, report, setting_puts
from models_web_lib import open_provider

SHOTS = tempfile.gettempdir() + "/kagent-decision-shots"
HASH = "&view=settings&section=models"
HASH_SETTINGS = "&view=settings&section=model-settings"
REF = "gw::nemotron-decision-8b"
STATE = {"value": ""}


def config(roles):
    return {"enabled": True, "contextWindow": 128000, "maxOutputTokens": 8192, "supportsToolCall": True, "supportsImage": False, "reasoningLevels": [], "reasoningPatches": {},
            "supportsLive": False, "supportsJsonSchema": False, "liveProtocol": None, "requestPatch": {}, "roles": roles}


def row(mid, roles, **details):
    c = config(roles)
    r = {"id": mid, "name": "", "enabled": True, "roles": roles, "smart": True, "apiType": None, "effectiveApiType": "openai-chat-completions", "config": {}, "inherited": c, "effective": c}
    return {**r, "details": {"free": False, "gated": False, **details}} if details else r


# The second row had its roles pinned as chat before the list said what it is; the third is a cloud list's own decision model.
ROWS = [row("qwen", ["chat"]), row("nemotron-decision-8b", ["decision"], kind="decision"), row("old-decision", ["chat"], kind="decision"), row("jev-1.13", [], kind="decision", recommendedApi="systemone")]
PROVIDER = {"id": "gw", "name": "Router", "templateId": "custom", "enabled": True, "local": True, "tightestLimit": None, "api": {"type": "openai-chat-completions", "baseUrl": "http://127.0.0.1:9/v1", "headers": {}},
            "apiKeyMasked": "", "hasKey": False, "models": ROWS, "modelsFetchedAt": None, "lastError": ""}


def model(mid, **kw):
    return {**lib.model("gw", "Router", mid), "makes": ["text"], "accepts": ["text"], **kw}


def route(method, path, body):
    if path == "/api/settings" and method == "PUT" and "decisionModel" in (body or {}):
        # The daemon behind the mock has no such model, so it would refuse the pick: the mock takes it.
        lib.SETTING_PUTS.append(json.dumps(body))
        STATE["value"] = body["decisionModel"]
        return 200, {**json.loads(lib.daemon("GET", "/api/state")[1])["settings"], "decisionModel": STATE["value"]}
    if path == "/api/settings" and method == "GET" and STATE["value"]:
        return 200, {**json.loads(lib.daemon("GET", "/api/state")[1])["settings"], "decisionModel": STATE["value"]}
    if path == "/api/state" and method == "GET" and STATE["value"]:
        state = json.loads(lib.daemon("GET", "/api/state")[1])
        state["settings"]["decisionModel"] = STATE["value"]
        return 200, state
    if path == "/api/models" and method == "GET":
        chat = [model("qwen")]
        return 200, {"chat": chat, "fast": chat, "vision": chat, "live": [], "image": [], "video": [], "music": [], "decision": [model("nemotron-decision-8b", makes=[], decision=True)], "routes": []}
    if path == "/api/providers" and method == "GET":
        return 200, {"providers": [PROVIDER]}
    if path == "/api/media/budget" and method == "GET":
        return 200, {"budgets": [], "unpriced": {"today": 0, "month": 0}, "day": "2026-12-27", "month": "2026-12"}
    if path == "/api/media/recipes" and method == "GET":
        return 200, {"recipes": []}
    if path == "/api/telegram" and method == "GET":
        return 200, {"enabled": False, "configured": False, "status": "off", "paired": False, "botUsername": None, "chatId": None, "pendingCode": None, "lastError": None, "pairedAt": None}
    return None


lib.ROUTES.append(route)
TRIGGER = "document.querySelector('.mc-trigger[aria-label=\"Decision model\"]')"
REFS = "[...document.querySelectorAll('.mc-model')].map(e => e.dataset.ref)"
CARD_ROW = "[...document.querySelectorAll('.pv-model')].find(r => r.querySelector('.pv-model-id')?.textContent === '%s')"


async def choose(page, trigger, what):
    await page.until(f"!!{trigger}", f"the {what} field")
    await page.js(f"{trigger}.click()")
    await page.until("!!document.querySelector('.mc-pop .mc')", f"the {what} chooser")
    await page.js("document.querySelector('.mc-provider[data-provider=gw]')?.click()")
    await page.until(f"{REFS}.length > 0", f"the models of {what}")


async def field_checks(env, results, t):
    page = env.page
    STATE["value"] = ""
    await env.open(t.split()[0], hash=HASH_SETTINGS, ready=".ui-section-head")
    await page.until(f"!!{TRIGGER}", "the Decision model field")
    results[f"{t}: the field says what it is for, and starts with none"] = await page.js("document.body.textContent.includes('Answers pick-one and yes-or-no questions for KAgent itself. It never chats.')") and "(none)" in await page.js(f"{TRIGGER}.textContent")
    await choose(page, TRIGGER, "Decision model")
    results[f"{t}: its chooser offers the decision models only"] = await page.js(REFS) == [REF]
    results[f"{t}: and marks them"] = await page.js("[...document.querySelectorAll('.mc-model .mc-tag')].some(e => e.textContent === 'Decision')")
    await page.shot(f"chooser-{t.replace(' ', '-')}")
    before = len(setting_puts())
    await page.js("document.querySelector('.mc-model').click()")
    await page.until(f"{TRIGGER}.textContent.includes('nemotron-decision-8b')", "the pick on the field")
    results[f"{t}: a pick saves decisionModel and nothing else"] = [json.loads(p) for p in setting_puts()[before:]] == [{"decisionModel": REF}]
    await choose(page, "document.querySelector('.mc-trigger[aria-label=\"Fast\"]')", "Fast")
    results[f"{t}: a chat job's chooser has no decision model"] = await page.js(REFS) == ["gw::qwen"]
    await page.key("Escape", "Escape", 27)
    STATE["value"] = "gw::qwen"
    await env.open(t.split()[0], hash=HASH_SETTINGS, ready=".ui-section-head")
    await page.until(f"!!{TRIGGER} && {TRIGGER}.textContent.includes('qwen')", "the kept value")
    await page.js(f"{TRIGGER}.click()")
    await page.until("!!document.querySelector('.mc-pop .mc')", "the chooser of the kept value")
    results[f"{t}: a value that is no decision model stays with the reason"] = await page.js("document.querySelector('.mc-pop').textContent.includes('is not a decision model')")
    await page.key("Escape", "Escape", 27)


async def card_checks(env, results, t):
    page = env.page
    STATE["value"] = ""
    await env.open(t.split()[0], hash=HASH, ready=".pv-providers")
    await open_provider(env.page)
    for mid in ("nemotron-decision-8b", "old-decision"):
        r = CARD_ROW % mid
        await page.until(f"!!{r}", f"the row of {mid}")
        results[f"{t}: {mid} has the badge and a switch, and is not in the unused group"] = await page.js(f"(() => {{ const r = {r}; return r.textContent.includes('Decision') && !!r.querySelector('input[type=checkbox]') && !r.closest('.pv-notused'); }})()")
    results[f"{t}: a chat model has no such badge"] = await page.js(f"!({CARD_ROW % 'qwen'}).textContent.includes('Decision')")
    results[f"{t}: a decision model with an API of its own stays unused"] = await page.js("[...document.querySelectorAll('.pv-notused .pv-model-id')].map(e => e.textContent).join()") == "jev-1.13"
    await page.shot(f"card-{t.replace(' ', '-')}")
    await model_menu(page, "nemotron-decision-8b")
    await page.until("!!document.querySelector('.md-form')", "the dialog")
    await page.js("document.querySelector('.md-advanced-toggle').click()")
    await page.until("document.querySelector('.md-form').textContent.includes('never chats')", "the sentence of the dialog")
    results[f"{t}: the dialog says it never chats and offers no roles"] = await page.js("!document.querySelector('.md-block[aria-label=\"Roles\"]')")
    await page.key("Escape", "Escape", 27)


async def main():
    results = {}
    async with Env("kagent-decision", SHOTS) as env:
        for w, h in ((1200, 820), (340, 460)):
            await env.size(w, h)
            for theme in ("dark", "light"):
                await field_checks(env, results, f"{theme} {w}x{h}")
                await card_checks(env, results, f"{theme} {w}x{h}")
        errors = list(env.page.errors)
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
