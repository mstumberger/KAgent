"""The price in the model dialog, the Media card and the audio file of the composer, checks of the media suite (moved from test-media-web.py)."""
import tempfile
from media_web_lib import CFG, HASH, STATE, fresh, type_in, wav


async def composer_checks(env, results, theme):
    page = env.page
    t = f"{theme} composer"
    fresh()
    open(tempfile.gettempdir() + "/kagent-media-note.wav", "wb").write(wav())
    await env.open(theme, ready=".bubble", **CFG)
    results[f"{t}: the composer has a button for an audio file, beside the one for images"] = await page.js("(() => { const b = document.querySelector('button[aria-label=\"Attach an audio file\"]'); const f = [...document.querySelectorAll('input[type=file]')]; return !!b && f.length === 3 && f[0].accept === 'image/png,image/jpeg,image/webp' && f[1].accept.includes('audio/wav') && f[2].accept === 'application/pdf'; })()")
    doc = await page.send("DOM.getDocument")
    node = await page.send("DOM.querySelector", nodeId=doc["root"]["nodeId"], selector="input[aria-label='Attach audio files']")
    await page.send("DOM.setFileInputFiles", files=[tempfile.gettempdir() + "/kagent-media-note.wav"], nodeId=node["nodeId"])
    await page.until("document.querySelector('.cmd textarea').value.includes('[audio file up1')", "the audio line in the composer")
    results[f"{t}: a chosen audio file is uploaded as an artifact and the message names its id"] = STATE["uploads"] == 1 and await page.js("document.querySelector('.cmd textarea').value") == "[audio file up1, 1.0 s: note.wav]"


async def price_checks(env, results, theme):
    page = env.page
    t = f"{theme} price"
    fresh()
    await env.open(theme, hash=HASH, ready=".pv-search", **CFG)
    await page.until("!![...document.querySelectorAll('button')].find(b => b.getAttribute('aria-label') === 'Edit flux')", "the row of flux")
    await page.js("[...document.querySelectorAll('button')].find(b => b.getAttribute('aria-label') === 'Edit flux').click()")
    await page.until("!!document.querySelector('.md-form')", "the dialog of flux")
    results[f"{t}: a model that makes images has a price block, and says what the provider's list gives"] = await page.js("!!document.querySelector('.md-price') && document.querySelector('.md-price .md-tag')?.textContent") == "list: 0.04 USD per image"
    results[f"{t}: the price starts empty (never prefilled) with the words price unknown"] = await page.js("document.querySelector('.md-price input[aria-label=\"Price amount\"]').value === '' && document.querySelector('.md-price input[aria-label=\"Price amount\"]').placeholder") == "price unknown"
    await page.shot(f"price-{theme}")
    await type_in(page, ".md-price input[aria-label='Price amount']", "abc")
    await page.click_when("button.primary[type=submit]", "button.primary[type=submit]")
    await page.until("!!document.querySelector('.md-price .ui-inline-bad')", "the price error")
    results[f"{t}: an amount that is not a number is refused in the dialog and nothing is sent"] = STATE["puts"] == [] and "An amount like 0.04" in await page.js("document.querySelector('.md-price .ui-inline-bad').textContent")
    await type_in(page, ".md-price input[aria-label='Price amount']", "0.05")
    await type_in(page, ".md-price input[aria-label='Price currency']", "eur")
    await page.click_when("button.primary[type=submit]", "button.primary[type=submit]")
    await page.until("document.querySelector('.md-form') === null", "the dialog closed by Save")
    m = STATE["puts"][-1]["models"][0]
    results[f"{t}: Save sends the price as the owner's, in capital letters, with no kinds that did not change"] = m.get("capabilities") == {"price": {"unit": "image", "amount": "0.05", "currency": "EUR"}} and "roles" not in m
    await page.js("[...document.querySelectorAll('button')].find(b => b.getAttribute('aria-label') === 'Edit llama').click()")
    await page.until("!!document.querySelector('.md-form')", "the dialog of llama")
    # The per-token price block (TokenPriceBlock) is on every model; the media price block (data-field=price) only on a model that makes media.
    results[f"{t}: a text model has no price block of media"] = await page.js("document.querySelector('.md-price[data-field=price]') === null")
    await page.js("document.querySelector('.md-caps [role=group][aria-label=Makes]').querySelectorAll('input[type=checkbox], [role=switch]')[1].click()")
    results[f"{t}: switching Makes image on shows it"] = await page.js("!!document.querySelector('.md-price')")
