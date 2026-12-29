#!/usr/bin/env python3
"""O1 and O2: the "Text from images (OCR)" card of the Local models page and the "read locally" label of a message, in headless
Chrome against a mocked API (ocr.md section 10).

The mock and the page driver are picker_web_lib.py (the OCR routes are added here with ROUTES). Checks: every state of the OCRia row
(not installed with the licence and the checkbox that gates Install, downloading, installing, failed, installed with its licence
text and Remove), Tesseract installed or not and the language data, the engine and images selects and what they save, Try it with a
generated picture, the event that refreshes the card, and the label on a message. Nothing is installed by a page load. Dark and light
at 1200x820 and 700x500; screenshots go to /tmp/kagent-ocr-shots/. Run from the repo root after a build of the current tree
(KAGENT_DIST=<dir> names a build elsewhere, so the owner's web/dist is left alone)."""
import tempfile
import asyncio, base64, json, struct, sys, zlib
import picker_web_lib as lib
from picker_web_lib import Env, calls, dd_set, dd_values, report
from library_web_lib import build

SHOTS = tempfile.gettempdir() + "/kagent-ocr-shots"
SUMMARY = "OCRia-nano-1 is not open source: it is free for personal use and research, and for commercial use only under 2 million USD of revenue and funding; anything that competes with LlamaParse is excluded; its output may not train another model; the publisher may restrict it later. KAgent downloads it from the publisher when you click, and never bundles it."
STATE = {}


def view(**over):
    v = {"engine": "auto", "images": "picture", "canRead": False,
         "ocria": {"state": "notInstalled", "installed": False, "step": None, "progress": None, "error": None, "sizeMb": None, "licence": None, "licenceSummary": SUMMARY, "licenceUrl": "https://huggingface.co/llamaindex/OCRia-nano-1", "name": "ocria-nano"},
         "tesseract": {"installed": True, "version": "5.5.0", "slv": False, "slvInSystem": False, "tessdata": {"state": "notInstalled", "progress": None, "error": None, "installed": False, "sizeMb": 21}}}
    for k, val in over.items():
        if isinstance(val, dict) and isinstance(v.get(k), dict):
            v[k].update(val)
        else:
            v[k] = val
    return v


LICENCE_TEXT = "OCRia-nano-1 Model License\n<b>bold</b> **not markdown** <script>window.__licence_ran = true</script>\nAttachment A"


def route(method, path, body):
    if path == "/api/settings" and method == "PUT" and any(k in (body or {}) for k in ("vision", "ocr")):
        lib.CALLS.append(f"PUT /api/settings {json.dumps(body)}")
        return None
    if path == "/api/ocr" and method == "GET":
        return 200, STATE["view"]
    if path == "/api/ocr/install" and method == "POST":
        lib.CALLS.append(f"POST /api/ocr/install {json.dumps(body)}")
        if body.get("what") == "ocria" and body.get("licenceAccepted") is not True:
            return 400, {"error": {"code": "invalid_input", "message": "licence"}}
        return 202, {"what": body.get("what")}
    if path == "/api/ocr/licence" and method == "GET":
        lib.CALLS.append("GET /api/ocr/licence")
        if STATE.get("licence_fails"):
            return 502, {"error": {"code": "ocr_failed", "message": "the licence could not be fetched (the Hub could not be reached): read it on the model page"}}
        return 200, {"text": LICENCE_TEXT, "source": "huggingface"}
    if path.startswith("/api/ocr/") and method == "DELETE":
        lib.CALLS.append(f"DELETE {path}")
        return 204, b""
    if path == "/api/ocr/read" and method == "POST":
        lib.CALLS.append("POST /api/ocr/read")
        return 200, {"text": "Kdo je včeraj kuhal čaj", "plain": "Kdo je včeraj kuhal čaj", "engine": "tesseract", "ms": 412, "lines": [], "lowConfidence": True, "note": "read again with Tesseract because the text looks Slovenian"}
    return None


lib.ROUTES.append(route)


def png(w, h, rgb):
    row = b"\x00" + bytes(rgb) * w
    chunk = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(row * h)) + chunk(b"IEND", b"")


B64 = base64.b64encode(png(320, 200, (200, 40, 40))).decode()
CARD = "document.querySelector('.ocr-card')"
BTN = lambda text: f"[...{CARD}.querySelectorAll('button')].find(b => b.textContent === {json.dumps(text)})"


async def main():
    results = {}
    async with Env("kagent-ocr", SHOTS) as env:
        page = env.page

        async def show(theme, name, v, w=1200, h=820, **cfg):
            STATE["view"] = v
            await env.size(w, h)
            await env.open(theme, ready=".ocr-card", hash="&view=settings&section=ocr", local=build(), **cfg)
            await page.js("document.querySelector('.ocr-card').closest('.ui-card').scrollIntoView({block: 'start'})")
            await asyncio.sleep(0.2)
            await page.shot(f"{name}-{theme}-{w}x{h}")

        for theme in ("dark", "light"):
            # ---- nothing installed: the licence first, Install gated by the checkbox, nothing downloaded by itself
            await show(theme, "none", view())
            t = f"{theme}/not installed"
            results[f"{t}: the card is on the Local models page and says OCRia is not installed"] = await page.js(f"document.body.textContent.includes('Text from images (OCR)') && {CARD}.dataset.state === 'notInstalled' && {CARD}.textContent.includes('Not installed')")
            results[f"{t}: the licence summary and the link to the model page are shown before any download"] = await page.js(f"(() => {{ const l = {CARD}.querySelector('.ocr-licence'); const a = l.querySelector('a'); return l.textContent.includes('is not open source') && l.textContent.includes('never bundles it') && a.href === 'https://huggingface.co/llamaindex/OCRia-nano-1'; }})()")
            results[f"{t}: Install is disabled until I have read the licence is ticked, and says why"] = await page.js(f"(() => {{ const b = {BTN('Install')}; return b.disabled && b.title.includes('Read the licence'); }})()")
            results[f"{t}: a page load installs nothing"] = not any("/api/ocr/install" in c for c in calls())
            results[f"{t}: a page load does not fetch the full licence"] = not any("/api/ocr/licence" in c for c in calls())
            results[f"{t}: the button Show the full licence is there"] = await page.js(f"!!{BTN('Show the full licence')} && !{CARD}.querySelector('.ocr-licence-full')")
            await page.js(f"{BTN('Show the full licence')}.click()")
            await page.until(f"!!{CARD}.querySelector('.ocr-licence-full')", "the full licence")
            results[f"{t}: the click fetches it once, and shows the text as plain text"] = calls().count("GET /api/ocr/licence") == 1 and await page.js(f"(() => {{ const p = {CARD}.querySelector('.ocr-licence-full'); return p.tagName === 'PRE' && p.textContent.includes('<b>bold</b> **not markdown** <script>') && p.querySelector('b, script, strong') === null && !window.__licence_ran; }})()")
            results[f"{t}: the full licence stays inside the card (no horizontal scroll)"] = await page.js(f"document.documentElement.scrollWidth <= window.innerWidth + 1 && (() => {{ const r = {CARD}.querySelector('.ocr-licence-full').getBoundingClientRect(); return r.right <= window.innerWidth; }})()")
            await page.shot(f"licence-{theme}")
            STATE["licence_fails"] = True
            await page.js(f"{BTN('Show the full licence')}.click()")
            await page.until(f"!!{CARD}.querySelector('.ocr-licence .ocr-error')", "the licence error")
            results[f"{t}: a failed fetch says so and keeps the link to the model page"] = await page.js(f"(() => {{ const l = {CARD}.querySelector('.ocr-licence'); return l.querySelector('.ocr-error').textContent.includes('model page') && !!l.querySelector('a'); }})()")
            STATE["licence_fails"] = False
            await page.js(f"{CARD}.querySelector('.ocr-accept input').click()")
            await page.until(f"!{BTN('Install')}.disabled", "Install enabled after the box")
            results[f"{t}: the box enables Install"] = True
            await page.js(f"{BTN('Install')}.click()")
            await page.until("true", "wait")
            await asyncio.sleep(0.5)
            results[f"{t}: Install posts ocria with licenceAccepted true"] = 'POST /api/ocr/install {"what": "ocria", "licenceAccepted": true}' in calls()
            results[f"{t}: Tesseract is shown as installed on this system with its version and no Slovenian data yet"] = await page.js(f"{CARD}.textContent.includes('Installed on this system: yes (5.5.0)') && {CARD}.textContent.includes('Slovenian language data') && !!{BTN('Download')}")
            results[f"{t}: images and Try it are off with the reason while nothing is installed"] = await page.js(f"{CARD}.textContent.includes('Install an engine above first') && {BTN('Try it')}.disabled")
            await page.js(f"{BTN('Download')}.click()")
            await asyncio.sleep(0.5)
            results[f"{t}: Download of the language data posts tessdata without a licence flag"] = 'POST /api/ocr/install {"what": "tessdata"}' in calls()

            # ---- Tesseract missing, language data found in the system
            await show(theme, "no-tess", view(tesseract={"installed": False, "version": None}))
            t = f"{theme}/no Tesseract"
            results[f"{t}: it says it is not installed and that the owner installs it, KAgent does not"] = await page.js(f"{CARD}.textContent.includes('Installed on this system: no') && {CARD}.textContent.includes('KAgent does not install it') && !{BTN('Download')}")
            await show(theme, "slv-system", view(tesseract={"slv": True, "slvInSystem": True}))
            results[f"{theme}/system data: Slovenian data found in the system has nothing to download"] = await page.js(f"{CARD}.textContent.includes('Found in the system') && !{BTN('Download')}")

            # ---- the files are in the old folder: the Move brings them, no Install or Download (models-folder.md section 13)
            old_m, old_t = "/old/<b>place</b>/ocr/models/ocria-nano/det.onnx", "/old/place/ocr/tessdata/eng.traineddata"
            tess = dict(view()["tesseract"]["tessdata"], inOldFolder=old_t)
            before = len(calls())
            await show(theme, "old-folder", view(ocria={"inOldFolder": old_m}, tesseract={"tessdata": tess}))
            t = f"{theme}/old folder"
            results[f"{t}: both rows say the Move brings them, with the path as text and a link to the Move"] = await page.js(f"""(() => {{ const n = [...{CARD}.querySelectorAll('.lm-in-old-folder')];
                return n.length === 2 && n.every(x => x.textContent.includes('in the old folder: Move brings it (nothing is downloaded)') && x.querySelector('a').getAttribute('href').includes('section=local-models'))
                  && n[0].querySelector('code').textContent === {json.dumps(old_m)} && !n[0].querySelector('code b') && n[1].querySelector('code').textContent === {json.dumps(old_t)}; }})()""")
            results[f"{t}: no Install, no licence tick and no Download is offered"] = await page.js(f"!{BTN('Install')} && !{CARD}.querySelector('.ocr-accept') && !{BTN('Download')}")
            results[f"{t}: nothing was posted"] = not any("/api/ocr/install" in c for c in calls()[before:])

            # ---- downloading, installing, failed
            await show(theme, "downloading", view(ocria={"state": "downloading", "progress": 0.42}))
            t = f"{theme}/downloading"
            results[f"{t}: a progress bar at 42 and no Install button"] = await page.js(f"{CARD}.querySelector('[role=progressbar]').getAttribute('aria-valuenow') === '42' && !{BTN('Install')} && {CARD}.textContent.includes('Downloading')")
            await show(theme, "installing", view(ocria={"state": "installing", "step": "Downloading the model"}))
            results[f"{theme}/installing: the step is named"] = await page.js(f"{CARD}.textContent.includes('Downloading the model...') && !{BTN('Install')}")
            await show(theme, "failed", view(ocria={"state": "failed", "error": "det.onnx did not match its checksum: the model package was removed"}))
            results[f"{theme}/failed: the reason is shown with Try again"] = await page.js(f"{CARD}.textContent.includes('det.onnx did not match its checksum') && !!{BTN('Try again')}")

            # ---- installed: size, licence text, the offer, the selects, Remove, Try it
            installed = view(canRead=True, ocria={"state": "installed", "installed": True, "sizeMb": 77, "licence": "OCRia-nano-1 Model License\nAttachment A: use restrictions"})
            await show(theme, "installed", installed)
            t = f"{theme}/installed"
            results[f"{t}: it shows Installed with the size and no licence checkbox"] = await page.js(f"{CARD}.textContent.includes('Installed, 77 MB') && !{CARD}.querySelector('.ocr-accept')")
            results[f"{t}: the licence text read from the file is in the card"] = await page.js(f"{CARD}.querySelector('.ocr-licence-text pre').textContent.includes('Attachment A')")
            results[f"{t}: with pictures still the default the card offers Text first in one line"] = await page.js(f"{CARD}.querySelector('.ocr-offer').textContent.includes('Choose Text first')")
            await page.js(f"{BTN('Remove')}.click()")
            await page.until("!!document.querySelector('[role=dialog], .confirm, .ui-confirm')", "the confirmation")
            await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Remove' && b.closest('[role=dialog], .confirm, .ui-confirm')).click()")
            await asyncio.sleep(0.5)
            results[f"{t}: Remove asks first and then deletes ocria"] = "DELETE /api/ocr/ocria" in calls()

            # ---- the selects save to the settings
            await show(theme, "selects", installed)
            results[f"{theme}/selects: the images list has the three modes"] = await dd_values(page, ".ocr-card [aria-label='Images in a conversation']") == ["picture", "textFirst", "textOnly"]
            results[f"{theme}/selects: the engine list has auto, ocria and tesseract"] = await dd_values(page, ".ocr-card [aria-label='Engine']") == ["auto", "ocria", "tesseract"]
            await dd_set(page, ".ocr-card [aria-label='Images in a conversation']", "textOnly")
            await asyncio.sleep(0.6)
            results[f"{theme}/selects: choosing Text only saves vision.images"] = 'PUT /api/settings {"vision": {"images": "textOnly"}}' in calls()
            await dd_set(page, ".ocr-card [aria-label='Engine']", "tesseract")
            await asyncio.sleep(0.6)
            results[f"{theme}/selects: choosing Tesseract only saves ocr.engine"] = 'PUT /api/settings {"ocr": {"engine": "tesseract"}}' in calls()

            # ---- Try it
            await show(theme, "try", installed)
            await page.js(f"""(() => {{ const bytes = Uint8Array.from(atob({json.dumps(B64)}), c => c.charCodeAt(0)); const dt = new DataTransfer(); dt.items.add(new File([bytes], 'a.png', {{type: 'image/png'}}));
              const i = {CARD}.querySelector('input[type=file]'); i.files = dt.files; i.dispatchEvent(new Event('change', {{bubbles: true}})); }})()""")
            await page.until(f"!!{CARD}.querySelector('.ocr-result')", "the result of Try it")
            t = f"{theme}/try it"
            results[f"{t}: the text, the engine, the milliseconds and the note are shown"] = await page.js(f"(() => {{ const r = {CARD}.querySelector('.ocr-result'); return r.querySelector('pre').textContent === 'Kdo je včeraj kuhal čaj' && r.textContent.includes('Read by Tesseract in 412 ms') && r.textContent.includes('looks Slovenian') && r.textContent.includes('hard to read'); }})()")
            results[f"{t}: the picture went to /api/ocr/read"] = "POST /api/ocr/read" in calls()
            await page.shot(f"try-{theme}-1200x820")

            # ---- the event refreshes the card
            await show(theme, "event", view())
            STATE["view"] = installed
            await page.js("window.__emit({type: 'ocrChanged'})")
            await page.until(f"{CARD}.dataset.state === 'installed'", "the card follows the event")
            results[f"{theme}/event: ocrChanged makes the card read the state again"] = True

            # ---- narrow
            await show(theme, "narrow", view(canRead=True, ocria={"state": "installed", "installed": True, "sizeMb": 77, "licence": "x"}), w=700, h=500)
            results[f"{theme}/700x500: no horizontal overflow"] = await page.js("document.documentElement.scrollWidth <= innerWidth + 1")

        # ---- the label on a message that was read locally
        local = {"id": "im1", "mime": "image/png", "width": 320, "height": 200, "bytes": 1000, "description": "error[E0308]: mismatched types\nline two", "readBy": "local:OCRia-nano-1"}
        plain = {"id": "im2", "mime": "image/png", "width": 320, "height": 200, "bytes": 1000}
        history = [{"role": "user", "content": "What does this say?", "images": [local, plain]}, {"role": "assistant", "content": "A type error."}]
        for theme in ("dark", "light"):
            await env.size(1200, 820)
            await env.open(theme, messages={"s1": history}, images={"s1": {"im1": B64, "im2": B64}}, sessions={"s1": {"title": "Error", "updatedAt": "2026-11-27T09:00:00Z"}})
            await page.until("document.querySelectorAll('.msg-image').length === 2", "both images")
            t = f"{theme}/message"
            results[f"{t}: only the image read here has the label"] = await page.js("document.querySelectorAll('.msg-image-tag').length === 1 && document.querySelector('.msg-image-tag').textContent === 'read locally'")
            results[f"{t}: the text is hidden until the label is clicked"] = await page.js("!document.querySelector('.msg-image-text')")
            await page.js("document.querySelector('.msg-image-tag').click()")
            results[f"{t}: a click shows the text read"] = await page.js("document.querySelector('.msg-image-text').textContent.includes('error[E0308]')")
            await page.shot(f"message-label-{theme}")
    return report(results)


sys.exit(asyncio.run(main()))
