#!/usr/bin/env python3
"""The card of a secret the agent asks for (secret-request.md section 4) and the list in Settings -> Secrets, in headless Chrome against
the mocked API (picker_web_lib.py; this suite answers the routes through its `ROUTES` hook). The card comes from the `secretRequest`
event of the open conversation only; Store sends the value once as plain text, not as JSON, and empties the field; the page keeps the
value nowhere; a too short value is not sent; Dismiss sends DELETE; `closed` takes the card away. The list shows names, never a value,
and deletes one. Dark and light at 1200x820 and 360x640. Screenshots go to /tmp/kagent-secret-request-shots/. Run from the repo root
with KAGENT_DIST set to a build of web/."""
import tempfile
import asyncio, json, sys
import picker_web_lib as lib
from picker_web_lib import Env, calls, report

SECRET = "tok-123 Zg! \"x\""
NAME = "github-token"
REASON = "to push <img src=x onerror=window.__pwned=1> the branch"
CARD = "document.querySelector('.secret-card')"
KEPT = [{"name": "github-token", "ref": "secret:github-token"}, {"name": "db_pass", "ref": "secret:db_pass"}]


def route(method, path, body):
    if path.startswith("/api/secret-request/"):
        if method == "POST" and path.endswith("/q9"):
            return 400, {"error": {"code": "bad_value", "message": "a secret is text of 6 to 4096 bytes"}}
        if method == "POST":
            # Only the shape is recorded: a test never prints the value.
            lib.CALLS.append(f"POST {path} {'text' if isinstance(body, str) else 'other'}")
            lib.CALLS.append("BODY-IS-THE-VALUE" if body == SECRET else "BODY-OTHER")
            return 200, {"ok": True}
        if method == "DELETE":
            lib.CALLS.append(f"DELETE {path}")
            return 204, None
    if path == "/api/agent-secrets" and method == "GET":
        return 200, {"secrets": list(KEPT)}
    if path.startswith("/api/agent-secrets/") and method == "DELETE":
        lib.CALLS.append(f"DELETE {path}")
        KEPT[:] = [k for k in KEPT if k["name"] != path.rsplit("/", 1)[1]]
        return 204, None
    return None


lib.ROUTES.append(route)


async def emit(page, ev):
    await page.js(f"window.__emit({json.dumps(ev)})")
    await asyncio.sleep(0.25)


def card(id, state="asked", session="s1", replace=False):
    return {"type": "secretRequest", "sessionId": session, "id": id, "name": NAME, "reason": REASON, "replace": replace, "state": state}


async def type_secret(page, text):
    await page.js(f"(() => {{ const i = document.querySelector('.secret-card input'); i.focus(); i.value = {json.dumps(text)}; }})()")


async def press(page, label):
    await page.js(f"[...document.querySelectorAll('.secret-card button')].find(b => b.textContent.trim() === {json.dumps(label)}).click()")
    await asyncio.sleep(0.4)


async def checks(env, results, theme, w, h):
    page = env.page
    t = f"{w}x{h} {theme}"
    await env.size(w, h)
    lib.CALLS[:] = []
    KEPT[:] = [{"name": "github-token", "ref": "secret:github-token"}, {"name": "db_pass", "ref": "secret:db_pass"}]
    await env.open(theme)
    await emit(page, card("x1", session="other"))
    results[f"{t}: another conversation's card is not shown here"] = await page.js(f"!{CARD}")
    await emit(page, card("q1"))
    await page.until(f"!!{CARD}", "the card")
    text = await page.js(f"{CARD}.innerText")
    results[f"{t}: the card names the secret and the reason as the agent's words"] = NAME in text and "to push" in text and "the agent's own words" in text
    results[f"{t}: the card says where the value is kept, that the agent never sees it, and what a command can do with it"] = "keyring" in text and "never sees the value" in text and "can send it anywhere" in text
    results[f"{t}: the field is a password field with no autocomplete or spell check"] = await page.js("(() => { const i = document.querySelector('.secret-card input'); return i.type === 'password' && i.autocomplete === 'off' && i.spellcheck === false; })()")
    results[f"{t}: a reason with markup is text"] = await page.js("!document.querySelector('.secret-card img') && window.__pwned === undefined")
    results[f"{t}: the card fits the width"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    results[f"{t}: a new name has no replace notice and the button says Store"] = "already stored" not in text and await page.js("!![...document.querySelectorAll('.secret-card button')].find(b => b.textContent.trim() === 'Store')")
    await page.shot(f"card-{theme}-{w}")
    await type_secret(page, "abc")
    await press(page, "Store")
    results[f"{t}: a too short value is not sent and the field is emptied"] = not [c for c in calls() if c.startswith("POST")] and await page.js("document.querySelector('.secret-card input').value === ''") and "at least 6" in await page.js(f"{CARD}.innerText")
    await type_secret(page, SECRET)
    await press(page, "Store")
    results[f"{t}: Store sends the value once, as plain text, to the card's id"] = calls().count("POST /api/secret-request/q1 text") == 1 and "BODY-IS-THE-VALUE" in calls()
    results[f"{t}: the field is empty at once"] = await page.js("document.querySelector('.secret-card input').value === ''")
    stored = await page.js("JSON.stringify(Object.assign({}, localStorage)) + JSON.stringify(Object.assign({}, sessionStorage)) + document.documentElement.outerHTML")
    results[f"{t}: the page keeps the value nowhere (text, storage)"] = SECRET not in stored and "tok-123" not in stored
    await emit(page, card("q1", state="closed"))
    results[f"{t}: closed takes the card away"] = await page.js(f"!{CARD}")
    await emit(page, card("q2", replace=True))
    await page.until(f"!!{CARD}", "the second card")
    text = await page.js(f"{CARD}.innerText")
    results[f"{t}: a name that is stored says so and the button says Replace"] = "already stored" in text and await page.js("!![...document.querySelectorAll('.secret-card button')].find(b => b.textContent.trim() === 'Replace')")
    await page.shot(f"replace-{theme}-{w}")
    await press(page, "Dismiss")
    results[f"{t}: Dismiss sends DELETE to the card's id"] = "DELETE /api/secret-request/q2" in calls()
    await emit(page, card("q2", state="closed"))
    # The list in Settings.
    await page.js("history.pushState(null, '', '/settings/agent-secrets'); window.dispatchEvent(new PopStateEvent('popstate'))")
    await page.until("!!document.querySelector('[data-testid=agent-secrets]')", "the list")
    text = await page.js("document.querySelector('[data-testid=agent-secrets]').innerText")
    results[f"{t}: the list shows the references of the stored secrets"] = "secret:github-token" in text and "secret:db_pass" in text
    results[f"{t}: the list fits the width"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"list-{theme}-{w}")
    # A card asked while another view is open, and one that waited while the page was away, are there in the conversation.
    await emit(page, card("q3"))
    results[f"{t}: a card asked while Settings is open is not shown there"] = await page.js(f"!{CARD}")
    await page.js("history.pushState(null, '', '/'); window.dispatchEvent(new PopStateEvent('popstate'))")
    await page.until(f"!!{CARD}", "the card asked while another view was open")
    results[f"{t}: a card asked while another view was open waits in its conversation"] = NAME in await page.js(f"{CARD}.innerText")
    await emit(page, {"type": "hello", "version": "t", "pendingSecretRequests": []})
    results[f"{t}: after the daemon started again its cards are gone"] = await page.js(f"!{CARD}")
    waiting = {k: v for k, v in card("q4").items() if k not in ("type", "state")}
    await emit(page, {"type": "hello", "version": "t", "pendingSecretRequests": [waiting]})
    await page.until(f"!!{CARD}", "the card of the hello frame")
    await type_secret(page, SECRET)
    await press(page, "Store")
    results[f"{t}: a card that waited while the page was away is shown again and stores to its id"] = "POST /api/secret-request/q4 text" in calls()
    await emit(page, card("q4", state="closed"))
    # The owner is typing a message when a card appears, and a second card comes while the first waits.
    await page.js("document.querySelector('textarea[aria-label=Message]').focus()")
    await emit(page, card("q5"))
    await page.until(f"!!{CARD}", "the card that came while the owner typed")
    results[f"{t}: a card that appears while the owner types a message does not take the focus"] = await page.js("document.activeElement === document.querySelector('textarea[aria-label=Message]')")
    await emit(page, card("q6"))
    await asyncio.sleep(0.3)
    shown = await page.js("[document.querySelectorAll('.secret-card').length, document.querySelector('.approvals').innerText]")
    results[f"{t}: one card at a time, and the page says that another waits"] = shown[0] == 1 and "1 more secret is asked for" in shown[1]
    # The card goes away by itself, long after it came, while the owner types nowhere else.
    await asyncio.sleep(3.2)
    await page.js("document.activeElement && document.activeElement.blur()")
    await emit(page, card("q5", state="failed"))
    await page.until("document.body.innerText.includes('was not stored for sure')", "the word that the keyring refused or did not confirm")
    await asyncio.sleep(0.2)
    results[f"{t}: a card that takes the place of one that went away by itself does not take the focus"] = await page.js("document.querySelectorAll('.secret-card').length === 1 && document.activeElement !== document.querySelector('.secret-card input')")
    results[f"{t}: a value the keyring refused after it was taken is said, and the next card shows"] = await page.js("document.querySelectorAll('.secret-card').length === 1") and SECRET not in await page.js("document.body.innerText")
    await emit(page, card("q6", state="closed"))
    # Much later the agent asks under another name: the owner may still be typing the first secret, so this card takes no focus
    # either, until he puts it there himself.
    await asyncio.sleep(3.3)
    await emit(page, card("q7"))
    await page.until("document.querySelectorAll('.secret-card').length === 1", "the later card")
    await asyncio.sleep(0.2)
    results[f"{t}: a card that comes long after one went away by itself takes no focus until the owner puts it there"] = await page.js("document.activeElement !== document.querySelector('.secret-card input')")
    await page.js("document.querySelector('.secret-card input').focus()")
    await emit(page, card("q7", state="closed"))
    await emit(page, card("q8"))
    await page.until("document.querySelectorAll('.secret-card').length === 1", "the card after his own focus")
    await asyncio.sleep(0.2)
    results[f"{t}: a card he put the focus into himself, which then went away by itself, leaves the next one without focus too"] = await page.js("document.activeElement !== document.querySelector('.secret-card input')")
    # His own Dismiss ends that: the next card takes the focus again.
    await press(page, "Dismiss")
    await emit(page, card("q8", state="closed"))
    await emit(page, card("q9"))
    await page.until("document.querySelectorAll('.secret-card').length === 1", "the card after his Dismiss")
    await asyncio.sleep(0.2)
    results[f"{t}: after his own Dismiss the next card takes the focus"] = await page.js("document.activeElement === document.querySelector('.secret-card input')")
    # A Store the daemon refuses leaves the card: he types again, the card's time runs out, and the next card takes no focus.
    await type_secret(page, SECRET)
    await press(page, "Store")
    results[f"{t}: a Store that is refused leaves the card with the daemon's words"] = await page.js("document.querySelectorAll('.secret-card').length === 1 && document.querySelector('.secret-card').innerText.includes('6 to 4096')")
    await emit(page, card("q9", state="closed"))
    await emit(page, card("q10"))
    await page.until("document.querySelectorAll('.secret-card').length === 1", "the card after a refused Store")
    await asyncio.sleep(0.2)
    results[f"{t}: after a Store that failed and a card that went away by itself the next card takes no focus"] = await page.js("document.activeElement !== document.querySelector('.secret-card input')")
    await press(page, "Dismiss")
    await emit(page, card("q10", state="closed"))
    await page.js("history.pushState(null, '', '/settings/agent-secrets'); window.dispatchEvent(new PopStateEvent('popstate'))")
    await page.until("!!document.querySelector('[data-testid=agent-secrets]')", "the list again")
    await page.js("document.querySelector('[aria-label=\"Delete db_pass\"]').click()")
    await page.until("!document.querySelector('[data-testid=agent-secrets]').innerText.includes('db_pass')", "the row to go")
    results[f"{t}: Delete sends DELETE for that name and the row goes"] = "DELETE /api/agent-secrets/db_pass" in calls() and "secret:github-token" in await page.js("document.querySelector('[data-testid=agent-secrets]').innerText")


async def main():
    results = {}
    async with Env("kagent-secret-request", tempfile.gettempdir() + "/kagent-secret-request-shots") as env:
        for w, h in ((1200, 820), (360, 640)):
            for theme in ("dark", "light"):
                await checks(env, results, theme, w, h)
        # The one Store the fake daemon refuses on purpose is the browser's own line of a 400.
        errors = [e for e in env.page.errors if not ("/api/secret-request/q9" in e and "status of 400" in e)]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
