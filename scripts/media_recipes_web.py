# gate-needs: python 3.12
"""The Recipes card and Save as recipe checks of the media suite (moved from test-media-web.py)."""
import asyncio
from media_web_lib import CFG, HASH_MEDIA, ICON, STATE, button, fresh, type_in


async def recipes_checks(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h} recipes"
    fresh()
    await env.open(theme, hash=HASH_MEDIA, ready=".rc-list", **CFG)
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
