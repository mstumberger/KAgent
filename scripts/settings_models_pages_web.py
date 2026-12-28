"""The pages of the cards that left Providers, called by test-settings-models-web.py: each card is on its new page and nowhere else,
a change saves the same body as before, and a failed read says so with "Try again"."""
import asyncio

import picker_web_lib as lib

STATE = {"routes_fail": False, "routes": [], "puts": []}
MODELS = [lib.model("gw", "Gateway", "gw-model-00"), lib.model("gw", "Gateway", "gw-model-01")]
TITLES = "[...document.querySelectorAll('.ui-section h3')].map(h => h.textContent)"
LABELS = "[...document.querySelectorAll('.ui-section .ui-row-label')].map(e => e.textContent)"
MAIN = "document.querySelector('.settings-detail [data-scroll-root=page]')"
BUDGET = {"budgets": [], "unpriced": {"today": 0, "month": 0}, "day": "2026-12-28", "month": "2026-12"}
ROUTE = {"name": "main", "job": "chat", "ref": "route::main", "entries": [{"model": "gw::gw-model-00", "credential": None, "state": "ready", "why": ""}]}


def route(method, path, body):
    if path == "/api/settings" and method == "PUT":
        # The mock records some keys only; all of them are kept here, and the request goes on as usual.
        STATE["puts"].append(body)
    if path == "/api/routes" and method == "GET":
        if STATE["routes_fail"]:
            return 500, {"error": {"code": "internal", "message": "routes are not readable"}}
        return 200, {"routes": STATE["routes"]}
    if path == "/api/media/budget" and method == "GET":
        return 200, BUDGET
    if path == "/api/media/recipes" and method == "GET":
        return 200, {"recipes": []}
    return None


lib.ROUTES.append(route)


def set_value(selector, value):
    return (f"(i => {{ Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, {value!r}); "
            f"i.dispatchEvent(new Event('input', {{bubbles: true}})); }})(document.querySelector({selector!r}))")


async def saved(before):
    await asyncio.sleep(0.5)
    return STATE["puts"][before:]


async def page_checks(env, results, theme):
    page, t = env.page, theme
    # The stand-in keeps what was saved: each theme writes its own values.
    heat, cap = (0.5, 7) if theme == "dark" else (0.7, 9)

    async def open_(section, ready, w=1200, h=820):
        await env.size(w, h)
        await env.open(theme, hash=f"&view=settings&section={section}", ready=ready, models=MODELS, default="gw::gw-model-00")
        await asyncio.sleep(0.3)

    STATE.update(routes_fail=False, routes=[ROUTE])
    await open_("models", ".pv-providers")
    results[f"{t}: Providers holds no card of the other pages"] = await page.js(TITLES) == []

    await open_("model-settings", ".mc-trigger")
    results[f"{t}: Model settings has the two cards"] = await page.js(TITLES) == ["Text", "Pictures, video and music"]
    results[f"{t}: with the jobs of each, the decision model among the text jobs"] = await page.js(LABELS) == [
        "Default chat model", "Fallback", "Fast", "Vision", "Decision model", "Image model", "Video model", "Music model"]
    await page.shot(f"model-settings-{t}")
    before = len(STATE["puts"])
    await page.js("document.querySelector('.mc-trigger[aria-label=\"Fast\"]').click()")
    await page.until("!!document.querySelector('.mc-model')", "the chooser")
    await page.js("document.querySelector('.mc-model[data-ref=\"gw::gw-model-01\"]').click()")
    results[f"{t}: a pick saves fastModel as before"] = await saved(before) == [{"fastModel": "gw::gw-model-01"}]
    before = len(STATE["puts"])
    await page.js(set_value(".ui-field input[type=number]", str(heat)))
    await asyncio.sleep(0.2)
    await page.click_text_when(".ui-section", "button", "Save temperature", "Save temperature")
    results[f"{t}: the temperature saves the same body"] = await saved(before) == [{"options": {"temperature": heat}}]
    await open_("model-settings", ".mc-trigger", 360, 640)
    await page.shot(f"model-settings-360-{t}")
    results[f"{t} 360 px: nothing of Model settings leaves the page"] = await page.js(f"{MAIN}.scrollWidth <= {MAIN}.clientWidth + 1")
    await page.js("document.querySelector('.ui-link-row a').click()")
    await page.until("document.querySelector('.settings')?.dataset.section === 'voice'", "Voice")
    results[f"{t}: the line about the live voice model leads to Voice"] = await page.js("location.pathname") == "/settings/voice"

    await open_("model-routes", ".rt")
    results[f"{t}: Routes has the card Routes"] = await page.js(TITLES) == ["Routes"] and await page.js("document.querySelectorAll('.rt[data-route=main]').length") == 1
    await page.shot(f"routes-{t}")
    before = len(STATE["puts"])
    await page.click_text_when(".rt-head", "button", "Delete route", "Delete route")
    await page.click_text_when(".ui-confirm", "button", "Delete", "the question")
    results[f"{t}: deleting a route sends the same body"] = await saved(before) == [{"routing": {"routes": {"main": None}}}]
    STATE["routes_fail"] = True
    await open_("model-routes", ".ui-load-error")
    results[f"{t}: a failed read of the routes says why, with Try again, and no card"] = await page.js(
        "document.querySelector('.ui-load-error').textContent.includes('routes are not readable') && !document.querySelector('.rt-new')")
    STATE["routes_fail"] = False
    await page.click_text_when(".ui-load-error", "button", "Try again", "Try again")
    await page.until("!!document.querySelector('.rt-new')", "the card after Try again")
    results[f"{t}: and Try again brings it"] = True

    await open_("model-media", ".mc-budgets")
    results[f"{t}: Media and recipes has both cards"] = await page.js(TITLES) == ["Media", "Recipes"]
    await page.shot(f"media-{t}")
    before = len(STATE["puts"])
    await page.js(set_value("[aria-label=\"Calls per conversation\"]", str(cap)))
    await asyncio.sleep(0.2)
    await page.click_text_when(".mc-budgets", "button", "Save budgets", "Save budgets")
    results[f"{t}: the media budgets save the same body"] = await saved(before) == [{"media": {"budgets": {}, "maxPerConversation": cap}}]
    await open_("model-media", ".mc-budgets", 360, 640)
    await page.shot(f"media-360-{t}")
    results[f"{t} 360 px: nothing of Media and recipes leaves the page"] = await page.js(f"{MAIN}.scrollWidth <= {MAIN}.clientWidth + 1")
