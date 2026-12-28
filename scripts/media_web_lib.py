"""Shared data, the mock routes and page helpers of the media suites (moved from test-media-web.py)."""
import tempfile
import asyncio, base64, json, os, struct, zlib
import picker_web_lib as lib

SHOTS = tempfile.gettempdir() + "/kagent-media-shots"
HASH = "&view=settings&section=models"
HASH_SETTINGS = "&view=settings&section=model-settings"
HASH_MEDIA = "&view=settings&section=model-media"


def png(w, h, rgb):
    row = b"\x00" + bytes(rgb) * w
    chunk = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(row * h)) + chunk(b"IEND", b"")


def wav(seconds=1.0, rate=8000):
    pcm = b"\x00\x00" * int(rate * seconds)
    return b"RIFF" + struct.pack("<I", 36 + len(pcm)) + b"WAVEfmt " + struct.pack("<IHHIIHH", 16, 1, 1, rate, rate * 2, 2, 16) + b"data" + struct.pack("<I", len(pcm)) + pcm


FILES = {"img1": (png(640, 400, (200, 40, 40)), "image/png"), "img2": (png(300, 300, (40, 60, 200)), "image/png"), "aud1": (wav(), "audio/wav")}
METAS = {
    "img1": {"id": "img1", "kind": "image", "mime": "image/png", "bytes": 1000, "width": 640, "height": 400, "madeBy": {"provider": "pictures", "model": "flux"}, "prompt": "a red fox at dusk", "at": "2026-11-29T10:00:00+01:00"},
    "img2": {"id": "img2", "kind": "image", "mime": "image/png", "bytes": 900, "width": 300, "height": 300, "madeBy": {"provider": "pictures", "model": "flux"}, "prompt": "a red fox at dusk", "at": "2026-11-29T10:00:00+01:00"},
    "aud1": {"id": "aud1", "kind": "audio", "mime": "audio/wav", "bytes": 16044, "seconds": 1.0, "madeBy": {"provider": "local", "model": "kokoro"}, "prompt": "Hello there.", "at": "2026-11-29T10:01:00+01:00"},
}
RESULT = "made 2 images, shown to the owner.\n::artifact{id=\"img1\" kind=\"image\" w=\"640\" h=\"400\"}\n::artifact{id=\"img2\" kind=\"image\" w=\"300\" h=\"300\"}"
SPEECH = "made speech of 1.0 s, shown to the owner.\n::artifact{id=\"aud1\" kind=\"audio\" s=\"1.0\"}"
HISTORY = [
    {"role": "user", "content": "Draw a fox, then say hello."},
    {"role": "assistant", "content": "", "toolCalls": [{"id": "c1", "name": "create_image", "input": {"prompt": "a red fox at dusk", "n": 2}}]},
    {"role": "tool", "content": RESULT, "toolName": "create_image", "toolCallId": "c1"},
    {"role": "assistant", "content": "", "toolCalls": [{"id": "c2", "name": "create_audio", "input": {"text": "Hello there."}}]},
    {"role": "tool", "content": SPEECH, "toolName": "create_audio", "toolCallId": "c2"},
    {"role": "assistant", "content": "Here are the pictures and the speech."},
]
APPROVAL = {"kind": "tool", "requestId": "r1", "sessionId": "s1", "callId": "c9", "tool": "create_image", "input": {"prompt": "a lighthouse at dusk", "n": 2},
            "summary": "make 2 pictures with flux (Pictures), estimated 0.08 USD for 2 pictures; the prompt goes to Pictures: \"a lighthouse at dusk\"", "reason": "asks the first time in a conversation", "risk": "medium",
            "privileged": False, "destructive": False, "canRemember": True, "ruleKey": "create_image pictures::flux",
            "preview": "Provider: Pictures (pictures)\nModel: flux\nEstimate: estimated 0.08 USD for 2 pictures.\nBudget left: 1.92 USD today, 19.92 USD this month\nPrompt:\na lighthouse at dusk"}
STATE = {"puts": [], "telegram": [], "uploads": 0, "media_puts": [], "recipe_calls": []}
BUDGET = {"budgets": [
    {"currency": "USD", "day": {"limit": "2.00", "spent": "0.08", "left": "1.92", "estimated": "0.08", "over": False}, "month": {"limit": "20.00", "spent": "18.40", "left": "1.60", "estimated": "0.00", "over": False}, "spentToday": "0.08", "spentMonth": "18.40"},
    {"currency": "EUR", "day": None, "month": {"limit": "5.00", "spent": "5.20", "left": "0.00", "estimated": "5.20", "over": True}, "spentToday": "0.00", "spentMonth": "5.20"},
    {"currency": "GBP", "day": None, "month": None, "spentToday": "0.10", "spentMonth": "0.10"}],
    "unpriced": {"today": 1, "month": 2}, "day": "2026-12-04", "month": "2026-12"}
ICON = {"tool": "create_image", "model": "", "settings": {"size": "1024x1024", "n": 2}, "template": "A flat icon of {{subject}} in {{style}}",
        "variables": [{"name": "subject", "description": "what it shows", "required": True, "default": ""}, {"name": "style", "description": "", "required": False, "default": "blue"}]}
RECIPES = [
    {"name": "flat-icon", "description": "A flat icon for a project", "source": "user", "enabled": True, "shadowed": False, "recipe": ICON, "problem": None},
    {"name": "from-elsewhere", "description": "imported", "source": "imported", "enabled": False, "shadowed": False, "recipe": ICON, "problem": None},
    {"name": "broken-one", "description": "", "source": "user", "enabled": True, "shadowed": False, "recipe": None, "problem": "the recipe block is not valid: unknown field `price`"}]


def config(**kw):
    base = {"enabled": True, "contextWindow": 128000, "maxOutputTokens": 8192, "supportsToolCall": True, "supportsImage": False, "reasoningLevels": [], "reasoningPatches": {},
            "supportsLive": False, "liveProtocol": None, "requestPatch": {}, "roles": ["chat"]}
    return {**base, **kw}


def caps(inp=("text",), out=("text",)):
    return {"input": list(inp), "output": list(out), "tools": False, "reasoning": False}


def row(mid, roles, effective, from_in="rules", from_out="rules", owner=None, image=False):
    c = config(supportsImage=image)
    return {"id": mid, "name": "", "enabled": True, "roles": roles, "smart": True, "apiType": None, "effectiveApiType": "openai-chat-completions", "config": {}, "inherited": c, "effective": c,
            "capabilities": owner or {}, "effectiveCapabilities": effective, "inheritedCapabilities": effective if not owner else caps(), "capabilitiesFrom": {"input": from_in, "output": from_out}, "rolesPinned": False}


def provider(models):
    return {"id": "pictures", "name": "Pictures", "templateId": "custom", "enabled": True, "local": False, "tightestLimit": None, "api": {"type": "openai-chat-completions", "baseUrl": "https://pictures.example/v1", "headers": {}},
            "apiKeyMasked": "sk-...abcd", "hasKey": True, "models": models, "modelsFetchedAt": None, "lastError": ""}


def view(mid, image=False):
    m = lib.model("pictures", "Pictures", mid)
    m["makes"] = ["image"] if image else ["text"]
    m["accepts"] = ["text"]
    return m


def fresh():
    STATE["recipes"] = json.loads(json.dumps(RECIPES))
    STATE["media_puts"], STATE["recipe_calls"] = [], []
    # The daemon behind the mock is a real one with its own settings: they start empty for each check.
    lib.daemon("PUT", "/api/settings", {"media": {"budgets": {c: None for c in ("USD", "EUR", "GBP")}, "speechPrices": {"tts:openai": None, "stt:openai": None}}, "voice": {"ttsProvider": "", "sttProvider": ""}})
    STATE["providers"] = [provider([row("llama", ["chat"], caps()), dict(row("flux", ["image"], caps(("text",), ("image",)), "list", "list"), details={"kind": "chat", "free": False, "gated": False, "imagePrice": 0.04}), row("sd-local", ["chat"], caps())])]
    STATE["puts"], STATE["telegram"], STATE["uploads"] = [], [], 0


def route(method, path, body):
    if path == "/api/settings" and method == "PUT" and set(body or {}) == {"imageModel"}:
        # The daemon behind the mock has no provider "pictures", so it would refuse the pick (a console error of the browser): the mock takes it.
        lib.SETTING_PUTS.append(json.dumps(body))
        return 200, json.loads(lib.daemon("GET", "/api/state")[1])["settings"]
    if path == "/api/settings" and method == "PUT" and "media" in (body or {}):
        STATE["media_puts"].append(body)
        return None
    if path == "/api/media/budget" and method == "GET":
        return 200, BUDGET
    if path == "/api/media/recipes" and method == "GET":
        return 200, {"recipes": STATE["recipes"]}
    if path.startswith("/api/media/recipes"):
        STATE["recipe_calls"].append((method, path, body))
        return (204, {}) if method == "DELETE" else (200, {"name": (body or {}).get("name", path.rsplit("/", 1)[-1])})
    if path == "/api/providers" and method == "GET":
        return 200, {"providers": STATE["providers"]}
    if path == "/api/providers/pictures" and method == "PUT":
        STATE["puts"].append(body)
        return 200, STATE["providers"][0]
    if path == "/api/models" and method == "GET":
        chat = [view("llama"), view("sd-local")]
        return 200, {"chat": chat, "fast": chat, "vision": [], "live": [], "image": [view("flux", True)], "routes": []}
    if path == "/api/telegram" and method == "GET":
        return 200, {"enabled": True, "configured": True, "status": "polling", "paired": True, "botUsername": "kagent_bot", "chatId": 7, "pendingCode": None, "lastError": None, "pairedAt": None}
    if path.startswith("/api/sessions/s1/artifacts"):
        rest = path[len("/api/sessions/s1/artifacts"):].strip("/").split("/")
        if method == "POST" and rest == [""]:
            STATE["uploads"] += 1
            return 200, {"id": "up1", "kind": "audio", "mime": "audio/wav", "bytes": 16044, "seconds": 1.0, "madeBy": {"provider": "upload", "model": ""}, "at": "2026-11-29T10:02:00+01:00", "name": "note.wav"}
        if method == "POST" and len(rest) == 2 and rest[1] == "telegram":
            STATE["telegram"].append(rest[0])
            return 200, {"sent": True, "as": "photo"}
        if method == "GET" and len(rest) == 2 and rest[1] == "meta" and rest[0] in METAS:
            return 200, METAS[rest[0]]
        if method == "GET" and len(rest) == 1 and rest[0] in FILES:
            return 200, FILES[rest[0]][0], FILES[rest[0]][1]
    return None

CFG = dict(sessions={"s1": {"title": "Pictures", "updatedAt": "2026-11-29T09:00:00Z"}}, messages={"s1": HISTORY})
ROW = "[...document.querySelectorAll('.mc-model')].map(x => x.dataset.ref)"
CHIP = "[...document.querySelectorAll('.mc-chip')].map(c => c.dataset.chip)"


async def type_in(page, sel, text):
    """Set a React-controlled field the way a user's typing does."""
    await page.js(f"(() => {{ const i = document.querySelector({json.dumps(sel)}); i.focus(); const proto = i.tagName === 'TEXTAREA' ? HTMLTextAreaElement : HTMLInputElement; "
                  f"Object.getOwnPropertyDescriptor(proto.prototype, 'value').set.call(i, {json.dumps(text)}); i.dispatchEvent(new Event('input', {{bubbles: true}})); }})()")


def button(label, scope="document"):
    return f"[...{scope}.querySelectorAll('button')].find(b => b.textContent.trim() === {json.dumps(label)})"
