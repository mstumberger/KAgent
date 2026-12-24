#!/usr/bin/env python3
"""X1 to X4 and X6 (docs/specs/media.md) in headless Chrome against a mocked API: the capabilities switches of the model dialog, the chooser's
"Makes images" chip and the image job of the Defaults card, an image card with its full view, an audio card with its player, Save and
Send to Telegram, the approval card that names the provider, the model and the estimate, and the audio file of the composer; and (X6) the price in
the model dialog, the Media card (budgets with bars per currency, speech prices) and the Recipes card with its dialog and "Save as recipe".

The mock and the page driver are picker_web_lib.py; this suite adds the providers, the models, the artifacts and Telegram to it (its `ROUTES`
hook). Every wait is an `until`. Dark and light at 1200x820 and 340x460; screenshots go to /tmp/kagent-media-shots/. Run from the repo root
after a build of web/ (KAGENT_DIST=<dir> names a build elsewhere)."""
import tempfile
import asyncio, json, os, sys
import picker_web_lib as lib
from picker_web_lib import Env, report, setting_puts
from media_web_lib import APPROVAL, CFG, CHIP, HASH, ICON, ROW, SHOTS, STATE, button, fresh, route, type_in
from media_price_web import composer_checks, price_checks
from media_recipes_web import recipes_checks, save_as_recipe_checks


lib.ROUTES.append(route)




async def dialog_checks(env, results, theme):
    page = env.page
    t = f"{theme} dialog"
    fresh()
    await env.open(theme, hash=HASH, ready=".pv-search", **CFG)
    await page.until("!![...document.querySelectorAll('button')].find(b => b.getAttribute('aria-label') === 'Edit flux')", "the row of flux")
    await page.js("[...document.querySelectorAll('button')].find(b => b.getAttribute('aria-label') === 'Edit flux').click()")
    await page.until("!!document.querySelector('.md-form')", "the dialog")
    group = lambda name: f"document.querySelector('.md-caps [role=group][aria-label={json.dumps(name)}]')"
    names = lambda name: f"[...{group(name)}.querySelectorAll('[role=switch], input[type=checkbox]')].map(i => i.closest('label, .md-toggle').textContent.trim())"
    results[f"{t}: Accepts and Makes each have a switch per kind (text, image, audio, video)"] = await page.js(names("Accepts")) == ["text", "image", "audio", "video"] and await page.js(names("Makes")) == ["text", "image", "audio", "video"]
    state = lambda name: f"[...{group(name)}.querySelectorAll('input[type=checkbox], [role=switch]')].map(i => i.checked ?? i.getAttribute('aria-checked') === 'true')"
    results[f"{t}: a model of the provider's list shows what the list says: text in, image out"] = await page.js(state("Accepts")) == [True, False, False, False] and await page.js(state("Makes")) == [False, True, False, False]
    results[f"{t}: and says where it comes from"] = await page.js("[...document.querySelectorAll('.md-caps .md-tag')].map(x => x.textContent)") == ["from the provider's list", "from the provider's list"]
    await page.shot(f"dialog-{theme}")
    # Switch audio on in Makes: the save carries the capabilities and not the roles (a role sent would pin the model's jobs).
    await page.js(f"{group('Makes')}.querySelectorAll('input[type=checkbox], [role=switch]')[2].click()")
    await page.click_when("button.primary[type=submit]", "button.primary[type=submit]")
    await page.until("document.querySelector('.md-form') === null", "the dialog closed by Save")
    m = STATE["puts"][-1]["models"][0]
    results[f"{t}: Save sends the changed outputs as the owner's capabilities"] = m.get("capabilities") == {"output": ["image", "audio"]}
    results[f"{t}: and no roles, which would pin the model's jobs"] = "roles" not in m
    # A chat model made to make images.
    await page.js("[...document.querySelectorAll('button')].find(b => b.getAttribute('aria-label') === 'Edit sd-local').click()")
    await page.until("!!document.querySelector('.md-form')", "the dialog of sd-local")
    results[f"{t}: a model that says nothing is text to text, and no tag says it comes from a list"] = await page.js(state("Makes")) == [True, False, False, False] and await page.js("document.querySelectorAll('.md-caps .md-tag').length") == 0
    await page.js(f"{group('Makes')}.querySelectorAll('input[type=checkbox], [role=switch]')[1].click()")
    await page.click_when("button.primary[type=submit]", "button.primary[type=submit]")
    await page.until("document.querySelector('.md-form') === null", "the dialog of sd-local closed")
    results[f"{t}: images switched on is saved against what the id says (text and image out)"] = STATE["puts"][-1]["models"][0].get("capabilities") == {"output": ["text", "image"]}
    # Nothing changed: nothing about capabilities or roles is sent.
    await page.js("[...document.querySelectorAll('button')].find(b => b.getAttribute('aria-label') === 'Edit llama').click()")
    await page.until("!!document.querySelector('.md-form')", "the dialog of llama")
    await page.click_when("button.primary[type=submit]", "button.primary[type=submit]")
    await page.until("document.querySelector('.md-form') === null", "the dialog of llama closed")
    m = STATE["puts"][-1]["models"][0]
    results[f"{t}: a save with no change sends neither capabilities nor roles"] = "capabilities" not in m and "roles" not in m


async def defaults_checks(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h} defaults"
    fresh()
    await env.open(theme, hash=HASH, ready=".ui-section-head", **dict(CFG, image=""))
    await page.until("!!document.querySelector('.mc-trigger[aria-label=\"Image model\"]')", "the Image model field")
    results[f"{t}: the Defaults card has an Image model field with a chooser"] = True
    await page.click_when(".mc-trigger[aria-label=\"Image model\"]", ".mc-trigger[aria-label=\"Image model\"]")
    await page.until("!!document.querySelector('.mc-pop .mc')", "the Image model chooser")
    results[f"{t}: it offers the models that make images, and only those"] = await page.js("document.querySelector('.mc-provider[data-provider=pictures]').click() || true") and await page.js(ROW) == ["pictures::flux"]
    results[f"{t}: the chooser of the image job has the chip Makes images"] = "makes-images" in await page.js(CHIP)
    await page.shot(f"image-chooser-{theme}-{w}x{h}")
    await page.click_when(".mc-chip[data-chip=makes-images]", ".mc-chip[data-chip=makes-images]")
    results[f"{t}: the chip keeps the models that make images"] = await page.js(ROW) == ["pictures::flux"]
    await page.js("[...document.querySelectorAll('.mc-model')][0].click()")
    await asyncio.sleep(0.4)
    results[f"{t}: a pick saves imageModel"] = any('"imageModel": "pictures::flux"' in p for p in setting_puts())
    await page.click_when(".mc-trigger[aria-label=\"Fast\"]", ".mc-trigger[aria-label=\"Fast\"]")
    await page.until("!!document.querySelector('.mc-pop .mc')", "the Fast chooser")
    results[f"{t}: the chooser of a chat job has no such chip (no model of it makes images)"] = "makes-images" not in await page.js(CHIP) and len(await page.js(CHIP)) == 5
    await page.key("Escape", "Escape", 27)


async def cards_checks(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h} cards"
    fresh()
    await env.open(theme, ready=".bubble", **CFG, approvals=[APPROVAL])
    await page.until("document.querySelectorAll('.artifact').length === 3", "three artifact cards")
    await page.until("document.querySelectorAll('.artifact-image img').length === 2 && [...document.querySelectorAll('.artifact-image img')].every(i => i.naturalWidth > 0)", "the pictures loaded")
    results[f"{t}: a tool result with markers has a card per artifact under its call (two images, one audio)"] = await page.js("document.querySelectorAll('.tool-with-artifacts .artifact').length") == 3
    box = await page.js("(() => { const b = document.querySelector('.artifact-image').getBoundingClientRect(); return [Math.round(b.width), Math.round(b.height)]; })()")
    results[f"{t}: an image has a box of the size the marker says (640x400: at most 320 wide, the ratio 1.6)"] = 0 < box[0] <= 320 and abs(box[0] / box[1] - 1.6) < 0.05
    await page.click_when(".tool-card .tool-head", ".tool-card .tool-head")
    await page.until("!!document.querySelector('.tool-body')", "the output of the tool call")
    results[f"{t}: the marker lines are not shown as text of the output"] = await page.js("!document.querySelector('.tool-body').textContent.includes('::artifact')") and await page.js("document.querySelector('.tool-body').textContent.startsWith('made 2 images, shown to the owner.')")
    results[f"{t}: a card says what made it and the prompt"] = await page.js("document.querySelector('.artifact .artifact-made').textContent") == "Made by flux / pictures - a red fox at dusk"
    await page.shot(f"cards-{theme}-{w}x{h}")
    # --- the full view
    await page.click_when(".artifact-image", ".artifact-image")
    full = await page.js("(() => { const d = document.querySelector('.lightbox'); if (!d) return null; const i = d.querySelector('img').getBoundingClientRect(); return {role: d.getAttribute('role'), modal: d.getAttribute('aria-modal'), inView: i.right <= innerWidth && i.bottom <= innerHeight, w: Math.round(i.width)}; })()")
    results[f"{t}: a click on the image opens the full view in a dialog that fits the window"] = bool(full) and full["role"] == "dialog" and full["modal"] == "true" and full["inView"] and full["w"] > 100
    await page.shot(f"full-{theme}-{w}x{h}")
    await page.key("Escape", "Escape", 27)
    results[f"{t}: Escape closes the full view"] = await page.js("!document.querySelector('.lightbox')")
    # --- audio
    audio = await page.js("(() => { const a = document.querySelector('.artifact-audio audio'); const b = document.querySelector('.artifact-audio').getBoundingClientRect(); return a ? {controls: a.controls, src: a.src.startsWith('blob:'), h: Math.round(b.height)} : null; })()")
    results[f"{t}: audio has a player with controls and a box of a fixed height"] = bool(audio) and audio["controls"] and audio["src"] and audio["h"] == 40
    results[f"{t}: and says the voice that made it"] = "Made by kokoro / local" in await page.js("document.querySelector('.artifact-audio').parentElement.querySelector('.artifact-made').textContent")
    # --- Save and Send
    save = await page.js("(() => { const a = document.querySelector('.artifact a.artifact-btn'); return {name: a.getAttribute('download'), blob: a.href.startsWith('blob:')}; })()")
    results[f"{t}: Save is a download link of the file with a name from the model and the id"] = save == {"name": "flux-img1.png", "blob": True}
    results[f"{t}: Send to Telegram is on the card when Telegram is paired, and nothing was sent by itself"] = await page.js("[...document.querySelectorAll('.artifact .artifact-btn')].some(b => b.textContent.includes('Send to Telegram'))") and STATE["telegram"] == []
    await page.js("[...document.querySelectorAll('.artifact .artifact-btn')].find(b => b.textContent.includes('Send to Telegram')).click()")
    await asyncio.sleep(0.5)
    results[f"{t}: only the click sends it, and only that artifact"] = STATE["telegram"] == ["img1"]
    # --- the approval card names the provider and the model
    approval = await page.js("(() => { const c = document.querySelector('.approval-card'); return c ? {title: c.querySelector('.approval-title').textContent, preview: c.querySelector('.approval-preview')?.textContent || ''} : null; })()")
    results[f"{t}: the approval card names the provider, the model, the estimate and the prompt"] = bool(approval) and "flux (Pictures)" in approval["title"] and "estimated 0.08 USD" in approval["title"] and "Provider: Pictures (pictures)" in approval["preview"] and "Budget left: 1.92 USD today" in approval["preview"] and "a lighthouse at dusk" in approval["preview"]
    results[f"{t}: and offers This session (for this conversation)"] = await page.js("[...document.querySelectorAll('.approval-card button')].some(b => b.textContent === 'This session')")
    await page.shot(f"approval-{theme}-{w}x{h}")
    results[f"{t}: nothing overflows sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth + 1")


async def media_checks(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h} media"
    fresh()
    lib.daemon("PUT", "/api/settings", {"voice": {"ttsProvider": "openai", "sttProvider": "openai"}})
    await env.open(theme, hash=HASH, ready=".mc-bars", **CFG)
    await page.until("document.querySelectorAll('.mc-budget-bar').length === 3", "the bars")
    results[f"{t}: a bar per window of each budget (USD day and month, EUR month) and none for a currency with no budget"] = await page.js("[...document.querySelectorAll('.mc-budget-bar')].map(b => b.dataset.currency + ':' + b.dataset.window)") == ["USD:today", "USD:this month", "EUR:this month"]
    bar = "document.querySelector('.mc-budget-bar[data-currency=USD][data-window=today]')"
    results[f"{t}: a bar says spent of limit, what is left and the share"] = await page.js(f"{bar}.querySelector('.mb-amount').textContent") == "0.08 of 2.00 USD" and await page.js(f"{bar}.querySelector('.mb-left').textContent") == "1.92 left" and await page.js(f"{bar}.querySelector('[role=progressbar]').getAttribute('aria-valuenow')") == "4"
    results[f"{t}: the part that is an estimate is marked"] = "0.08 USD of it is an estimate" in await page.js(f"{bar}.textContent")
    results[f"{t}: a second currency is its own bar, and one past its limit is marked over"] = await page.js("document.querySelector('.mc-budget-bar.over')?.dataset.currency") == "EUR"
    results[f"{t}: a currency with spend and no budget is said, not drawn"] = "0.10 GBP spent today and 0.10 this month, with no budget in GBP" in await page.js("document.querySelector('.mc-nobudget').textContent")
    results[f"{t}: the calls with an unknown price are counted"] = "1 call today and 2 this month ran with a price nobody knew" in await page.js("document.querySelector('.mc-unpriced').textContent")
    await page.js("document.querySelector('.mc-budgets').scrollIntoView()")
    await page.shot(f"media-{theme}-{w}x{h}")
    # Budgets: add a currency, set the limits, Save.
    results[f"{t}: Save budgets is off until something changes"] = await page.js("document.querySelector('.mc-budgets button.primary').disabled")
    await page.js(f"{button('Add a currency', 'document.querySelector(\".mc-budgets\")')}.click()")
    await page.until("!!document.querySelector('.mc-budget-row')", "a budget row")
    await type_in(page, "input[aria-label='Currency 1']", "USD")
    await type_in(page, "input[aria-label='Day limit USD']", "2.00")
    await type_in(page, "input[aria-label='Month limit USD']", "20")
    await type_in(page, "input[aria-label='Conversation limit USD']", "1.50")
    await type_in(page, "input[aria-label='Calls per conversation']", "5")
    await page.click_when(".mc-budgets button.primary", ".mc-budgets button.primary")
    await asyncio.sleep(0.8)
    results[f"{t}: Save sends the budget with the per-conversation cost and call limits, a limit left empty as null"] = STATE["media_puts"] == [{"media": {"budgets": {"USD": {"day": "2.00", "month": "20", "conversation": "1.50"}}, "maxPerConversation": 5}}]
    # A wrong currency and a wrong amount are said before anything is sent.
    await page.js(f"{button('Add a currency', 'document.querySelector(\".mc-budgets\")')}.click()")
    await type_in(page, "input[aria-label='Currency 2']", "X1")
    await page.click_when(".mc-budgets button.primary", ".mc-budgets button.primary")
    await page.until("!!document.querySelector('.mc-budgets .ui-inline-bad')", "the currency error")
    results[f"{t}: a currency that is not three capital letters is refused on the page"] = "not a currency" in await page.js("document.querySelector('.mc-budgets .ui-inline-bad').textContent") and len(STATE["media_puts"]) == 1
    await type_in(page, "input[aria-label='Currency 2']", "EUR")
    await type_in(page, "input[aria-label='Day limit EUR']", "0")
    await page.click_when(".mc-budgets button.primary", ".mc-budgets button.primary")
    await asyncio.sleep(0.3)
    results[f"{t}: a limit of 0 is refused (no limit is an empty box)"] = "above 0" in await page.js("document.querySelector('.mc-budgets .ui-inline-bad')?.textContent || ''") and len(STATE["media_puts"]) == 1
    await page.js(f"document.querySelector('button[aria-label=\"Remove the EUR budget\"]').click()")
    await page.js(f"document.querySelector('button[aria-label=\"Remove the USD budget\"]').click()")
    await page.click_when(".mc-budgets button.primary", ".mc-budgets button.primary")
    await asyncio.sleep(0.8)
    results[f"{t}: removing a budget sends a null for its currency"] = STATE["media_puts"][-1] == {"media": {"budgets": {"USD": None}, "maxPerConversation": 5}}
    # Speech prices of the providers set in Settings -> Voice.
    results[f"{t}: the providers of Settings -> Voice have a price row each, empty"] = await page.js("[...document.querySelectorAll('.mc-price-row')].map(r => r.dataset.speech + ':' + r.querySelector('input').value)") == ["tts:", "stt:"]
    await type_in(page, "input[aria-label='tts price amount']", "0.015")
    await page.click_when(".mc-prices button.primary", ".mc-prices button.primary")
    await asyncio.sleep(0.8)
    results[f"{t}: a speech price is saved under the provider, an empty one as null"] = STATE["media_puts"][-1] == {"media": {"speechPrices": {"tts:openai": {"unit": "kchars", "amount": "0.015", "currency": "USD"}, "stt:openai": None}}}
    results[f"{t}: nothing overflows sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth + 1")


async def recipes_checks(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h} recipes"
    fresh()
    await env.open(theme, hash=HASH, ready=".rc-list", **CFG)
    await page.until("document.querySelectorAll('.rc-item').length === 3", "the recipes")
    text = await page.js("document.querySelector('[data-recipe=flat-icon]').textContent")
    results[f"{t}: the row of an owner's recipe names kind, source, prompt and variables"] = all(x in text for x in ("picture", "mine", "A flat icon of {{subject}} in {{style}}", "Variables: subject*, style"))
    results[f"{t}: an imported one that is off says so, and cannot run or be edited here"] = await page.js("(() => { const i = document.querySelector('[data-recipe=from-elsewhere]'); return i.textContent.includes('off') && i.querySelector('[aria-label=\"Run from-elsewhere\"]').disabled && i.querySelector('[aria-label=\"Edit from-elsewhere\"]').disabled && i.querySelector('[aria-label=\"Delete from-elsewhere\"]').disabled; })()")
    results[f"{t}: a skill with a bad block shows why and cannot run"] = await page.js("(() => { const i = document.querySelector('[data-recipe=broken-one]'); return i.textContent.includes('unknown field `price`') && i.querySelector('[aria-label=\"Run broken-one\"]').disabled; })()")
    await page.js("document.querySelector('.rc-list').scrollIntoView()")
    await page.shot(f"recipes-{theme}-{w}x{h}")
    # New recipe.
    await page.js(f"{button('New recipe')}.click()")
    await page.until("!!document.querySelector('.rd-form')", "the recipe dialog")
    await type_in(page, "input[aria-label='Recipe name']", "Bad Name")
    await type_in(page, "textarea[aria-label='Recipe prompt']", "A fox of {{colour}}")
    await page.click_when(".ui-dialog button.primary[type=submit]", ".ui-dialog button.primary[type=submit]")
    await page.until("!!document.querySelector('.ui-dialog [role=alert]')", "the name error")
    results[f"{t}: a name that is not a skill name is refused in the dialog and nothing is sent"] = STATE["recipe_calls"] == [] and "lowercase letters, digits and hyphens" in await page.js("document.querySelector('.ui-dialog [role=alert]').textContent")
    await type_in(page, "input[aria-label='Recipe name']", "red-fox")
    await page.js(f"{button('Add a variable', 'document.querySelector(\".rd-form\")')}.click()")
    await type_in(page, "input[aria-label='Variable 1 name']", "colour")
    await type_in(page, "input[aria-label='Variable 1 default']", "red")
    await page.shot(f"recipe-dialog-{theme}-{w}x{h}")
    await page.click_when(".ui-dialog button.primary[type=submit]", ".ui-dialog button.primary[type=submit]")
    await page.until("document.querySelector('.rd-form') === null", "the dialog closed by Save")
    method, path, body = STATE["recipe_calls"][-1]
    results[f"{t}: Save posts the name, the description and the recipe with its variable"] = (method, path) == ("POST", "/api/media/recipes") and body["name"] == "red-fox" and body["recipe"]["template"] == "A fox of {{colour}}" and body["recipe"]["variables"] == [{"name": "colour", "description": "", "required": False, "default": "red"}] and body["recipe"]["tool"] == "create_image"
    # Edit.
    await page.click_when("[aria-label=\"Edit flat-icon\"]", "[aria-label=\"Edit flat-icon\"]")
    await page.until("!!document.querySelector('.rd-form')", "the edit dialog")
    results[f"{t}: Edit opens the recipe's own values and the name is fixed"] = await page.js("document.querySelector('textarea[aria-label=\"Recipe prompt\"]').value") == ICON["template"] and await page.js("document.querySelector('input[aria-label=\"Recipe name\"]') === null")
    await type_in(page, "textarea[aria-label='Recipe prompt']", "A flat icon of {{subject}}, no text")
    await page.click_when(".ui-dialog button.primary[type=submit]", ".ui-dialog button.primary[type=submit]")
    await page.until("document.querySelector('.rd-form') === null", "the edit dialog closed")
    method, path, body = STATE["recipe_calls"][-1]
    results[f"{t}: Save of an edit is a PUT of the changed recipe"] = (method, path) == ("PUT", "/api/media/recipes/flat-icon") and body["recipe"]["template"] == "A flat icon of {{subject}}, no text" and body["recipe"]["settings"] == {"size": "1024x1024", "n": 2}
    # Delete asks first.
    await page.click_when("[aria-label=\"Delete flat-icon\"]", "[aria-label=\"Delete flat-icon\"]")
    await page.until("!!document.querySelector('.ui-confirm')", "the question")
    results[f"{t}: Delete asks, and nothing is sent until it is answered"] = STATE["recipe_calls"][-1][0] == "PUT"
    await page.js(f"{button('Delete', 'document.querySelector(\".ui-confirm\")')}.click()")
    await asyncio.sleep(0.5)
    results[f"{t}: and then it is a DELETE of that recipe"] = STATE["recipe_calls"][-1][:2] == ("DELETE", "/api/media/recipes/flat-icon")
    # Run opens the chat with /name in the composer.
    await page.click_when("[aria-label=\"Run flat-icon\"]", "[aria-label=\"Run flat-icon\"]")
    await page.until("document.querySelector('.cmd textarea')?.value === '/flat-icon '", "the composer with /flat-icon")
    results[f"{t}: Run opens the chat with the slash command in the composer"] = True
    results[f"{t}: nothing overflows sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth + 1")


async def save_as_recipe_checks(env, results, theme):
    page = env.page
    t = f"{theme} save as recipe"
    fresh()
    await env.open(theme, ready=".bubble", **CFG)
    await page.until("document.querySelectorAll('.artifact').length === 3", "three artifact cards")
    names = await page.js("[...document.querySelectorAll('.artifact')].map(a => !![...a.querySelectorAll('.artifact-btn')].find(b => b.textContent.includes('Save as recipe')))")
    results[f"{t}: a made picture and a made speech offer Save as recipe"] = names == [True, True, True]
    await page.js("[...document.querySelector('.artifact').querySelectorAll('.artifact-btn')].find(b => b.textContent.includes('Save as recipe')).click()")
    await page.until("!!document.querySelector('.rd-form')", "the recipe dialog")
    results[f"{t}: it opens a recipe whose prompt is the one that made it and whose tool is the card's"] = await page.js("document.querySelector('textarea[aria-label=\"Recipe prompt\"]').value") == "a red fox at dusk" and "create_image" in await page.js("document.querySelector('.ui-dialog .dd-trigger[aria-label=\"Recipe tool\"]').textContent")
    await type_in(page, "input[aria-label='Recipe name']", "fox-at-dusk")
    await page.click_when(".ui-dialog button.primary[type=submit]", ".ui-dialog button.primary[type=submit]")
    await page.until("document.querySelector('.rd-form') === null", "the dialog closed")
    method, path, body = STATE["recipe_calls"][-1]
    results[f"{t}: Save posts it as a recipe of the owner"] = (method, path, body["name"], body["recipe"]["template"]) == ("POST", "/api/media/recipes", "fox-at-dusk", "a red fox at dusk")
    audio = await page.js("[...document.querySelectorAll('.artifact')].findIndex(a => a.classList.contains('artifact--audio'))")
    await page.js(f"[...document.querySelectorAll('.artifact')][{audio}].querySelector('.artifact-actions').querySelectorAll('.artifact-btn')[1].click()")
    await page.until("!!document.querySelector('.rd-form')", "the audio recipe dialog")
    results[f"{t}: a speech card opens a speech recipe"] = "create_audio" in await page.js("document.querySelector('.ui-dialog .dd-trigger[aria-label=\"Recipe tool\"]').textContent") and await page.js("document.querySelector('textarea[aria-label=\"Recipe prompt\"]').value") == "Hello there."


async def main():
    results = {}
    async with Env("kagent-media", SHOTS) as env:
        for w, h in ((1200, 820), (340, 460)):
            await env.size(w, h)
            for theme in ("dark", "light"):
                if w == 1200:
                    await dialog_checks(env, results, theme)
                    await composer_checks(env, results, theme)
                    await price_checks(env, results, theme)
                    await save_as_recipe_checks(env, results, theme)
                await defaults_checks(env, results, theme, w, h)
                await cards_checks(env, results, theme, w, h)
                await media_checks(env, results, theme, w, h)
                await recipes_checks(env, results, theme, w, h)
        errors = list(env.page.errors)
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    try:
        os.remove(tempfile.gettempdir() + "/kagent-media-note.wav")  # the fixture this suite wrote
    except OSError:
        pass
    return report(results)


sys.exit(asyncio.run(main()))
