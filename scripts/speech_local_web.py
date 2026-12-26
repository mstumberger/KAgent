"""The local engines and hosted forms checks of the speech suite (moved from test-speech-web.py)."""
import asyncio, json
import picker_web_lib as lib
from picker_web_lib import calls
from speech_web_lib import BLOCK, CATALOG, PROV, RADIO, STATE, pick_radio, saved


async def local_engines(env, results, t, theme, w):
    """The two local engines (local-speech.md section 8): the program is detected, never downloaded; Install shows the licences FIRST,
    waits for the tick, then lists the files; progress; Remove."""
    page = env.page
    await pick_radio(page, RADIO('stt', 'local-whisper'), "whisper.cpp for stt")
    loc = f"{PROV('stt', 'local-whisper')}.querySelector('.sp-local')"
    await page.until(f"!!{loc} && !!{loc}.querySelector('.sp-install')", "the whisper form with its Install panel")
    results[f"{t}: whisper.cpp is saved, says it is not installed, and asks nothing by itself"] = saved().get("sttProvider") == "local-whisper" and await page.js(f"{BLOCK('stt')}.textContent.includes('is not installed')") and not any("/install" in c for c in calls())
    results[f"{t}: whisper: no key field, no address, the project page, no program download"] = await page.js(
        f"(() => {{ const p = {PROV('stt', 'local-whisper')}; return !p.querySelector('input[type=password]') && !p.querySelector('input[aria-label=\"Speech to text address\"]') && [...p.querySelectorAll('a')].some(a => a.textContent === 'Project page') && p.textContent.includes('KAgent does not download programs') && p.textContent.includes('Install it with your package manager'); }})()")
    order = f"(() => {{ const i = {loc}.querySelector('.sp-install'); const l = i.querySelector('.sp-licences'), f = i.querySelector('.sp-files'), b = i.querySelector('button.primary'), k = i.querySelector('.sp-tick'); const before = (a, z) => !!(a.compareDocumentPosition(z) & Node.DOCUMENT_POSITION_FOLLOWING); return before(l, k) && before(k, f) && before(f, b); }})()"
    results[f"{t}: the licences come first, then the tick, then the files, then the button"] = await page.js(order)
    results[f"{t}: the licences name MIT with their links"] = await page.js(f"(() => {{ const l = {loc}.querySelector('.sp-licences'); const a = [...l.querySelectorAll('a')]; return a.length === 2 && a.every(x => x.href.startsWith('https://') && x.target === '_blank') && l.textContent.includes('MIT'); }})()")
    results[f"{t}: the files: name, size, cap, host and no published checksum"] = await page.js(f"(() => {{ const f = {loc}.querySelector('.sp-files').textContent; return f.includes('ggml-base.bin') && f.includes('148 MB') && f.includes('at most 170 MB') && f.includes('from huggingface.co') && f.includes('No published checksum'); }})()")
    results[f"{t}: a file at the catalog path that KAgent did not record: Install says it replaces it"] = await page.js(f"{loc}.querySelector('.sp-files').textContent.includes('ggml-base.bin about 148 MB') && {loc}.querySelector('.sp-files').textContent.includes('replaces the file that is there')")
    button = f"{loc}.querySelector('.sp-install button.primary')"
    results[f"{t}: Install waits for the tick"] = await page.js(f"{button}.disabled")
    await page.js(f"{loc}.querySelector('.sp-tick input').click()")
    await page.until(f"!{button}.disabled", "Install enabled by the tick")
    await page.js(f"{button}.click()")
    await page.until(f"!!{loc}.querySelector('.sp-progress') || {loc}.textContent.includes('base is installed')", "the download shown")
    results[f"{t}: Install sent the choice and the tick, once"] = [c for c in calls() if "/install" in c] == ["POST /api/voice/local/whisper/install choice=base licenceAccepted=True"]
    await page.until(f"{loc}.textContent.includes('base is installed')", "installed", seconds=15)
    results[f"{t}: when installed, Remove is offered and the block is set"] = await page.js(f"!![...{loc}.querySelectorAll('button')].find(b => b.textContent === 'Remove base')")
    results[f"{t}: Remove keeps the fingerprint unless the owner ticks it off, and says so"] = await page.js(
        f"(() => {{ const c = {loc}.querySelector('input[aria-label=\"Also forget the recorded fingerprint\"]'); return !!c && !c.checked && {loc}.textContent.includes('a later Install must bring the same file'); }})()")
    await page.shot(f"local-whisper-{theme}-{w}")
    await page.js(f"[...{loc}.querySelectorAll('button')].find(b => b.textContent === 'Remove base').click()")
    await page.until(f"!!{loc}.querySelector('.sp-install')", "back to Install after Remove")
    results[f"{t}: Remove asked the daemon once and the Install panel is back"] = [c for c in calls() if c.startswith("DELETE /api/voice/local")] == ["DELETE /api/voice/local/whisper/base"]
    # Security review 2, S2: with a fingerprint recorded and nothing installed, the forget offer stays reachable beside Install.
    forget = f"{loc}.querySelector('.sp-forget input[aria-label=\"Also forget the recorded fingerprint\"]')"
    results[f"{t}: after Remove the fingerprint can still be forgotten, the tick off"] = await page.js(f"!!{forget} && !{forget}.checked && !!{loc}.querySelector('.sp-install')")
    await page.js(f"{forget}.click()")
    await page.until(f"{forget}.checked", "the forget tick")
    await page.js(f"[...{loc}.querySelectorAll('.sp-forget button')].find(b => b.textContent === 'Remove base').click()")
    await page.until(f"!{loc}.querySelector('.sp-forget')", "the fingerprint forgotten")
    results[f"{t}: the tick sends forgetFingerprint and the offer goes once nothing is recorded"] = [c for c in calls() if c.startswith("DELETE /api/voice/local")] == ["DELETE /api/voice/local/whisper/base", "DELETE /api/voice/local/whisper/base?forgetFingerprint=true"]
    # Piper: the GPL said plainly before anything, its two voices.
    await pick_radio(page, RADIO('tts', 'local-piper'), "Piper for tts")
    ploc = f"{PROV('tts', 'local-piper')}.querySelector('.sp-local')"
    await page.until(f"!!{ploc} && !!{ploc}.querySelector('.sp-licences')", "the Piper form")
    results[f"{t}: Piper's licence is GPL-3.0 and the card says KAgent runs it as a separate program, not linked"] = await page.js(f"(() => {{ const l = {ploc}.querySelector('.sp-licences').textContent; return l.includes('GPL-3.0') && l.includes('not linking') && l.includes('CC BY 4.0'); }})()")
    results[f"{t}: Piper offers the two voices of the catalog"] = await lib.dd_values(page, "section[aria-label='Text to speech'] [data-provider=local-piper] .dd-trigger") == ["sl_SI-artur-medium", "en_US-lessac-medium"]
    await page.shot(f"local-piper-{theme}-{w}")
    # A voice whose file is in the old folder: the Move brings it, no Install (models-folder.md section 13).
    old = "/old/<b>place</b>/speech/piper/en_US-lessac-medium/en_US-lessac-medium.onnx"
    STATE["local"][("piper", "en_US-lessac-medium")] = {"state": "notInstalled", "inOldFolder": old}
    before = len(calls())
    await lib.dd_set(page, "section[aria-label='Text to speech'] [data-provider=local-piper] .dd-trigger", "en_US-lessac-medium")
    await page.until(f"!!{ploc}.querySelector('.lm-in-old-folder')", "the old-folder note")
    results[f"{t}: a voice in the old folder says the Move brings it, the path as text, a link to the Move, and no Install"] = await page.js(
        f"(() => {{ const n = {ploc}.querySelector('.lm-in-old-folder'); return n.textContent.includes('in the old folder: Move brings it (nothing is downloaded)') && n.querySelector('code').textContent === {json.dumps(old)} && !n.querySelector('code b') && n.querySelector('a').getAttribute('href').includes('section=local-models') && !{ploc}.querySelector('.sp-install'); }})()")
    results[f"{t}: nothing was installed for it"] = not any("/install" in c for c in calls()[before:])
    STATE["local"].pop(("piper", "en_US-lessac-medium"))
    await lib.dd_set(page, "section[aria-label='Text to speech'] [data-provider=local-piper] .dd-trigger", "sl_SI-artur-medium")


async def hosted_forms(env, results, t, theme, w):
    """Deepgram and ElevenLabs for text to speech (voice-providers.md section 10): Deepgram's voice is its model, ElevenLabs takes a typed
    voice id and a region of the documented hosts only."""
    page = env.page
    dg = next(e for e in CATALOG if e["id"] == "deepgram")
    el = next(e for e in CATALOG if e["id"] == "elevenlabs")
    await pick_radio(page, RADIO('tts', 'deepgram'), "Deepgram for tts")
    await page.until(f"!!{PROV('tts', 'deepgram')}.querySelector('input[type=password]')", "Deepgram picked, its key form open")
    results[f"{t}: Deepgram is saved and asks for its key"] = saved().get("ttsProvider") == "deepgram" and await page.js(f"{BLOCK('tts')}.textContent.includes('Deepgram needs an API key')")
    results[f"{t}: Deepgram has no voice row: the voice is part of the model"] = await page.js(f"!{PROV('tts', 'deepgram')}.querySelector('[aria-label=\"Voice\"]') && {PROV('tts', 'deepgram')}.textContent.includes('The voice is part of the model.')")
    results[f"{t}: Deepgram's models are the catalog's, from documentation"] = await lib.dd_values(page, "section[aria-label='Text to speech'] [data-provider=deepgram] .dd-trigger") == dg["ttsModels"] and await page.js(f"{PROV('tts', 'deepgram')}.textContent.includes('from Deepgram\\'s documentation')")
    results[f"{t}: Deepgram has no address, no region and only its key link"] = await page.js(
        f"(() => {{ const p = {PROV('tts', 'deepgram')}; const a = [...p.querySelectorAll('a')]; return !p.querySelector('input[aria-label=\"Text to speech address\"]') && !p.querySelector('[aria-label*=\"region\"]') && a.length === 1 && a[0].href === {json.dumps(dg['keyUrl'])}; }})()")

    STATE["keys"].add("elevenlabs")
    await pick_radio(page, RADIO('tts', 'elevenlabs'), "ElevenLabs for tts")
    voice = f"{PROV('tts', 'elevenlabs')}.querySelector('input[aria-label=\"Voice\"]')"
    await page.until(f"!!{voice}", "ElevenLabs picked, its voice field open")
    results[f"{t}: ElevenLabs without a voice id says it needs one"] = await page.js(f"{BLOCK('tts')}.textContent.includes('ElevenLabs needs a voice id') && {voice}.placeholder === 'voice id'")
    await page.js(f"(() => {{ const i = {voice}; i.focus(); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, '21m00Tcm4TlvDq8ikWAM'); i.dispatchEvent(new Event('input', {{bubbles: true}})); i.blur(); }})()")
    for _ in range(50):
        if saved().get("ttsVoice") == "21m00Tcm4TlvDq8ikWAM":
            break
        await asyncio.sleep(0.1)
    results[f"{t}: the typed voice id is saved"] = saved().get("ttsVoice") == "21m00Tcm4TlvDq8ikWAM"
    await page.until(f"{BLOCK('tts')}.textContent.includes('text-to-speech is set: ElevenLabs')", "ElevenLabs set")
    region = "section[aria-label='Text to speech'] [data-provider=elevenlabs] .dd-trigger[aria-label='Text to speech ElevenLabs region']"
    results[f"{t}: the region offers only the documented hosts, the default first"] = await lib.dd_values(page, region) == ["", "us", "eu", "in", "sg"]
    await lib.dd_set(page, region, "eu")
    for _ in range(50):
        if saved().get("elevenlabsRegion") == "eu":
            break
        await asyncio.sleep(0.1)
    results[f"{t}: a region is saved"] = saved().get("elevenlabsRegion") == "eu"
    results[f"{t}: ElevenLabs' models are the catalog's and never scribe_v1"] = await lib.dd_values(page, "section[aria-label='Text to speech'] [data-provider=elevenlabs] .dd-trigger[aria-label='Text to speech model']") == el["ttsModels"] and "scribe_v1" not in el["sttModels"]
    await page.shot(f"tts-elevenlabs-{theme}-{w}")
