#!/usr/bin/env python3
"""X1 to X4 (docs/specs/media.md) in headless Chrome against a mocked API: the capabilities switches of the model dialog, the chooser's
"Makes images" chip and the image job of the Defaults card, an image card with its full view, an audio card with its player, Save and
Send to Telegram, the approval card that names the provider and the model, and the audio file of the composer.

The mock and the page driver are picker_web_lib.py; this suite adds the providers, the models, the artifacts and Telegram to it (its `ROUTES`
hook). Every wait is an `until`. Dark and light at 1200x820 and 340x460; screenshots go to /tmp/kagent-media-shots/. Run from the repo root
after a build of web/ (KAGENT_DIST=<dir> names a build elsewhere)."""
import asyncio, base64, json, struct, sys, zlib
import picker_web_lib as lib
from picker_web_lib import Env, calls, report, setting_puts

SHOTS = "/tmp/kagent-media-shots"
HASH = "&view=settings&section=models"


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
            "summary": "make 2 pictures with flux (Pictures), about $0.08; the prompt goes to Pictures: \"a lighthouse at dusk\"", "reason": "asks the first time in a conversation", "risk": "medium",
            "privileged": False, "destructive": False, "canRemember": True, "ruleKey": "create_image pictures::flux",
            "preview": "Provider: Pictures (pictures)\nModel: flux\nEstimate: about $0.08 for 2 pictures.\nPrompt:\na lighthouse at dusk"}
STATE = {"puts": [], "telegram": [], "uploads": 0}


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
    STATE["providers"] = [provider([row("llama", ["chat"], caps()), row("flux", ["image"], caps(("text",), ("image",)), "list", "list"), row("sd-local", ["chat"], caps())])]
    STATE["puts"], STATE["telegram"], STATE["uploads"] = [], [], 0


def route(method, path, body):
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


lib.ROUTES.append(route)
CFG = dict(sessions={"s1": {"title": "Pictures", "updatedAt": "2026-11-29T09:00:00Z"}}, messages={"s1": HISTORY})
ROW = "[...document.querySelectorAll('.mc-model')].map(x => x.dataset.ref)"
CHIP = "[...document.querySelectorAll('.mc-chip')].map(c => c.dataset.chip)"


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
    await page.js("document.querySelector('button.primary[type=submit]').click()")
    await page.until("document.querySelector('.md-form') === null", "the dialog closed by Save")
    m = STATE["puts"][-1]["models"][0]
    results[f"{t}: Save sends the changed outputs as the owner's capabilities"] = m.get("capabilities") == {"output": ["image", "audio"]}
    results[f"{t}: and no roles, which would pin the model's jobs"] = "roles" not in m
    # A chat model made to make images.
    await page.js("[...document.querySelectorAll('button')].find(b => b.getAttribute('aria-label') === 'Edit sd-local').click()")
    await page.until("!!document.querySelector('.md-form')", "the dialog of sd-local")
    results[f"{t}: a model that says nothing is text to text, and no tag says it comes from a list"] = await page.js(state("Makes")) == [True, False, False, False] and await page.js("document.querySelectorAll('.md-caps .md-tag').length") == 0
    await page.js(f"{group('Makes')}.querySelectorAll('input[type=checkbox], [role=switch]')[1].click()")
    await page.js("document.querySelector('button.primary[type=submit]').click()")
    await page.until("document.querySelector('.md-form') === null", "the dialog of sd-local closed")
    results[f"{t}: images switched on is saved against what the id says (text and image out)"] = STATE["puts"][-1]["models"][0].get("capabilities") == {"output": ["text", "image"]}
    # Nothing changed: nothing about capabilities or roles is sent.
    await page.js("[...document.querySelectorAll('button')].find(b => b.getAttribute('aria-label') === 'Edit llama').click()")
    await page.until("!!document.querySelector('.md-form')", "the dialog of llama")
    await page.js("document.querySelector('button.primary[type=submit]').click()")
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
    await page.js("document.querySelector('.mc-trigger[aria-label=\"Image model\"]').click()")
    await page.until("!!document.querySelector('.mc-pop .mc')", "the Image model chooser")
    results[f"{t}: it offers the models that make images, and only those"] = await page.js("document.querySelector('.mc-provider[data-provider=pictures]').click() || true") and await page.js(ROW) == ["pictures::flux"]
    results[f"{t}: the chooser of the image job has the chip Makes images"] = "makes-images" in await page.js(CHIP)
    await page.shot(f"image-chooser-{theme}-{w}x{h}")
    await page.js("document.querySelector('.mc-chip[data-chip=makes-images]').click()")
    results[f"{t}: the chip keeps the models that make images"] = await page.js(ROW) == ["pictures::flux"]
    await page.js("[...document.querySelectorAll('.mc-model')][0].click()")
    await asyncio.sleep(0.4)
    results[f"{t}: a pick saves imageModel"] = any('"imageModel": "pictures::flux"' in p for p in setting_puts())
    await page.js("document.querySelector('.mc-trigger[aria-label=\"Fast\"]').click()")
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
    await page.js("document.querySelector('.tool-card .tool-head').click()")
    await page.until("!!document.querySelector('.tool-body')", "the output of the tool call")
    results[f"{t}: the marker lines are not shown as text of the output"] = await page.js("!document.querySelector('.tool-body').textContent.includes('::artifact')") and await page.js("document.querySelector('.tool-body').textContent.startsWith('made 2 images, shown to the owner.')")
    results[f"{t}: a card says what made it and the prompt"] = await page.js("document.querySelector('.artifact .artifact-made').textContent") == "Made by flux / pictures - a red fox at dusk"
    await page.shot(f"cards-{theme}-{w}x{h}")
    # --- the full view
    await page.js("document.querySelector('.artifact-image').click()")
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
    results[f"{t}: the approval card names the provider, the model, the estimate and the prompt"] = bool(approval) and "flux (Pictures)" in approval["title"] and "about $0.08" in approval["title"] and "Provider: Pictures (pictures)" in approval["preview"] and "a lighthouse at dusk" in approval["preview"]
    results[f"{t}: and offers This session (for this conversation)"] = await page.js("[...document.querySelectorAll('.approval-card button')].some(b => b.textContent === 'This session')")
    await page.shot(f"approval-{theme}-{w}x{h}")
    results[f"{t}: nothing overflows sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth + 1")


async def composer_checks(env, results, theme):
    page = env.page
    t = f"{theme} composer"
    fresh()
    open("/tmp/kagent-media-note.wav", "wb").write(wav())
    await env.open(theme, ready=".bubble", **CFG)
    results[f"{t}: the composer has a button for an audio file, beside the one for images"] = await page.js("(() => { const b = document.querySelector('button[aria-label=\"Attach an audio file\"]'); const f = [...document.querySelectorAll('input[type=file]')]; return !!b && f.length === 2 && f[0].accept === 'image/png,image/jpeg,image/webp' && f[1].accept.includes('audio/wav'); })()")
    doc = await page.send("DOM.getDocument")
    node = await page.send("DOM.querySelector", nodeId=doc["root"]["nodeId"], selector="input[aria-label='Attach audio files']")
    await page.send("DOM.setFileInputFiles", files=["/tmp/kagent-media-note.wav"], nodeId=node["nodeId"])
    await page.until("document.querySelector('.cmd input').value.includes('[audio file up1')", "the audio line in the composer")
    results[f"{t}: a chosen audio file is uploaded as an artifact and the message names its id"] = STATE["uploads"] == 1 and await page.js("document.querySelector('.cmd input').value") == "[audio file up1, 1.0 s: note.wav]"


async def main():
    results = {}
    async with Env("kagent-media", SHOTS) as env:
        for w, h in ((1200, 820), (340, 460)):
            await env.size(w, h)
            for theme in ("dark", "light"):
                if w == 1200:
                    await dialog_checks(env, results, theme)
                    await composer_checks(env, results, theme)
                await defaults_checks(env, results, theme, w, h)
                await cards_checks(env, results, theme, w, h)
        errors = list(env.page.errors)
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
