"""Shared data, the mock routes and page helpers of the speech suites (moved from test-speech-web.py)."""
import tempfile
import asyncio, json
import picker_web_lib as lib
from picker_web_lib import calls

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

HASH = "&view=settings&section=speech"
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
