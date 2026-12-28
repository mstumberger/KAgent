#!/usr/bin/env python3
"""Tags of a model (docs/specs/models.md section 14.0, chooser.md section 10) in headless Chrome against a mocked API: a badge per tag in the
chooser's model column and on the row of the provider card, `red-team` and `uncensored` in the warning colour and every other tag neutral, a
tag shown as text, and the chooser's search finding a model by its tag.

The mock and the page driver are picker_web_lib.py (its `ROUTES` hook). Every wait is an `until`. Dark and light at 1200x820 and 340x460;
screenshots go to /tmp/kagent-tags-shots/. Run from the repo root after a build of web/ (KAGENT_DIST=<dir> names a build elsewhere)."""
import asyncio, json, sys, tempfile
import picker_web_lib as lib
from picker_web_lib import Env, report
from models_web_lib import open_provider

SHOTS = tempfile.gettempdir() + "/kagent-tags-shots"
HASH = "&view=settings&section=models"
# The third tag is one the daemon would drop: the page still has to show it as text.
TAGS = {"qwen": [], "abliterated-7b": ["red-team", "uncensored"], "cyber-3b": ["security", "<i>x</i>"]}


def config():
    return {"enabled": True, "contextWindow": 128000, "maxOutputTokens": 8192, "supportsToolCall": True, "supportsImage": False, "reasoningLevels": [], "reasoningPatches": {},
            "supportsLive": False, "supportsJsonSchema": False, "liveProtocol": None, "requestPatch": {}, "roles": ["chat"]}


def row(mid, tags):
    c = config()
    return {"id": mid, "name": "", "enabled": True, "roles": ["chat"], "smart": True, "apiType": None, "effectiveApiType": "openai-chat-completions", "config": {}, "inherited": c, "effective": c, "tags": tags}


PROVIDER = {"id": "gw", "name": "Router", "templateId": "custom", "enabled": True, "local": True, "tightestLimit": None, "api": {"type": "openai-chat-completions", "baseUrl": "http://127.0.0.1:9/v1", "headers": {}},
            "apiKeyMasked": "", "hasKey": False, "models": [row(m, t) for m, t in TAGS.items()], "modelsFetchedAt": None, "lastError": ""}


def route(method, path, body):
    if path == "/api/providers" and method == "GET":
        return 200, {"providers": [PROVIDER]}
    if path == "/api/media/budget" and method == "GET":
        return 200, {"budgets": [], "unpriced": {"today": 0, "month": 0}, "day": "2026-12-28", "month": "2026-12"}
    if path == "/api/media/recipes" and method == "GET":
        return 200, {"recipes": []}
    if path == "/api/telegram" and method == "GET":
        return 200, {"enabled": False, "configured": False, "status": "off", "paired": False, "botUsername": None, "chatId": None, "pendingCode": None, "lastError": None, "pairedAt": None}
    return None


lib.ROUTES.append(route)
# The colour a token gives, as the browser writes it.
TOKEN = "(() => { const p = document.body.appendChild(document.createElement('i')); p.style.color = 'var(%s)'; const c = getComputedStyle(p).color; p.remove(); return c; })()"
# [text, colour] of every badge `sel` finds on the row `row`.
BADGES = "(() => { const r = %s; return r ? [...r.querySelectorAll('%s')].map(e => [e.textContent, getComputedStyle(e).color]) : null; })()"
IN_CHOOSER = "[...document.querySelectorAll('.mc-model')].find(e => e.dataset.ref === 'gw::%s')"
IN_CARD = "[...document.querySelectorAll('.pv-model')].find(r => r.querySelector('.pv-model-id')?.textContent === '%s')"
REFS = "[...document.querySelectorAll('.mc-model')].map(e => e.dataset.ref)"


async def badge_checks(env, results, what, at, sel):
    page = env.page
    warn, dim = await page.js(TOKEN % "--warn"), await page.js(TOKEN % "--dim")
    found = {m: await page.js(BADGES % (at % m, sel)) for m in TAGS}
    # The card's row has a badge of its own for the context window; the chooser's tag badges have none beside them.
    own = ["128k"] if sel == ".ui-badge" else []
    tags = {m: [b for b in found[m] if b[0] in TAGS[m]] for m in TAGS}
    results[f"{what}: one badge per tag, in the list's order, and none on a model without"] = [[b[0] for b in tags[m]] for m in TAGS] == list(TAGS.values()) and [b[0] for b in found["qwen"]] == own
    results[f"{what}: red-team and uncensored are in the warning colour"] = warn != dim and [b[1] for b in tags["abliterated-7b"]] == [warn, warn]
    results[f"{what}: other tags are neutral"] = [b[1] for b in tags["cyber-3b"]] == [dim, dim]
    results[f"{what}: a tag is text, never markup"] = await page.js(f"!({at % 'cyber-3b'}).querySelector('i')")


async def chooser_checks(env, results, t):
    page = env.page
    models = [dict(lib.model("gw", "Router", m, free=False), tags=tags) for m, tags in TAGS.items()]
    await env.open(t.split()[0], ready=".mm-trigger", models=models, default="gw::qwen", session={"model": None})
    await page.js("document.querySelector('.mm-trigger').click()")
    await page.until("!!document.querySelector('.mc')", "the chooser")
    await page.until(f"{REFS}.length === 3", "the three models")
    await badge_checks(env, results, f"{t}, chooser", IN_CHOOSER, ".mc-tags .mc-tag")
    results[f"{t}: the tooltip holds every tag"] = await page.js(f"({IN_CHOOSER % 'abliterated-7b'}).querySelector('.mc-tags').title") == "red-team, uncensored"
    results[f"{t}: the model's name stays on a row with tags"] = await page.js(f"({IN_CHOOSER % 'abliterated-7b'}).querySelector('.mc-mname').getBoundingClientRect().width > 40")
    results[f"{t}: every tag is seen whole"] = await page.js("[...document.querySelectorAll('.mc-tags')].every(e => e.scrollWidth <= e.clientWidth + 1)")
    await page.shot(f"chooser-{t.replace(' ', '-')}")
    await page.js("document.querySelector('.mc-search input').focus()")
    await page.send("Input.insertText", text="uncensored")
    await page.until(f"{REFS}.length === 1", "the search by a tag")
    results[f"{t}: the search finds a model by its tag"] = await page.js(REFS) == ["gw::abliterated-7b"]


async def card_checks(env, results, t):
    page = env.page
    await env.open(t.split()[0], hash=HASH, ready=".pv-providers")
    await open_provider(page)
    await page.until(f"!!({IN_CARD % 'cyber-3b'})", "the rows of the card")
    await badge_checks(env, results, f"{t}, card", IN_CARD, ".ui-badge")
    await page.shot(f"card-{t.replace(' ', '-')}")


async def main():
    results = {}
    async with Env("kagent-tags", SHOTS) as env:
        for w, h in ((1200, 820), (340, 460)):
            await env.size(w, h)
            for theme in ("dark", "light"):
                await chooser_checks(env, results, f"{theme} {w}x{h}")
                await card_checks(env, results, f"{theme} {w}x{h}")
        errors = list(env.page.errors)
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
