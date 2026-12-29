#!/usr/bin/env python3
"""The pages of Models (ui-settings.md section 29) in headless Chrome against a mocked API: the list of providers and the screen of one
(click, Back, Forward, reload, direct link, unknown id, add, delete), a switch that sends one `PUT` and reads nothing again, and the
page each moved card is on, with the body it saves.

Screenshots go to <tmp>/kagent-settings-models-shots/. Run from the repo root after a build of web/."""
import asyncio, json, sys, tempfile
import picker_web_lib as lib
from picker_web_lib import Env, report, setting_puts
from models_web_lib import open_provider
from settings_models_pages_web import page_checks

SHOTS = tempfile.gettempdir() + "/kagent-settings-models-shots"
HASH = "&view=settings&section=models"
STATE = {"providers": [], "puts": [], "gets": [], "refuse": False}
TEMPLATE = {"id": "acme", "name": "Acme AI", "api": {"type": "openai-chat-completions", "baseUrl": "https://api.acme.example/v1", "headers": {}}, "keyUrl": "", "models": [], "liveModels": [], "voices": []}
PATH = "location.pathname"
ROWS = "[...document.querySelectorAll('.pv-providers .ui-item')]"
NAMES = f"{ROWS}.map(r => r.querySelector('.ui-item-name').textContent)"
GONE = "This provider does not exist any more."
MAIN = "document.querySelector('.settings-detail [data-scroll-root=page]')"


def row(mid, enabled=True):
    cfg = {"enabled": True, "contextWindow": 128000, "maxOutputTokens": 8192, "supportsToolCall": True, "supportsImage": False, "reasoningLevels": [],
           "reasoningPatches": {}, "supportsLive": False, "supportsJsonSchema": False, "liveProtocol": None, "requestPatch": {}, "roles": ["chat"]}
    return {"id": mid, "name": "", "enabled": enabled, "roles": ["chat"], "smart": True, "apiType": None, "effectiveApiType": "openai-chat-completions", "config": {}, "inherited": cfg, "effective": cfg}


def provider(pid, name, models=3, on=2):
    return {"id": pid, "name": name, "templateId": "custom", "enabled": True, "local": False, "tightestLimit": None, "api": {"type": "openai-chat-completions", "baseUrl": "https://x.example/v1", "headers": {}},
            "apiKeyMasked": "sk-...abcd", "hasKey": True, "models": [row(f"{pid}-model-{i:02d}", i < on) for i in range(models)], "modelsFetchedAt": None, "lastError": ""}


def many(n):
    return [provider("gw", "Gateway", 16, 3)] + [provider(f"custom-{i}", f"Provider {i:02d}") for i in range(2, n + 1)]


def route(method, path, body):
    if method == "GET" and path in ("/api/providers", "/api/providers/templates", "/api/models", "/api/routes"):
        STATE["gets"].append(path)
    if path == "/api/providers/templates":
        return 200, {"templates": [TEMPLATE]}
    if path == "/api/providers" and method == "GET":
        return 200, {"providers": STATE["providers"]}
    if path == "/api/providers" and method == "POST":
        STATE["puts"].append(("POST", path, body))
        added = provider("acme", "Acme AI", 0, 0)
        STATE["providers"].append(added)
        return 201, added
    if method == "POST" and path.endswith("/fetch-models"):
        return 200, {}
    if path.startswith("/api/providers/") and path.count("/") == 3 and method in ("PUT", "DELETE"):
        pid = path.rsplit("/", 1)[1]
        p = next((p for p in STATE["providers"] if p["id"] == pid), None)
        if p is None:
            return None
        STATE["puts"].append((method, path, body))
        if method == "DELETE":
            STATE["providers"] = [x for x in STATE["providers"] if x["id"] != pid]
            return 200, {}
        if STATE["refuse"]:
            return 409, {"error": {"code": "conflict", "message": "a role is given to one of its models"}}
        p.update({k: v for k, v in body.items() if k in ("enabled", "name")})
        return 200, p
    return None


lib.ROUTES.append(route)


def fresh(providers):
    STATE.update(providers=providers, puts=[], gets=[], refuse=False)


async def on_list(page):
    await page.until(f"!!document.querySelector('.pv-providers') && {PATH} === '/settings/models'", "the list")


async def on_provider(page, pid):
    await page.until(f"!!document.querySelector('.pv-provider') && {PATH} === '/settings/models/{pid}'", f"the screen of {pid}")


async def navigation_checks(env, results, theme):
    page, t = env.page, theme
    await env.size(1200, 820)
    fresh([provider("gw", "Gateway", 16, 3), provider("custom-2", "Second")])
    await env.open(theme, hash=HASH, ready=".pv-providers")
    results[f"{t}: the list has one row per provider, with its switch and how many models are on"] = (
        await page.js(NAMES) == ["Gateway", "Second"] and await page.js(f"{ROWS}[0].querySelector('.ui-item-info').textContent") == "3 of 16 models on"
        and await page.js(f"{ROWS}.every(r => r.querySelector('input[type=checkbox]') && r.querySelector('.ui-badge').textContent === 'Connected')")
        and await page.js("!document.querySelector('.pv-provider')"))
    await page.shot(f"list-{theme}")
    await open_provider(page, "Gateway")
    await on_provider(page, "gw")
    results[f"{t}: the Back button names the page by its title"] = await page.js("document.querySelector('#nav-back').title") == "Back to Settings: Providers"
    results[f"{t}: the name opens the provider at its own address, with the way back and its name in the title"] = await page.js(
        "document.querySelector('.ui-back').textContent === 'Back to providers' && document.querySelector('h2 input[aria-label=\"Provider name\"]').value === 'Gateway' && !document.querySelector('.pv-providers')")
    results[f"{t}: the cards are Models, Connection, Credentials, Delete, in this order"] = await page.js(
        "[...document.querySelectorAll('.pv-provider > section')].map(c => c.getAttribute('aria-label') || c.querySelector('h3, h4').textContent)") == ["Models", "Connection", "Credentials", "Delete"]
    await page.shot(f"provider-{theme}")
    await page.js("history.back()")
    await on_list(page)
    results[f"{t}: the browser's Back goes to the list"] = True
    await page.js("history.forward()")
    await on_provider(page, "gw")
    results[f"{t}: Forward goes to the provider again"] = True
    await page.send("Page.reload")
    await on_provider(page, "gw")
    results[f"{t}: a reload stays on the provider"] = await page.js("document.querySelector('h2 input').value") == "Gateway"
    await page.js("document.querySelector('.ui-back').click()")
    await on_list(page)
    results[f"{t}: \"Back to providers\" returns to the list"] = True
    await env.open(theme, path="settings/models/custom-2", ready=".pv-provider")
    results[f"{t}: a direct link opens its provider"] = await page.js("document.querySelector('h2 input').value") == "Second"
    await page.js("[...document.querySelectorAll('.settings-menu button, nav button')].find(b => b.textContent.trim() === 'Providers').click()")
    await on_list(page)
    results[f"{t}: Providers in the menu returns to the list"] = True
    await env.open(theme, path="settings/models/nothing", ready=".ui-empty")
    results[f"{t}: an unknown id says the provider does not exist, with the way back"] = await page.js("document.querySelector('.ui-empty-title').textContent") == GONE and await page.js("!!document.querySelector('.ui-back')")
    await page.shot(f"unknown-{theme}")
    await page.js("document.querySelector('.ui-empty button').click()")
    await on_list(page)
    results[f"{t}: and the way back leads to the list"] = await page.js(NAMES) == ["Gateway", "Second"]

    fresh([])
    await env.open(theme, hash=HASH, ready=".ui-empty")
    results[f"{t}: with no provider the page shows an empty state and Add provider"] = await page.js(
        "document.querySelector('.ui-empty-title').textContent === 'No provider' && [...document.querySelectorAll('.ui-section-actions button')].some(b => b.textContent.trim() === 'Add provider')")
    await page.click_text_when(".ui-section-actions", "button", "Add provider", "Add provider")
    await page.until("!!document.querySelector('.pv-cat-item')", "the catalog")
    await page.js("document.querySelector('.pv-cat-item').click()")
    await page.until("!!document.querySelector('.pv-add input[type=password]')", "the key field")
    await page.js("(i => { Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'k-1'); i.dispatchEvent(new Event('input', {bubbles: true})); })(document.querySelector('.pv-add input[type=password]'))")
    await asyncio.sleep(0.2)
    await page.js("document.querySelector('.pv-add button.primary').click()")
    await on_provider(page, "acme")
    results[f"{t}: adding a provider opens it, with the same request as before"] = ("POST", "/api/providers", {"templateId": "acme", "apiKey": "k-1"}) in STATE["puts"]
    await page.click_text_when(".pv-provider", "button", "Delete", "Delete")
    await page.until("!!document.querySelector('.ui-confirm')", "the question")
    await page.click_text_when(".ui-confirm", "button", "Delete", "Delete in the question")
    await page.until(f"{PATH} === '/settings/models' && !!document.querySelector('.ui-empty')", "the list after a delete")
    results[f"{t}: deleting a provider returns to the list"] = ("DELETE", "/api/providers/acme", None) in STATE["puts"] and not await page.js(f"document.body.innerText.includes('{GONE}')")


async def switch_checks(env, results, theme):
    page, t = env.page, theme
    await env.size(1200, 600)
    fresh(many(20))
    await env.open(theme, hash=HASH, ready=".pv-providers")
    await asyncio.sleep(0.5)
    await page.js(f"{MAIN}.scrollTop = {MAIN}.scrollHeight")
    await asyncio.sleep(0.2)
    top = await page.js(f"{MAIN}.scrollTop")
    last = f"{ROWS}.pop().querySelector('input[type=checkbox]')"
    STATE["gets"], STATE["puts"] = [], []
    await page.js(f"{last}.click()")
    await page.until("document.querySelector('.ui-status')?.textContent === 'Disable done'", "the answer in the header")
    await asyncio.sleep(0.3)
    results[f"{t}: a switch sends exactly one PUT with the same body as before"] = STATE["puts"] == [("PUT", "/api/providers/custom-20", {"enabled": False})]
    results[f"{t}: and reads no template, provider, model or route again"] = STATE["gets"] == []
    results[f"{t}: and keeps the scroll"] = top > 0 and await page.js(f"{MAIN}.scrollTop") == top
    results[f"{t}: and changes its own row"] = await page.js(f"!{last}.checked && {ROWS}.pop().querySelector('.ui-badge').textContent === 'Disabled' && {ROWS}[0].querySelector('input[type=checkbox]').checked")
    STATE["refuse"] = True
    await page.js(f"{last}.click()")
    await page.until("document.querySelector('.ui-status')?.textContent.startsWith('Enable failed')", "the refusal in the header")
    results[f"{t}: a refusal puts the switch back and is said in the header, the page stays"] = await page.js(f"!{last}.checked && {ROWS}.length === 20") and await page.js(f"{MAIN}.scrollTop") == top
    STATE["refuse"] = False


async def narrow_checks(env, results, theme):
    page, t = env.page, theme
    await env.size(360, 640)
    fresh([provider("gw", "A provider with a very long name that cannot fit a narrow window at all", 16, 3), provider("custom-2", "Second")])
    STATE["providers"][1]["hasKey"] = False
    gem = {"id": "gw", "name": "g", "local": False, "limits": [], "tightest": {"id": "r", "name": "Requests", "used": 94, "total": 100, "unit": "requests", "resetsAt": None, "source": "provider", "level": "nearlyOut"},
           "today": {"requests": 0, "inputTokens": 0, "outputTokens": 0}, "month": {"requests": 0, "inputTokens": 0, "outputTokens": 0}, "models": [], "knownLimits": [], "checkedAt": None}
    STATE["providers"][0]["tightestLimit"] = gem["tightest"]
    await env.open(theme, hash=HASH, ready=".pv-providers", usage={"providers": [gem]})
    await asyncio.sleep(0.4)
    await page.shot(f"list-360-{theme}")
    results[f"{t} 360 px: nothing leaves a row, and each row is one line"] = await page.js(f"""{ROWS}.every(r => {{ const b = r.getBoundingClientRect();
      return b.height < 60 && b.right <= innerWidth + 1 && [...r.children].every(c => {{ const x = c.getBoundingClientRect(); return !x.width || (x.left >= b.left - 1 && x.right <= b.right + 1); }}); }})""")
    await open_provider(page, "A provider")
    await asyncio.sleep(0.3)
    await page.shot(f"provider-360-{theme}")
    results[f"{t} 360 px: the provider's screen does not scroll sideways"] = await page.js(f"{MAIN}.scrollWidth <= {MAIN}.clientWidth + 1")


async def main():
    results = {}
    async with Env("kagent-settings-models", SHOTS) as env:
        for theme in ("dark", "light"):
            await navigation_checks(env, results, theme)
            await switch_checks(env, results, theme)
            await narrow_checks(env, results, theme)
            await page_checks(env, results, theme)
        # The refusals the checks ask for (a switch, a read of the routes) are the browser's own console lines.
        errors = [e for e in env.page.errors if "status of 409" not in e and "status of 500" not in e]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
