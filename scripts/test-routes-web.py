#!/usr/bin/env python3
"""routes.md section 9: routes in the chooser and on the Models page, and the credentials dialog, in headless Chrome against a mocked API.

The mock and the page driver are picker_web_lib.py (`routes`, `route_states`, `credentials` of `reset`). Checks: the chooser's first group "Routes"
(the composer, the Defaults card; a vision route only for the vision job), a pick saves `route::<name>`, the Routes card (entries in order, the
state of each with its reason, move, remove, a key by name, add a model, delete, a new route and its name check), the credentials block and its
dialog (the rule in one sentence, a key sent once and never shown again, a refusal that says why, a credential a route names cannot be removed),
and a known limit that is changed and left is saved in place. Dark and light, 1200x820 and 340x460. Screenshots go to
/tmp/kagent-v003-routes-shots/. Run from the repo root after a build of web/ (KAGENT_DIST=<dir> names a build elsewhere)."""
import tempfile
import asyncio, json, sys, urllib.request
from picker_web_lib import Env, PORT, calls, dd_set, model, report, setting_puts

SHOTS = tempfile.gettempdir() + "/kagent-v003-routes-shots"
HASH_MODELS = "&view=settings&section=models"
G, A = "gemini::models/gemini-3.8-flash", "anthropic::claude-haiku-4-5"
M = [model("anthropic", "Anthropic", "claude-opus-4-6", ["low", "medium", "high"], True), model("anthropic", "Anthropic", "claude-haiku-4-5"), model("gemini", "Google Gemini", "models/gemini-3.8-flash", [], True)]
ROUTES = {
    "main": {"job": "chat", "entries": [{"model": G, "credential": "work"}, {"model": G}, {"model": A}]},
    "eyes": {"job": "vision", "entries": [{"model": G}]},
}
STATES = {
    f"{G}|work": {"state": "out", "why": "is out of Requests per day until 09:00", "until": "2099-01-01T09:00:00Z"},
    f"{A}|": {"state": "cooling", "why": "failed a moment ago and is left out until 08:01"},
}


def cfg(**more):
    """A fresh mock configuration for each page (the mock changes the routes and the credentials it is given)."""
    c = dict(models=M, default=G, routes=ROUTES, route_states=STATES, credentials={"gemini": [{"name": "work", "hasKey": True}]}, session={"model": None})
    return json.loads(json.dumps(dict(c, models=[])) ) | {"models": M} | more
KEY = "sk-test-credential-KEY-123456"
ENTRIES = "[...document.querySelectorAll('.rt[data-route=main] .rt-entry')].map(e => e.querySelector('.rt-label').textContent)"
PROVIDERS = "[...document.querySelectorAll('.mc-provider')].map(r => r.querySelector('.mc-pname').textContent)"
ROWS = "[...document.querySelectorAll('.mc-model')].map(r => r.querySelector('.mc-mname').childNodes[0].textContent.trim())"


def routing_puts():
    return [json.loads(p) for p in setting_puts() if '"routing"' in p]


async def chooser_checks(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h}"
    await env.open(theme, ready=".mm-trigger", **cfg())
    await page.js("document.querySelector('.mm-trigger').click()")
    await page.until("!!document.querySelector('.mc')", "the chooser")
    results[f"{t}: the composer's chooser has Routes as its first group, above the providers"] = await page.js(PROVIDERS) == ["Routes", "Anthropic", "Google Gemini"]
    await page.js("document.querySelector('.mc-provider[data-provider=__routes]').click()")
    await asyncio.sleep(0.2)
    results[f"{t}: only routes of the chat job are offered to a conversation (not the vision route)"] = await page.js(ROWS) == ["main"]
    results[f"{t}: a route row names its models in order"] = await page.js("document.querySelector('.mc-route').textContent") == "gemini-3.8-flash (Google Gemini, work) > gemini-3.8-flash (Google Gemini) > claude-haiku-4-5 (Anthropic)"
    results[f"{t}: a route has no ring and no context size"] = await page.js("!document.querySelector('.mc-provider[data-provider=__routes] .ur') && !document.querySelector('.mc-model .mc-ctx')")
    await page.shot(f"chooser-routes-{theme}-{w}x{h}")
    await page.js("document.querySelector('.mc-model').click()")
    await asyncio.sleep(0.4)
    results[f"{t}: picking a route sets the conversation's model to route::main"] = any(c == 'PUT /api/sessions/s1/model {"model": "route::main"}' for c in calls())
    await env.open(theme, ready=".ui-section-head", hash=HASH_MODELS, **cfg())
    await page.until("!!document.querySelector('.mc-trigger[aria-label=\"Vision\"]')", "Defaults")
    await page.js("document.querySelector('.mc-trigger[aria-label=\"Vision\"]').click()")
    await page.until("!!document.querySelector('.mc-pop .mc')", "the Vision chooser")
    await page.js("document.querySelector('.mc-provider[data-provider=__routes]').click()")
    await asyncio.sleep(0.2)
    results[f"{t}: Defaults: the vision job offers only vision routes"] = await page.js(ROWS) == ["eyes"]
    await page.js("document.querySelector('.mc-model').click()")
    await asyncio.sleep(0.4)
    results[f"{t}: Defaults: a pick saves visionModel as route::eyes"] = any('"visionModel": "route::eyes"' in p for p in setting_puts())
    await page.js("document.querySelector('.mc-trigger[aria-label=\"Fast\"]').click()")
    await page.until("!!document.querySelector('.mc-pop .mc')", "the Fast chooser")
    await page.js("document.querySelector('.mc-provider[data-provider=__routes]').click()")
    await asyncio.sleep(0.2)
    results[f"{t}: Defaults: the other jobs offer chat routes"] = await page.js(ROWS) == ["main"]


async def card_checks(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h}"
    await env.open(theme, ready=".ui-section-head", hash=HASH_MODELS, **cfg())
    await page.until("document.querySelectorAll('.rt').length === 2", "the routes")
    results[f"{t}: the Routes card has a block for each route, with its job"] = await page.js("[...document.querySelectorAll('.rt')].map(r => r.dataset.route + ':' + r.querySelector('.ui-badge, [class*=badge]').textContent).join()") == "main:chat,eyes:vision"
    results[f"{t}: the entries are in their order, each with the provider and the key it names"] = await page.js(ENTRIES) == ["gemini-3.8-flash (Gemini, work)", "gemini-3.8-flash (Gemini)", "claude-haiku-4-5 (Anthropic)"]
    results[f"{t}: each entry says what it is now: out, ready, cooling"] = await page.js("[...document.querySelectorAll('.rt[data-route=main] .rt-entry')].map(e => e.dataset.state).join()") == "out,ready,cooling"
    results[f"{t}: and why, in the daemon's words"] = await page.js("[...document.querySelectorAll('.rt[data-route=main] .rt-why')].map(e => e.textContent).join('|')") == "is out of Requests per day until 09:00|failed a moment ago and is left out until 08:01"
    results[f"{t}: the rule is said where routes are made"] = await page.js("document.body.innerText.includes('KAgent does not create accounts or rotate identities to multiply a free quota')")
    await page.shot(f"routes-card-{theme}-{w}x{h}")
    # Move down, remove, key, add: each is one PUT of the whole route.
    await page.js("document.querySelector('[aria-label=\"Move entry 1 down\"]').click()")
    await page.until("document.querySelector('.rt[data-route=main] .rt-entry .rt-label').textContent === 'gemini-3.8-flash (Gemini)'", "the move")
    last = routing_puts()[-1]["routing"]["routes"]["main"]
    results[f"{t}: moving an entry down saves the route in the new order"] = last == {"job": "chat", "entries": [{"model": G}, {"model": G, "credential": "work"}, {"model": A}]}
    await page.js("document.querySelector('[aria-label=\"Remove entry 3\"]').click()")
    await page.until("document.querySelectorAll('.rt[data-route=main] .rt-entry').length === 2", "the removal")
    results[f"{t}: removing an entry saves the route without it"] = routing_puts()[-1]["routing"]["routes"]["main"]["entries"] == [{"model": G}, {"model": G, "credential": "work"}]
    results[f"{t}: only a provider that holds keys offers a key by name"] = await page.js("document.querySelectorAll('.rt[data-route=main] [aria-label^=\"Key of entry\"]').length") == 2
    await dd_set(page, ".rt[data-route=main] [aria-label=\"Key of entry 1\"]", "work")
    await page.until("document.querySelector('.rt[data-route=main] .rt-label').textContent.includes('work')", "the key by name")
    results[f"{t}: choosing a key for an entry saves its credential's name"] = routing_puts()[-1]["routing"]["routes"]["main"]["entries"][0] == {"model": G, "credential": "work"}
    await page.js("document.querySelector('.rt[data-route=main] .mc-trigger').click()")
    await page.until("!!document.querySelector('.mc-pop .mc')", "the add chooser")
    await page.js("document.querySelector('.mc-provider[data-provider=anthropic]').click()")
    await page.js("[...document.querySelectorAll('.mc-model')].find(x => x.textContent.includes('opus')).click()")
    await page.until("document.querySelectorAll('.rt[data-route=main] .rt-entry').length === 3", "the added entry")
    results[f"{t}: adding a model through the chooser appends it"] = routing_puts()[-1]["routing"]["routes"]["main"]["entries"][-1] == {"model": "anthropic::claude-opus-4-6"}
    # A new route: the name is checked, the first model is needed.
    await page.js("(() => { const i = document.querySelector('[aria-label=\"Route name\"]'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'main'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await asyncio.sleep(0.2)
    results[f"{t}: a name that is taken is refused with why"] = await page.js("document.querySelector('.rt-new').textContent.includes('A route has that name')") and await page.js("document.querySelector('.rt-new button[type=submit]').disabled")
    await page.js("(() => { const i = document.querySelector('[aria-label=\"Route name\"]'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'night'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await page.js("document.querySelector('.rt-new .mc-trigger').click()")
    await page.until("!!document.querySelector('.mc-pop .mc')", "the first-model chooser")
    await page.js("document.querySelector('.mc-provider[data-provider=anthropic]').click()")
    await page.js("[...document.querySelectorAll('.mc-model')].find(x => x.textContent.includes('haiku')).click()")
    await asyncio.sleep(0.2)
    await page.js("document.querySelector('.rt-new button[type=submit]').click()")
    await page.until("document.querySelectorAll('.rt').length === 3", "the new route")
    results[f"{t}: a new route is made with a name, a job and a first model"] = routing_puts()[-1] == {"routing": {"routes": {"night": {"job": "chat", "entries": [{"model": A}]}}}}
    await page.js("document.querySelector('.rt[data-route=night] button.danger').click()")
    await page.until("!!document.querySelector('.ui-confirm-backdrop')", "the question")
    await page.js("[...document.querySelectorAll('.ui-confirm-backdrop button')].find(b => b.textContent === 'Delete').click()")
    await page.until("document.querySelectorAll('.rt').length === 2", "the route is gone")
    results[f"{t}: deleting a route sends null for it after a question"] = routing_puts()[-1] == {"routing": {"routes": {"night": None}}}
    await page.shot(f"routes-card-after-{theme}-{w}x{h}")


async def credential_checks(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h}"
    await env.open(theme, ready=".ui-section-head", hash=HASH_MODELS, **cfg())
    await page.until("document.querySelectorAll('.pv-nav-item').length >= 2", "providers")
    await page.js("[...document.querySelectorAll('.pv-nav-main')].find(b => b.textContent.includes('Gemini')).click()")
    await page.until("!!document.querySelector('.cr')", "the Credentials block")
    results[f"{t}: the provider card lists its credentials by name, with no key"] = await page.js("(() => { const r = document.querySelector('.cr-row[data-credential=work]'); return !!r && r.textContent.includes('key stored') && !r.textContent.includes('sk-'); })()")
    await page.js("[...document.querySelectorAll('.cr button')].find(b => b.textContent === 'Add credential').click()")
    await page.until("!!document.querySelector('.ui-dialog')", "the dialog")
    results[f"{t}: the dialog says the rule in one sentence"] = await page.js("document.querySelector('.ui-dialog [data-rule]').textContent") == "Add a key that is yours to use (a work key and a personal key, for example); KAgent does not create accounts or rotate identities to multiply a free quota."
    results[f"{t}: the key field is a password field"] = await page.js("document.querySelector('[aria-label=\"Credential key\"]').type") == "password"
    await page.shot(f"credential-dialog-{theme}-{w}x{h}")
    set_val = "(label, v) => { const i = document.querySelector(`[aria-label=\"${label}\"]`); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, v); i.dispatchEvent(new Event('input', {bubbles: true})); }"
    await page.js(f"({set_val})('Credential name', 'work')")
    await page.js(f"({set_val})('Credential key', {json.dumps(KEY)})")
    await asyncio.sleep(0.2)
    results[f"{t}: a name the provider holds is refused with why, and Add is off"] = await page.js("document.querySelector('.ui-dialog').textContent.includes('has a credential with that name')") and await page.js("[...document.querySelectorAll('.ui-dialog-foot button')].find(b => b.textContent === 'Add credential').disabled")
    await page.js(f"({set_val})('Credential name', 'personal')")
    await asyncio.sleep(0.2)
    await page.js("[...document.querySelectorAll('.ui-dialog-foot button')].find(b => b.textContent === 'Add credential').click()")
    await page.until("!document.querySelector('.ui-dialog') && !!document.querySelector('.cr-row[data-credential=personal]')", "the credential is added")
    results[f"{t}: Add sends the name and the key once and lists the name"] = calls().count("POST /api/providers/gemini/credentials <name personal>") == 1
    seen = json.loads(urllib.request.urlopen(f"http://127.0.0.1:{PORT}/__seenkeys").read())["keys"]
    results[f"{t}: the key was sent once and is nowhere on the page afterwards"] = seen == [KEY] and await page.js(f"!document.documentElement.innerHTML.includes({json.dumps(KEY)}) && ![...document.querySelectorAll('input')].some(i => i.value.includes('KEY-123'))")
    # In use: refused with the routes that name it; free: removed after a question.
    await page.js("document.querySelector('[aria-label=\"Remove credential work\"]').click()")
    await page.until("!!document.querySelector('.ui-confirm-backdrop')", "the question")
    await page.js("[...document.querySelectorAll('.ui-confirm-backdrop button')].find(b => b.textContent === 'Remove').click()")
    await page.until("!!document.querySelector('.cr .ui-inline-bad')", "the refusal")
    results[f"{t}: a credential a route names cannot be removed, and the refusal says which routes"] = await page.js("document.querySelector('.cr .ui-inline-bad').textContent.includes('used by the routes main')") and await page.js("!!document.querySelector('.cr-row[data-credential=work]')")
    await page.js("document.querySelector('[aria-label=\"Remove credential personal\"]').click()")
    await page.until("!!document.querySelector('.ui-confirm-backdrop')", "the question")
    await page.js("[...document.querySelectorAll('.ui-confirm-backdrop button')].find(b => b.textContent === 'Remove').click()")
    await page.until("!document.querySelector('.cr-row[data-credential=personal]')", "the credential is gone")
    results[f"{t}: a free credential is removed"] = "DELETE /api/providers/gemini/credentials/personal" in calls()
    await page.shot(f"credentials-{theme}-{w}x{h}")
    # A refusal of the daemon is shown in the dialog, which stays open.
    await env.open(theme, ready=".ui-section-head", hash=HASH_MODELS, **cfg(credential_refusal="the key is empty"))
    await page.until("document.querySelectorAll('.pv-nav-item').length >= 2", "providers")
    await page.js("[...document.querySelectorAll('.pv-nav-main')].find(b => b.textContent.includes('Gemini')).click()")
    await page.until("!!document.querySelector('.cr')", "the Credentials block")
    await page.js("[...document.querySelectorAll('.cr button')].find(b => b.textContent === 'Add credential').click()")
    await page.until("!!document.querySelector('.ui-dialog')", "the dialog")
    await page.js(f"({set_val})('Credential name', 'x1')")
    await page.js(f"({set_val})('Credential key', 'k')")
    await page.js("[...document.querySelectorAll('.ui-dialog-foot button')].find(b => b.textContent === 'Add credential').click()")
    await page.until("!!document.querySelector('.ui-dialog .ui-inline-bad')", "the refusal in the dialog")
    results[f"{t}: a refusal of the daemon is said in the dialog, which stays open"] = await page.js("document.querySelector('.ui-dialog .ui-inline-bad').textContent") == "the key is empty"


async def known_checks(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h}"
    gem = {"id": "gemini", "name": "Google Gemini", "local": False, "limits": [], "tightest": None, "today": {"requests": 1, "inputTokens": 1, "outputTokens": 1}, "month": {"requests": 1, "inputTokens": 1, "outputTokens": 1},
           "models": [], "knownLimits": [{"window": "day", "unit": "requests", "total": 1500}], "checkedAt": None}
    await env.open(theme, ready=".ui-section-head", hash=HASH_MODELS, usage={"providers": [gem]}, **cfg())
    await page.until("document.querySelectorAll('.pv-nav-item').length >= 2", "providers")
    await page.js("[...document.querySelectorAll('.pv-nav-main')].find(b => b.textContent.includes('Gemini')).click()")
    await page.until("!!document.querySelector('.ub-known-row')", "the known limit")
    before = len([p for p in setting_puts() if '"usage"' in p])
    await page.js("""(() => { const el = document.querySelector('.ub-known-row [aria-label=Total]'); el.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(el, '1000'); el.dispatchEvent(new Event('input', {bubbles: true})); el.blur(); })()""")
    await asyncio.sleep(0.5)
    puts = [p for p in setting_puts() if '"usage"' in p]
    results[f"{t}: a known limit's total that is changed and left is saved in place, with no Save click"] = len(puts) == before + 1 and json.loads(puts[-1]) == {"usage": {"knownLimits": {"gemini": [{"window": "day", "unit": "requests", "total": 1000}]}}}


async def main():
    results = {}
    async with Env("kagent-routes", SHOTS) as env:
        for w, h in ((1200, 820), (340, 460)):
            await env.size(w, h)
            for theme in ("dark", "light"):
                await chooser_checks(env, results, theme, w, h)
                await card_checks(env, results, theme, w, h)
                if w == 1200:
                    await credential_checks(env, results, theme, w, h)
                    await known_checks(env, results, theme, w, h)
        # The refusals the checks ask for (a name that is held, a key that is empty) are the browser's own console lines.
        errors = [e for e in env.page.errors if "status of 409" not in e and "status of 400" not in e]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
