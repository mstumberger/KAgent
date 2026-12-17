#!/usr/bin/env python3
"""The card of a PDF with a password (ocr.md section 12.10) in the conversation, in headless Chrome against the mocked API
(picker_web_lib.py; this suite answers `/api/document-password/:id` through its `ROUTES` hook). The card comes from the `documentPassword`
event of the open conversation only; Open sends the password once and empties the field; the page keeps it nowhere (not in the page's
text, its storage or the next card); a wrong try says so; Cancel sends `{cancel: true}`; `closed` takes the card away. Dark and light at
1200x820 and 360x640. Screenshots go to /tmp/kagent-document-password-shots/. Run from the repo root with KAGENT_DIST set to a build of web/."""
import tempfile
import asyncio, json, sys
import picker_web_lib as lib
from picker_web_lib import Env, calls, report

PASSWORD = "pass-123 Zg!"
NAME = "report <img src=x onerror=window.__pwned=1>.pdf"
CARD = "document.querySelector('.password-card')"


def route(method, path, body):
    if path.startswith("/api/document-password/") and method == "POST":
        # Only the shape is recorded: a test never prints the password.
        lib.CALLS.append(f"POST {path} {'password' if 'password' in (body or {}) else json.dumps(body, sort_keys=True)}")
        lib.CALLS.append("BODY-HAS-PASSWORD" if (body or {}).get("password") == PASSWORD else "BODY-OTHER")
        return 200, {"ok": True}
    return None


lib.ROUTES.append(route)


async def emit(page, ev):
    await page.js(f"window.__emit({json.dumps(ev)})")
    await asyncio.sleep(0.25)


def card(id, attempt=1, state="asked", session="s1"):
    return {"type": "documentPassword", "sessionId": session, "id": id, "name": NAME, "attempt": attempt, "tries": 3, "state": state}


async def type_password(page, text):
    await page.js(f"(() => {{ const i = document.querySelector('.password-card input'); i.focus(); i.value = {json.dumps(text)}; }})()")


async def checks(env, results, theme, w, h):
    page = env.page
    t = f"{w}x{h} {theme}"
    await env.size(w, h)
    lib.CALLS[:] = []
    await env.open(theme)
    # Another conversation's card is not shown in this one.
    await emit(page, card("x1", session="other"))
    results[f"{t}: another conversation's card is not shown here"] = await page.js(f"!{CARD}")
    await emit(page, card("p1"))
    await page.until(f"!!{CARD}", "the card")
    text = await page.js(f"{CARD}.innerText")
    results[f"{t}: the card names the document and says the password is kept nowhere and the model never sees it"] = NAME in text and "kept nowhere" in text and "the model never sees it" in text
    results[f"{t}: the card says the text is kept in the conversation and goes to its model, and the reader runs with the owner's rights"] = "The text of the document is kept in this conversation and sent to its model like any other document." in text and "runs on this machine with your rights" in text
    results[f"{t}: the field is a password field with no autocomplete or spell check"] = await page.js("(() => { const i = document.querySelector('.password-card input'); return i.type === 'password' && i.autocomplete === 'off' && i.spellcheck === false; })()")
    results[f"{t}: a name with markup is text"] = await page.js("!document.querySelector('.password-card img') && window.__pwned === undefined")
    results[f"{t}: the card fits the width"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"card-{theme}-{w}")
    await type_password(page, PASSWORD)
    await page.js("[...document.querySelectorAll('.password-card button')].find(b => b.textContent.trim() === 'Open').click()")
    await asyncio.sleep(0.4)
    results[f"{t}: Open sends the password once, to the card's id"] = calls().count("POST /api/document-password/p1 password") == 1 and "BODY-HAS-PASSWORD" in calls()
    results[f"{t}: the field is empty at once"] = await page.js("document.querySelector('.password-card input').value === ''")
    # The daemon closes the card and asks again after a wrong one.
    await emit(page, card("p1", state="closed"))
    await emit(page, card("p2", attempt=2))
    await page.until("!!document.querySelector('.password-card .password-wrong')", "the second try")
    text = await page.js(f"{CARD}.innerText")
    results[f"{t}: the next card says the password was wrong and which try it is"] = "The password was wrong. Try 2 of 3." in text
    stored = await page.js("JSON.stringify(Object.assign({}, localStorage)) + JSON.stringify(Object.assign({}, sessionStorage)) + document.documentElement.outerHTML")
    results[f"{t}: the page keeps the password nowhere (text, storage)"] = PASSWORD not in stored
    await page.shot(f"wrong-{theme}-{w}")
    await page.js("[...document.querySelectorAll('.password-card button')].find(b => b.textContent.trim() === 'Cancel').click()")
    await asyncio.sleep(0.4)
    results[f"{t}: Cancel sends cancel"] = 'POST /api/document-password/p2 {"cancel": true}' in calls()
    await emit(page, card("p2", state="closed"))
    results[f"{t}: closed takes the card away"] = await page.js(f"!{CARD}")


async def main():
    results = {}
    async with Env("kagent-document-password", tempfile.gettempdir() + "/kagent-document-password-shots") as env:
        for w, h in ((1200, 820), (360, 640)):
            for theme in ("dark", "light"):
                await checks(env, results, theme, w, h)
        errors = list(env.page.errors)
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
