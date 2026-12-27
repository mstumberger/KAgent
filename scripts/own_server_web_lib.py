"""The owner's own llama-server on the machine card of Settings -> Local models (local-models.md section 13.1a), for
scripts/test-local-setup-web.py: a running service is shown as running although KAgent has no llama-server of its own, Use this server adds
it as a provider and reads its models, and a stopped one says how to start it. Every route is answered here, never by a daemon."""
import json
import picker_web_lib
from library_web_lib import build, got, press
from picker_web_lib import calls

URL = "http://127.0.0.1:8080/v1"
YOURS = {"state": "running", "unit": "llama-cpp-router.service", "scope": "user", "url": URL, "router": True, "wantsKey": False, "provider": None,
         "text": f"Your own llama-server runs from llama-cpp-router.service at {URL}. KAgent does not use it yet: add it in Settings, Models, Add provider, llama.cpp router, with that address."}
FETCH = {"status": 200}


def provider_route(method, path, body):
    if method != "POST" or path not in ("/api/providers", "/api/providers/own1/fetch-models"):
        return None
    picker_web_lib.CALLS.append(f"{method} {path}" + (f" {json.dumps(body)}" if body else ""))
    if path == "/api/providers":
        return 200, {"id": "own1"}
    return FETCH["status"], ({"added": 1} if FETCH["status"] == 200 else {"error": {"message": "401 from the server"}})


picker_web_lib.ROUTES.append(provider_route)


def view_of(yours, hint="KAgent has no llama-server of its own, so it runs no second one next to your own server."):
    v = build(installed=["qwen2.5:7b-instruct"])
    router = {"state": "notInstalled", "port": None, "error": None, "restarts": 0, "skipped": [], "models": []}
    v["runtimes"] = {"llamaServer": {"installed": False, "available": bool(yours) and yours["state"] == "running", "yours": yours, "path": None, "options": [], "missing": [], "hint": hint, "router": router}}
    return v


async def own_server(page, show, results):
    row = "document.querySelector('[data-own-server]')"
    button = f"[...{row}.querySelectorAll('button')].find(b => b.textContent === 'Use this server')"
    for theme in ("dark", "light"):
        t = f"{theme}/own server"
        picker_web_lib.CALLS.clear()
        await show(theme, "own-server", view_of(YOURS))
        await page.until(f"!!{row}", "the owner's server")
        results[f"{t}: a running service is shown as running with its unit and address, and nothing says llama.cpp is not installed"] = await page.js(f"{row}.dataset.ownServer === 'running' && {row}.textContent.includes('Running (your own server)') && {row}.textContent.includes('{URL}') && {row}.textContent.includes('llama-cpp-router.service') && !document.querySelector('[data-runtime=\"llama-server\"]').textContent.includes('not installed')")
        results[f"{t}: nothing is added before the click"] = not any(c.startswith("POST /api/providers") for c in calls())
        await press(page, row, "Use this server")
        await got('POST /api/providers {"templateId": "llama-router", "name": "llama.cpp (127.0.0.1:8080)", "baseUrl": "http://127.0.0.1:8080/v1"}')
        await got("POST /api/providers/own1/fetch-models")
        results[f"{t}: Use this server adds the router's provider with its address and reads its models"] = True
        for name, yours in (("a provider already", dict(YOURS, provider={"id": "p", "name": "Mine", "enabled": True}, text="KAgent uses it as the provider Mine.")),
                            ("one that wants a key", dict(YOURS, wantsKey=True, text="Add it with the API key it was started with."))):
            await show(theme, "own-server-no-button", view_of(yours))
            await page.until(f"!!{row}", "the owner's server")
            results[f"{t}: {name} has no button and says its text"] = await page.js(f"!{button} && {row}.textContent.includes({json.dumps(yours['text'])})")
        stopped = dict(YOURS, state="stopped", url=None, text="llama-cpp-router.service starts a llama-server and is not running. Start it yourself: systemctl --user start llama-cpp-router.service <img src=x>")
        await show(theme, "own-server-stopped", view_of(stopped, "llama.cpp's llama-server is not installed."))
        await page.until(f"!!{row}", "the stopped service")
        results[f"{t}: a stopped service says so with its start command as text, without a button"] = await page.js(f"{row}.dataset.ownServer === 'stopped' && {row}.textContent.includes('Your service is stopped') && {row}.textContent.includes('systemctl --user start llama-cpp-router.service') && !{button} && !{row}.querySelector('img')")
    FETCH["status"] = 502
    await show("dark", "own-server", view_of(YOURS))
    await page.until(f"!!{row}", "the owner's server")
    await press(page, row, "Use this server")
    await page.until("document.body.textContent.includes('its model list could not be read')", "the failure in words")
    results["own server: a model list that cannot be read says the provider is there and what to press"] = await page.js("document.body.textContent.includes('Press Fetch models there')")
    FETCH["status"] = 200
    # The browser logs the 502 this check provokes on purpose: exactly that one line is expected, every other error still fails the suite.
    expected = [e for e in page.errors if "status of 502" in e and e.endswith("/api/providers/own1/fetch-models")]
    results["own server: the only error the browser logged is the refused fetch"] = len(expected) == 1 and len(page.errors) == 1
    page.errors[:] = [e for e in page.errors if e not in expected]
