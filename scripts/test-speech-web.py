#!/usr/bin/env python3
"""The card "Speech" of Settings -> Voice -> Speech (voice-providers.md section 8) in headless Chrome against a mocked API, with a fake microphone.

The mock and the page driver are picker_web_lib.py; this suite adds the `/api/voice/providers` routes to it (its `ROUTES` hook) from the
real catalog file, so the page is checked against the shipped providers, not a copy. No provider is ever asked: the Test routes answer from
here. Checks: the providers of each kind in the order of the page (local, free, paid) with their links; the engine switch and the warning of
what the pipeline lacks; a pick is saved; the key form (the key is never in the page after it is stored, Remove); the model and voice pickers;
the address of the local server; each Test (the recording is 3 seconds of PCM, the sentence is played, the time is shown), a Test that fails
says the provider's sentence, and no Test runs by itself. Every wait is an `until`. Screenshots go to /tmp/kagent-speech-shots/. Run from the
repo root after a build of the current tree (KAGENT_DIST=<dir> names a build elsewhere)."""
import asyncio, json, sys
import picker_web_lib as lib
from picker_web_lib import Env, calls, dd_set, report
from speech_web_lib import BLOCK, HASH, PROV, RADIO, SHOTS, STATE, pick_radio, route, saved
from speech_local_web import hosted_forms, local_engines


lib.ROUTES.append(route)


async def card(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h}"
    await env.size(w, h)
    STATE.update(keys=set(), fail=None, local={}, gets=0)
    # With a real test daemon behind the mock the settings persist between passes, and with the stand-in too: put the defaults back.
    reset = {"engine": "live", "sttProvider": "", "sttModel": "", "sttUrl": "", "ttsProvider": "", "ttsModel": "", "ttsVoice": "", "ttsUrl": "", "elevenlabsRegion": "", "whisperProgram": "", "piperProgram": ""}
    lib.daemon("PUT", "/api/settings", {"voice": reset})
    await env.open(theme, ready=".ui-section-scroll", hash=HASH)
    await page.until(f"!!{BLOCK('stt')} && !!{BLOCK('tts')}", "the Speech card")
    results[f"{t}: the privacy line is on the card"] = await page.js("document.body.textContent.includes('With a hosted provider, what you say goes to that provider.')")
    ids = lambda kind: page.js(f"[...{BLOCK(kind)}.querySelectorAll('[data-provider]')].map(e => e.dataset.provider)")
    results[f"{t}: speech to text lists local, whisper.cpp, Groq, OpenAI, Deepgram, ElevenLabs in that order"] = await ids("stt") == ["local", "local-whisper", "groq", "openai", "deepgram", "elevenlabs"]
    results[f"{t}: text to speech lists all but Groq and whisper (Groq does no speech here)"] = await ids("tts") == ["local", "local-piper", "openai", "deepgram", "elevenlabs"]
    results[f"{t}: each provider has its pricing page and key page as real links"] = await page.js(
        f"(() => {{ const a = [...{PROV('stt', 'groq')}.querySelectorAll('a')]; return a.length === 2 && a[0].href === 'https://groq.com/pricing' && a[1].href === 'https://console.groq.com/keys' && a.every(x => x.target === '_blank' && x.rel.includes('noreferrer')); }})()")
    results[f"{t}: a provider says free or paid, local, and Slovenian: unknown"] = await page.js(f"(() => {{ const t = {PROV('stt', 'local')}.textContent; const o = {PROV('stt', 'openai')}.textContent; return t.includes('Free') && t.includes('Local') && t.includes('Slovenian: unknown') && o.includes('Paid') && !o.includes('Local'); }})()")
    results[f"{t}: nothing set: each block says where to set it and its Test button is disabled"] = await page.js(
        f"{BLOCK('stt')}.textContent.includes('No speech-to-text provider is set') && {BLOCK('tts')}.textContent.includes('No text-to-speech provider is set') && [...{BLOCK('stt')}.querySelectorAll('button')].find(b => b.textContent.startsWith('Test')).disabled")
    results[f"{t}: no Test ran by itself"] = not any("/test/" in c for c in calls())
    await page.shot(f"card-empty-{theme}-{w}")

    # The engine switch, and what the pipeline lacks.
    engine = lambda label: f"[...document.querySelectorAll('[aria-label=\"Voice engine\"] [role=radio]')].find(b => b.textContent === {json.dumps(label)})"
    results[f"{t}: the engine is Live voice by default"] = await page.js(f"{engine('Live voice')}.getAttribute('aria-checked') === 'true'") and not await page.js("document.body.textContent.includes('The next voice session will not start')")
    await page.js(f"{engine('Pipeline voice')}.click()")
    await page.until(f"{engine('Pipeline voice')}.getAttribute('aria-checked') === 'true' && document.body.textContent.includes('The next voice session will not start until both are set')", "Pipeline voice picked, with its warning")
    results[f"{t}: Pipeline voice is saved and the warning names what is missing"] = saved().get("engine") == "pipeline" and await page.js("document.body.textContent.includes('No speech-to-text provider is set') && document.body.textContent.includes('Slower (about 1 to 3 s to the first sound')")

    # Groq for speech to text: the key.
    await pick_radio(page, RADIO('stt', 'groq'), "Groq")
    await page.until(f"{RADIO('stt', 'groq')}.getAttribute('aria-checked') === 'true' && !!{PROV('stt', 'groq')}.querySelector('input[type=password]')", "Groq picked, its key form open")
    results[f"{t}: the pick is saved"] = saved().get("sttProvider") == "groq"
    results[f"{t}: the key form is a password field and the block says a key is needed"] = await page.js(f"{PROV('stt', 'groq')}.querySelector('input[type=password]').autocomplete === 'off' && {BLOCK('stt')}.textContent.includes('Groq needs an API key')")
    key = "gsk_THIS_MUST_NEVER_SHOW_AGAIN"
    await page.js(f"(() => {{ const i = {PROV('stt', 'groq')}.querySelector('input[type=password]'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, {json.dumps(key)}); i.dispatchEvent(new Event('input', {{bubbles: true}})); }})()")
    await page.until(f"![...{PROV('stt', 'groq')}.querySelectorAll('button')].find(b => b.textContent === 'Save key').disabled", "Save key enabled by a key")
    await page.js(f"[...{PROV('stt', 'groq')}.querySelectorAll('button')].find(b => b.textContent === 'Save key').click()")
    await page.until(f"{PROV('stt', 'groq')}.textContent.includes('Key stored')", "Key stored")
    results[f"{t}: the key went to the daemon once"] = [c for c in calls() if "PUT /api/voice/providers/groq/key" in c] == [f"PUT /api/voice/providers/groq/key len={len(key)}"]
    results[f"{t}: the key is nowhere in the page after it was stored"] = await page.js(f"!document.documentElement.outerHTML.includes({json.dumps(key)}) && !document.body.textContent.includes({json.dumps(key)}) && !{PROV('stt', 'groq')}.querySelector('input[type=password]')")
    results[f"{t}: with the key set, speech to text says it is ready"] = await page.js(f"{BLOCK('stt')}.textContent.includes('speech-to-text is set: Groq')")
    results[f"{t}: the usage of the provider is shown"] = await page.js(f"{PROV('stt', 'groq')}.textContent.includes('2 requests today, 7 this month')")

    # The model picker.
    models = await lib_values(page, f"{PROV('stt', 'groq')}", "Speech to text model")
    results[f"{t}: the model list is the catalog's"] = models == ["whisper-large-v3-turbo", "whisper-large-v3"]
    await dd_set(page, "section[aria-label='Speech to text'] [data-provider=groq] .dd-trigger", "whisper-large-v3")
    for _ in range(50):
        if saved().get("sttModel") == "whisper-large-v3":
            break
        await asyncio.sleep(0.1)
    results[f"{t}: a model is saved"] = saved().get("sttModel") == "whisper-large-v3"

    # Test of speech to text: 3 seconds from the (fake) microphone.
    await page.js(f"[...{BLOCK('stt')}.querySelectorAll('button')].find(b => b.textContent.startsWith('Test')).click()")
    await page.until(f"{BLOCK('stt')}.textContent.includes('Heard (en, 0.6 s): open the browser')", "the transcript of the Test", seconds=15)
    posts = [c for c in calls() if c.startswith("POST /api/voice/test/stt")]
    n = int(posts[0].split("audio=")[1].split()[0]) if posts else 0
    # 3 s of 16 kHz PCM16 is 96000 bytes, 128000 characters of base64; the recorder stops on a one second tick.
    results[f"{t}: the Test sent about 3 seconds of PCM and was asked once"] = len(posts) == 1 and 115000 <= n <= 140000 and posts[0].endswith("rate=16000")
    await page.shot(f"stt-test-{theme}-{w}")

    # A Test that fails says the provider's sentence.
    STATE["fail"] = "Groq: the free quota or the balance is used up for now. Try later, or pick another provider."
    await page.js(f"[...{BLOCK('stt')}.querySelectorAll('button')].find(b => b.textContent.startsWith('Test')).click()")
    await page.until(f"!![...{BLOCK('stt')}.querySelectorAll('[role=alert]')].find(a => a.textContent.includes('used up'))", "the failed Test says why", seconds=15)
    results[f"{t}: a failed Test shows the provider's plain sentence"] = True
    STATE["fail"] = None

    # Back to the same provider through None keeps its model; another provider starts from its own defaults.
    none = f"[...{BLOCK('stt')}.querySelectorAll('[role=radio]')].find(b => b.textContent === 'None')"
    await pick_radio(page, none, "None for stt")
    await pick_radio(page, RADIO('stt', 'groq'), "Groq again")
    for _ in range(20):
        if saved().get("sttProvider") == "groq":
            break
        await asyncio.sleep(0.1)
    results[f"{t}: the same provider through None keeps its model"] = saved().get("sttProvider") == "groq" and saved().get("sttModel") == "whisper-large-v3"
    await pick_radio(page, RADIO('stt', 'openai'), "OpenAI for stt")
    for _ in range(20):
        if saved().get("sttProvider") == "openai":
            break
        await asyncio.sleep(0.1)
    results[f"{t}: another provider clears the model of the last one"] = saved().get("sttProvider") == "openai" and saved().get("sttModel") == ""

    # Local server for text to speech: its address and its free-text model and voice.
    await pick_radio(page, RADIO('tts', 'local'), "the local server for tts")
    results[f"{t}: a local server with no address says it needs one"] = await page.js(f"{BLOCK('tts')}.textContent.includes('needs its address')")
    addr = f"{PROV('tts', 'local')}.querySelector('input[aria-label=\"Text to speech address\"]')"
    await page.js(f"(() => {{ const i = {addr}; i.focus(); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, 'http://127.0.0.1:8880/v1'); i.dispatchEvent(new Event('input', {{bubbles: true}})); i.blur(); }})()")
    for _ in range(50):
        if saved().get("ttsUrl") == "http://127.0.0.1:8880/v1":
            break
        await asyncio.sleep(0.1)
    results[f"{t}: the address of the local server is saved"] = saved().get("ttsUrl") == "http://127.0.0.1:8880/v1"
    await page.until(f"!{BLOCK('tts')}.textContent.includes('needs its address')", "the address accepted")
    results[f"{t}: the local server needs no key (an optional field is there)"] = await page.js(f"{BLOCK('tts')}.textContent.includes('Optional') && {BLOCK('tts')}.textContent.includes('text-to-speech is set')")
    await page.js(f"[...{BLOCK('tts')}.querySelectorAll('button')].find(b => b.textContent.startsWith('Test')).click()")
    await page.until(f"{BLOCK('tts')}.textContent.includes('the audio came in 0.5 s')", "the speech Test", seconds=15)
    results[f"{t}: the text-to-speech Test plays a sentence and says the time"] = len([c for c in calls() if c == "POST /api/voice/test/tts"]) == 1 and await page.js(f"{BLOCK('tts')}.textContent.includes('This is KAgent. Can you hear me?')")
    results[f"{t}: a hosted provider has no address field"] = await page.js(f"!{PROV('stt', 'groq')}.querySelector('input[aria-label=\"Speech to text address\"]')")
    await page.shot(f"tts-test-{theme}-{w}")
    await hosted_forms(env, results, t, theme, w)
    await local_engines(env, results, t, theme, w)


# The voice socket the page opens (`/live`), driven by the test: `window.__emit_live(event)` is what the daemon would send; what the page sends is in `window.__sent`.
FAKE_LIVE_DRIVEN = """(() => { const Prev = window.WebSocket; window.__livesocks = []; window.__sent = []; window.WebSocket = function (url, ...rest) { if (String(url).includes('/live?')) { const fake = { readyState: 1, send(m) { window.__sent.push(m); }, close() { fake.onclose && fake.onclose(); }, onopen: null, onmessage: null, onclose: null }; window.__livesocks.push(fake); setTimeout(() => fake.onopen && fake.onopen(), 10); return fake; } return new Prev(url, ...rest); }; window.WebSocket.OPEN = 1; window.WebSocket.CONNECTING = 0; window.WebSocket.CLOSED = 3; window.WebSocket.CLOSING = 2; window.__emit_live = (ev) => window.__livesocks.forEach((s) => s.onmessage && s.onmessage({ data: JSON.stringify(ev) })); })();"""
TALK = "[...document.querySelectorAll('.voice-stage button')].find(b => b.textContent === 'Talk' || b.textContent === 'Stop talking')"
STATUS = "document.querySelector('.voice-status').textContent"


async def voice_view(env, results, theme):
    """The Voice view says which engine runs, lets Talk start without a live model for the pipeline, and shows the waits (voice.md section 15.5)."""
    page = env.page
    t = f"{theme} voice view"
    await env.size(1200, 820)
    for engine in ("live", "pipeline"):
        lib.daemon("PUT", "/api/settings", {"voice": {"engine": engine}, "liveModel": ""})
        await env.open(theme, ready=".voice-stage", hash="&view=voice", init=FAKE_LIVE_DRIVEN)
        label = await page.js("document.querySelector('.voice-engine').textContent")
        results[f"{t}: with the engine {engine} the view says {'Live' if engine == 'live' else 'Pipeline'} voice"] = label == ("Live voice" if engine == "live" else "Pipeline voice")
        talk_disabled = await page.js(f"{TALK}.disabled")
        results[f"{t}: {engine}, no live model: Talk is {'disabled' if engine == 'live' else 'enabled'}"] = talk_disabled == (engine == "live")
        results[f"{t}: {engine}: the live-model hint is {'there' if engine == 'live' else 'not there'}"] = await page.js("document.body.textContent.includes('Pick a live model')") == (engine == "live")
        results[f"{t}: {engine}: the details are {'not ' if engine == 'live' else ''}there"] = await page.js("!!document.querySelector('.voice-details')") == (engine == "pipeline")
    # A pipeline session: the engine message, the waits, an ignored utterance, a notice, an interruption and a refusal to start.
    await page.js(f"{TALK}.click()")
    await page.until("window.__livesocks.length === 1", "the voice socket opened by Talk")
    await page.js("window.__emit_live({type: 'session', sessionId: 's1'})")
    await page.js("window.__emit_live({type: 'status', status: 'live', detail: ''})")
    await page.js("window.__emit_live({type: 'engine', engine: 'pipeline', stt: 'Groq / whisper-large-v3-turbo', tts: 'OpenAI / tts-1'})")
    await page.until("document.querySelector('.voice-details') && document.querySelector('.voice-details').textContent.includes('Groq / whisper-large-v3-turbo')", "the engine message in the details")
    results[f"{t}: the details name both providers and say no answer yet"] = await page.js("(() => { const d = document.querySelector('.voice-details').textContent; return d.includes('Text to speech: OpenAI / tts-1') && d.includes('No answer yet.'); })()")
    await page.js("window.__emit_live({type: 'timing', sttMs: 640, brainMs: 1300, ttsMs: 520, totalMs: 2460})")
    await page.until("document.querySelector('.voice-details').textContent.includes('Last answer')", "the timing in the details")
    results[f"{t}: the waits of the last answer are shown"] = await page.js("document.querySelector('.voice-details').textContent.includes('Last answer: stt 640 ms, Brain 1300 ms, tts 520 ms, 2.5 s to the first sound.')")
    await page.js("window.__emit_live({type: 'transcript', who: 'user', text: 'what is my cpu temperature', final: true})")
    await page.js("window.__emit_live({type: 'ignored', text: 'thank you for watching', why: 'low confidence'})")
    await page.until("document.body.textContent.includes('ignored (low confidence): thank you for watching')", "the ignored utterance shown")
    await page.js("window.__emit_live({type: 'notice', text: 'OpenAI: the free quota or the balance is used up for now.'})")
    await page.until(f"{STATUS}.includes('used up for now')", "the notice on the status line")
    results[f"{t}: a transcript is shown as heard, an ignored utterance says why, a notice reaches the status line"] = await page.js("document.body.textContent.includes('what is my cpu temperature')")
    await page.js("window.__emit_live({type: 'interrupted'})")
    results[f"{t}: an interruption keeps the session open"] = await page.js(f"{TALK}.textContent === 'Stop talking'")
    await page.shot(f"voice-pipeline-{theme}")
    await page.js("window.__emit_live({type: 'status', status: 'idle', detail: ''})")
    await page.until(f"{TALK}.textContent === 'Talk'", "the session over")
    await page.js(f"{TALK}.click()")
    await page.until("window.__livesocks.length === 2", "the second socket")
    await page.js("window.__emit_live({type: 'status', status: 'error', detail: 'Pipeline voice cannot start. No speech-to-text provider is set: pick one in Settings -> Voice (Speech).'})")
    await page.until(f"{STATUS}.includes('Pipeline voice cannot start. No speech-to-text provider is set')", "the refusal on the status line")
    results[f"{t}: a pipeline that cannot start says what is missing on the status line"] = True
    lib.daemon("PUT", "/api/settings", {"voice": {"engine": "live"}})


async def lib_values(page, scope_expr, aria):
    sel = f"section[aria-label='Speech to text'] [data-provider=groq] .dd-trigger"
    return await lib.dd_values(page, sel)


async def main():
    results = {}
    async with Env("kagent-speech", SHOTS, settle=True) as env:
        # Once: no check of this suite depends on the theme or the size (factory.md section 11.6); the matrix of test-shell-web.py measures the page.
        await card(env, results, "dark", 1200, 820)
        await voice_view(env, results, "dark")
        # The one failing Test of the suite is a deliberate 502, which the browser logs.
        errors = [e for e in env.page.errors if not ("502" in e and "/api/voice/test/stt" in e)]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
