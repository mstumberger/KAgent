#!/usr/bin/env python3
"""Settings -> Browser -> Pair an extension (extension.md section 5.1): the code and its countdown, the list of paired extensions, Revoke
with its confirm, the switch, in headless Chrome against the mocked API.

The mock and the page driver are picker_web_lib.py; this suite adds the `/api/extension` routes to it (its `ROUTES` hook), so no daemon is
asked and no key exists. The window's event stream is its FAKE_WS: a check feeds the page an `extensionChanged` event (`window.__emit`), as the
daemon does after a pairing. Dark and light at 1200x820, and 700x500; screenshots go to /tmp/kagent-v003-extension-web-shots/. Run from the
repo root with KAGENT_DIST set to a build of web/ (`npx vite build --outDir <dir>`) and the two port variables."""
import tempfile
import asyncio, datetime, json, sys
import picker_web_lib as lib
from picker_web_lib import Env, calls, report

HASH = "&view=settings&section=browser"
EXT_ID = "fgpnachakbdlgiicefchelmchkodhplg"
STATE = {"keys": [], "pairing": None, "revoked": []}


def iso(seconds):
    return (datetime.datetime.now(datetime.timezone.utc) + datetime.timedelta(seconds=seconds)).strftime("%Y-%m-%dT%H:%M:%SZ")


def view():
    return {"enabled": lib.STUB["settings"].get("extension", {}).get("enabled", True), "keys": STATE["keys"], "pairing": STATE["pairing"], "extensionId": EXT_ID}


def route(method, path, body):
    if path == "/api/extension" and method == "GET":
        return 200, view()
    if path == "/api/extension/pairing-code" and method == "POST":
        lib.CALLS.append("POST /api/extension/pairing-code")
        STATE["pairing"] = {"expiresAt": iso(120)}
        return 200, {"code": "123456", "expiresAt": iso(120), "ttlSec": 120}
    if path.startswith("/api/extension/keys/") and method == "DELETE":
        lib.CALLS.append(f"DELETE {path}")
        key = path.rsplit("/", 1)[1]
        STATE["keys"] = [k for k in STATE["keys"] if k["id"] != key]
        STATE["revoked"].append(key)
        return 200, {}
    if path == "/api/settings" and method == "PUT" and "extension" in (body or {}):
        lib.CALLS.append(f"PUT /api/settings {json.dumps(body, sort_keys=True)}")
        lib.merge(lib.STUB["settings"].setdefault("extension", {}), body["extension"])
        return 200, lib.STUB["settings"]
    return None


lib.ROUTES.append(route)


async def emit(page, ev):
    await page.js(f"window.__emit({json.dumps(ev)})")
    await asyncio.sleep(0.2)


async def shot(page, name):
    """The card in view (it is under the browser cards), then the picture."""
    await page.js("[...document.querySelectorAll('.ui-card')].find(c => c.querySelector('h3') && c.querySelector('h3').textContent === 'Pair an extension').scrollIntoView({block: 'start'})")
    await asyncio.sleep(0.2)
    await page.shot(name)


def button(label):
    return f"[...document.querySelectorAll('button')].find(b => b.textContent.trim() === {json.dumps(label)})"


async def checks(env, results, theme):
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    STATE.update(keys=[], pairing=None, revoked=[])
    lib.STUB["settings"].pop("extension", None)
    await env.open(theme, hash=HASH)
    await page.until("[...document.querySelectorAll('.ui-card h3')].some(h => h.textContent === 'Pair an extension')", "the card")
    await page.until("document.body.innerText.includes('No extension is paired.')", "the empty list")
    text = await page.js("document.body.innerText")
    results[f"{t}: the card names the three browsers, explains what the key can do, says when Firefox pairs again and shows the extension's id; nothing is paired yet"] = "three things only" in text and "Brave, Chrome or Firefox" in text and "Firefox: pair again after a new profile or a reinstall." in text and EXT_ID in text and "No extension is paired." in text
    await shot(page, f"empty-{theme}")

    await page.js(f"{button('Show a code')}.click()")
    await page.until("!!document.querySelector('.ext-code-digits')", "the code")
    code = await page.js("document.querySelector('.ext-code').innerText")
    results[f"{t}: Show a code shows six digits with a countdown that says once"] = "123456" in code and "Good for" in code and "once" in code
    secs = int((code.split("Good for ")[1].split(" second")[0]))
    results[f"{t}: the countdown is under two minutes"] = 90 <= secs <= 120
    await shot(page, f"code-{theme}")
    await asyncio.sleep(2.2)
    secs2 = int((await page.js("document.querySelector('.ext-code').innerText")).split("Good for ")[1].split(" second")[0])
    results[f"{t}: the countdown runs"] = secs2 < secs

    # The extension pairs: the daemon says so, the code leaves the screen and the key is listed.
    STATE["pairing"] = None
    STATE["keys"] = [{"id": "k_1a2b3c4d", "name": "Brave", "extensionId": EXT_ID, "createdAt": "2026-11-29T09:00:00Z", "lastUsedAt": None}]
    await emit(page, {"type": "extensionChanged"})
    await page.until("!!document.querySelector('.ext-key')", "the paired extension")
    results[f"{t}: after a pairing the code is gone and the extension is listed with its name, id, created and last used"] = await page.js("!document.querySelector('.ext-code')") and "Brave" in await page.js("document.querySelector('.ext-key').innerText") and EXT_ID in await page.js("document.querySelector('.ext-key').innerText") and "Last used never" in await page.js("document.querySelector('.ext-key').innerText")
    body = await page.js("document.body.innerText + document.body.innerHTML")
    results[f"{t}: no key or code is on the page after pairing"] = "kc_" not in body and "123456" not in body
    STATE["keys"][0]["lastUsedAt"] = "2026-11-29T09:30:00Z"
    await emit(page, {"type": "extensionChanged"})
    await page.until("!document.querySelector('.ext-key').innerText.includes('Last used never')", "the last used time")
    await shot(page, f"paired-{theme}")

    # Revoke asks first, and the list follows.
    await page.js(f"{button('Revoke')}.click()")
    await page.until("!!document.querySelector('.ui-confirm-backdrop')", "the confirm")
    results[f"{t}: Revoke asks first and names the extension"] = "Revoke Brave?" in await page.js("document.querySelector('.ui-confirm-backdrop').innerText") and not STATE["revoked"]
    await shot(page, f"revoke-{theme}")
    await page.js("[...document.querySelectorAll('.ui-confirm-backdrop button')].find(b => b.textContent.trim() === 'Cancel').click()")
    await asyncio.sleep(0.2)
    results[f"{t}: Cancel keeps the key"] = await page.js("!document.querySelector('.ui-confirm-backdrop')") and not STATE["revoked"]
    await page.js(f"{button('Revoke')}.click()")
    await page.until("!!document.querySelector('.ui-confirm-backdrop')", "the confirm again")
    await page.js("[...document.querySelectorAll('.ui-confirm-backdrop button')].find(b => b.textContent.trim() === 'Revoke').click()")
    await page.until("document.body.innerText.includes('No extension is paired.')", "the empty list after the revoke")
    results[f"{t}: confirming revokes the key (DELETE) and the list is empty"] = STATE["revoked"] == ["k_1a2b3c4d"] and "DELETE /api/extension/keys/k_1a2b3c4d" in calls()

    # The switch closes the door: Show a code is disabled.
    await page.js("document.querySelector('input[aria-label=\"Allow the extension\"]').click()")
    # The button follows the answer of the PUT, which arrives after the click: wait for it, then look.
    try:
        await page.until(f"!!{button('Show a code')} && {button('Show a code')}.disabled", "Show a code disabled after the switch", seconds=5)
    except RuntimeError:
        pass  # the check below fails and says what was wrong
    results[f"{t}: the switch is a protected setting saved with PUT /api/settings and it disables Show a code"] = any(c.startswith("PUT /api/settings") and '"extension": {"enabled": false}' in c for c in calls()) and await page.js(f"{button('Show a code')}.disabled")
    await shot(page, f"off-{theme}")


async def narrow(env, results, theme):
    page = env.page
    await env.size(700, 500)
    STATE.update(keys=[{"id": "k_1", "name": "Brave", "extensionId": EXT_ID, "createdAt": "2026-11-29T09:00:00Z", "lastUsedAt": "2026-11-29T09:30:00Z"}], pairing=None)
    lib.STUB["settings"].pop("extension", None)
    await env.open(theme, hash=HASH)
    await page.until("!!document.querySelector('.ext-key')", "the page at 700x500")
    results[f"700x500 {theme}: the page does not scroll sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    await shot(page, f"narrow-{theme}")


async def main():
    results = {}
    async with Env("kagent-extension", tempfile.gettempdir() + "/kagent-v003-extension-web-shots") as env:
        for theme in ("dark", "light"):
            await checks(env, results, theme)
            await narrow(env, results, theme)
        errors = list(env.page.errors)
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
