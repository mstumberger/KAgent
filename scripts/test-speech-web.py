#!/usr/bin/env python3
"""The card "Speech" of Settings -> Voice (voice-providers.md section 8) in headless Chrome against a mocked API, with a fake microphone.

The mock and the page driver are picker_web_lib.py; this suite adds the `/api/voice/providers` routes to it (its `ROUTES` hook) from the
real catalog file, so the page is checked against the shipped providers, not a copy. No provider is ever asked: the Test routes answer from
here. Checks: the providers of each kind in the order of the page (local, free, paid) with their links; the engine switch and the warning of
what the pipeline lacks; a pick is saved; the key form (the key is never in the page after it is stored, Remove); the model and voice pickers;
the address of the local server; each Test (the recording is 3 seconds of PCM, the sentence is played, the time is shown), a Test that fails
says the provider's sentence, and no Test runs by itself. Every wait is an `until`. Screenshots go to /tmp/kagent-speech-shots/. Run from the
repo root after a build of the current tree (KAGENT_DIST=<dir> names a build elsewhere)."""
import tempfile
import asyncio, json, sys
import picker_web_lib as lib
from picker_web_lib import Env, calls, dd_set, report

SHOTS = tempfile.gettempdir() + "/kagent-speech-shots"
CATALOG = json.load(open("crates/kagent-providers/src/voice/catalog.json"))["providers"]
ENGINES = json.load(open("crates/kagentd/src/speech/local/engines.json"))["engines"]
ENGINE_APIS = ("whisper", "piper")
CHECKSUM_NOTE = "No published checksum: KAgent records the SHA-256 of what it downloads and refuses a different file later."
ORDER = sorted(CATALOG, key=lambda e: (not e["local"], not e["free"]))
STATE = {"keys": set(), "fail": None, "local": {}, "gets": 0, "known": set(), "replaces": {"ggml-base.bin"}}
# The documented hosts of ElevenLabs (voice-providers.md section 10.3), as the daemon answers them.
REGIONS = [{"id": "", "host": "api.elevenlabs.io"}, {"id": "us", "host": "api.us.elevenlabs.io"}, {"id": "eu", "host": "api.eu.residency.elevenlabs.io"},
           {"id": "in", "host": "api.in.residency.elevenlabs.io"}, {"id": "sg", "host": "api.sg.residency.elevenlabs.io"}]
SET = {"stt": "No speech-to-text provider is set: pick one in Settings -> Voice (Speech).", "tts": "No text-to-speech provider is set: pick one in Settings -> Voice (Speech)."}


def voice_settings():
    s = json.loads(lib.daemon("GET", "/api/state")[1])["settings"]
    return s.get("voice") or {}


def pick(kind, v):
    p = v.get(f"{kind}Provider", "")
    entry = next((e for e in CATALOG if e["id"] == p and kind in e["kinds"]), None)
    missing = SET[kind]
    if entry and entry.get("api") in ENGINE_APIS:
        choice = (v.get("sttModel") if kind == "stt" else v.get("ttsVoice")) or (entry["sttModels"] if kind == "stt" else entry["voices"])[0]
        installed = STATE["local"].get((entry["api"], choice), {}).get("state") == "installed"
        missing = "" if installed else f"{entry['name']} ({choice}) is not installed: the owner installs it in Settings -> Voice (Speech)."
    elif entry:
        missing = ""
        if entry["base"] is None and not v.get(f"{kind}Url"):
            missing = f"{entry['name']} needs its address: type it in Settings -> Voice (Speech)."
        elif p not in STATE["keys"] and not entry["keyOptional"]:
            missing = f"{entry['name']} needs an API key: add it in Settings -> Voice."
        elif kind == "tts" and entry.get("voiceTyped") and not v.get("ttsVoice"):
            missing = f"{entry['name']} needs a voice id: type it in Settings -> Voice (Speech)."
    out = {"provider": p, "model": v.get(f"{kind}Model", ""), "url": v.get(f"{kind}Url", ""), "missing": missing}
    if kind == "tts":
        out["voice"] = v.get("ttsVoice", "")
    return out


def local_view(v):
    """`GET /api/voice/local` from the real engines.json: a download becomes installed after two looks."""
    STATE["gets"] += 1
    engines = []
    for e in ENGINES:
        choices = []
        for c in e["choices"]:
            st = STATE["local"].get((e["id"], c["id"]), {"state": "notInstalled"})
            if st["state"] == "downloading" and STATE["gets"] > 2:
                st = STATE["local"][(e["id"], c["id"])] = {"state": "installed"}
                STATE["known"].add((e["id"], c["id"]))
            files = [{"name": f["name"], "url": e["repository"] + c.get("path", "") + f["name"], "host": "huggingface.co", "documented": f["documented"], "maxBytes": f["maxBytes"], "sha256": f["sha256"], "known": None, "replaces": f["name"] in STATE["replaces"]} for f in c["files"]]
            choices.append({"id": c["id"], "licence": c["licence"], "files": files, "installed": st["state"] == "installed", "fingerprint": (e["id"], c["id"]) in STATE["known"], "state": st["state"], "progress": st.get("progress"), "error": None, "inOldFolder": st.get("inOldFolder")})
        path = v.get("whisperProgram" if e["id"] == "whisper" else "piperProgram", "")
        engines.append({"id": e["id"], "provider": e["provider"], "name": e["name"], "program": {"what": e["program"], "path": path, "install": e["install"], "ok": bool(path), "why": ""}, "projectUrl": e["projectUrl"], "licence": e["licence"], "choices": choices})
    return {"engines": engines, "checksumNote": CHECKSUM_NOTE, "sandbox": {"ok": True, "why": ""}}


def route(method, path, body):
    if path == "/api/state" and method == "GET":
        # The mock gives every window a live model; the voice view of the pipeline is checked with none.
        status, data, _ = lib.daemon("GET", "/api/state")
        state = json.loads(data)
        state["settings"]["liveModel"] = ""
        state["chatModelValid"] = True
        return status, state
    if not path.startswith("/api/voice/") or path in ("/api/voice/listen-start", "/api/voice/listen-marker", "/api/voice/levels", "/api/voice/demo"):
        return None
    v = voice_settings()
    if path == "/api/voice/local" and method == "GET":
        return 200, local_view(v)
    if path.startswith("/api/voice/local/") and path.endswith("/install") and method == "POST":
        engine = path.split("/")[4]
        lib.CALLS.append(f"POST {path} choice={body.get('choice')} licenceAccepted={body.get('licenceAccepted')}")
        if not body.get("licenceAccepted"):
            return 400, {"error": {"code": "invalid_input", "message": "tick the licences (licenceAccepted: true)"}}
        STATE["local"][(engine, body["choice"])] = {"state": "downloading", "progress": 0.4}
        STATE["gets"] = 0
        return 202, local_view(v)
    if path.startswith("/api/voice/local/") and method == "DELETE":
        _, _, _, _, engine, cid = path.split("/")
        lib.CALLS.append(f"DELETE {path}" + (f"?{lib.QUERY['v']}" if lib.QUERY["v"] else ""))
        STATE["local"].pop((engine, cid), None)
        if lib.QUERY["v"] == "forgetFingerprint=true":
            STATE["known"].discard((engine, cid))
        return 200, dict(local_view(v), freedBytes=1000)
    if path == "/api/voice/providers" and method == "GET":
        providers = [dict(e, hasKey=e["id"] in STATE["keys"]) for e in ORDER]
        return 200, {"providers": providers, "stt": pick("stt", v), "tts": pick("tts", v), "engine": v.get("engine", "live"),
                     "usage": [{"id": "local", "name": "x", "today": 3, "month": 9, "models": []}, {"id": "groq", "name": "Groq", "today": 2, "month": 7, "models": []}],
                     "elevenlabs": {"region": v.get("elevenlabsRegion", ""), "regions": REGIONS}}
    if path.startswith("/api/voice/providers/") and path.endswith("/key"):
        pid = path.split("/")[4]
        lib.CALLS.append(f"{method} {path} len={len((body or {}).get('key', ''))}")
        if method == "PUT":
            STATE["keys"].add(pid)
        else:
            STATE["keys"].discard(pid)
        return 200, {"id": pid, "hasKey": method == "PUT"}
    if path == "/api/voice/test/stt" and method == "POST":
        lib.CALLS.append(f"POST {path} audio={len(body['audio'])} rate={body['rate']}")
        if STATE["fail"]:
            return 502, {"error": {"code": "speech_failed", "message": STATE["fail"]}}
        return 200, {"text": "open the browser", "language": "en", "seconds": 3.0, "lowConfidence": False, "tookMs": 640, "provider": "Groq", "model": "whisper-large-v3-turbo"}
    if path == "/api/voice/test/tts" and method == "POST":
        lib.CALLS.append(f"POST {path}")
        import base64
        pcm = b"".join(int(8000 * __import__("math").sin(i * 0.05)).to_bytes(2, "little", signed=True) for i in range(2400))
        return 200, {"audio": base64.b64encode(pcm).decode(), "rate": 24000, "sentence": "This is KAgent. Can you hear me?", "tookMs": 520, "provider": "OpenAI", "model": "tts-1", "voice": "alloy"}
    return None


lib.ROUTES.append(route)
HASH = "&view=settings&section=voice"
BLOCK = lambda kind: f"document.querySelector('section[aria-label={json.dumps('Speech to text' if kind == 'stt' else 'Text to speech')}]')"
PROV = lambda kind, pid: f"{BLOCK(kind)}.querySelector('[data-provider={json.dumps(pid)}]')"
RADIO = lambda kind, pid: f"{PROV(kind, pid)}.querySelector('[role=radio]')"

def saved():
    return voice_settings()


async def pick_radio(page, expr, what):
    """Click a radio until it is checked: the card is drawn again when the providers are read, and a click on the old element is lost."""
    for _ in range(8):
        await page.js(f"{expr}.click()")
        await asyncio.sleep(0.3)
        if await page.js(f"{expr}.getAttribute('aria-checked') === 'true'"):
            return
    raise RuntimeError(f"not picked: {what}; console: {page.errors[-3:]}; calls: {calls()[-4:]}")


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
    results[f"{t}: Pipeline voice is saved and the warning names what is missing"] = saved().get("engine") == "pipeline" and await page.js("document.body.textContent.includes('No speech-to-text provider is set') && document.body.textContent.includes('slower')")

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
    async with Env("kagent-speech", SHOTS) as env:
        for theme in ("dark", "light"):
            await card(env, results, theme, 1200, 820)
        await card(env, results, "dark", 700, 500)
        for theme in ("dark", "light"):
            await voice_view(env, results, theme)
        # The one failing Test of the suite is a deliberate 502, which the browser logs.
        errors = [e for e in env.page.errors if not ("502" in e and "/api/voice/test/stt" in e)]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
