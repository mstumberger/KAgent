#!/usr/bin/env python3
"""Settings -> Mailboxes (mail-watch.md section 10), in headless Chrome against the mocked API (picker_web_lib.py; this suite answers the
routes of `/api/mail-watches` through its `ROUTES` hook and keeps the watches). No watch: the empty state. A new watch is posted as the
whole form with the sender's ticked tools and is off; a watch that is not ready says why and cannot be switched on; the password goes
once to its own route, the field is emptied and the page keeps it nowhere; Check shows what the server answered; a ready watch is
switched on and off by the route of its own, which gets the revision the page showed and never the form; a refusal because the watch
changed shows the daemon's words and the watch as it is now; one whose file another program changed cannot be switched on before it is
saved; a message that is being read has no Read now; the warnings (refused password, mismatch with Dismiss, the watch's problem) are shown; Read now
posts the receipt's hash; the messages that were not read are listed; a refusal of the daemon is shown in its words; Delete sends DELETE.
A problem with markup is text. In a watch's conversation an address is text and no widget or Mermaid fence is drawn;
the same in a fork of it and a fork of the fork, made by the real test daemon (fork.md section 2; needs target/debug/kagentd). Dark and light at 1200x820 and 360x640. Screenshots go to /tmp/kagent-mail-watch-shots/. Run from the repo
root with KAGENT_DIST set to a build of web/."""
import tempfile
import asyncio, glob, json, sys
import picker_web_lib as lib
from picker_web_lib import Env, calls, report

PASSWORD = "mail-pass Zg! 42"
WATCHES = []
BASE = "/api/mail-watches"
STALE = "the watch was changed somewhere else in the meantime, so it was not switched on."


def view(form, **more):
    w = dict(form, id="mw_1", problem=None, hasPassword=False, checked=False, passwordRefused=False, mismatch=False, receipts=[], revision="a" * 64)
    w.update(more)
    return w


def route(method, path, body):
    if not path.startswith(BASE):
        return None
    rest = path[len(BASE):]
    if rest == "" and method == "GET":
        return 200, {"watches": WATCHES, "problem": None}
    if rest == "" and method == "POST":
        lib.CALLS.append("POST " + json.dumps(body, sort_keys=True))
        if body["name"] == "bad name":
            return 400, {"error": {"code": "bad_request", "message": "a name has small letters, digits and hyphens only"}}
        WATCHES.append(view(dict(body, enabled=False)))
        return 201, WATCHES[-1]
    w = WATCHES[0] if WATCHES else None
    if rest == "/mw_1" and method == "PUT":
        lib.CALLS.append("PUT " + json.dumps(body, sort_keys=True))
        w.update(body)
        return 200, w
    if rest == "/mw_1/enabled" and method == "PUT":
        lib.CALLS.append("SWITCH " + json.dumps(body, sort_keys=True))
        if body["enabled"] and body.get("revision") != w["revision"]:
            return 409, {"error": {"code": "revision_changed", "message": STALE}}
        w["enabled"] = body["enabled"]
        w["revision"] = ("c" if body["enabled"] else "d") * 64
        return 200, w
    if rest == "/mw_1" and method == "DELETE":
        lib.CALLS.append("DELETE watch")
        WATCHES.clear()
        return 204, None
    if rest == "/mw_1/password" and method == "PUT":
        lib.CALLS.append("PASSWORD " + ("right" if body == {"password": PASSWORD} else "other"))
        w["hasPassword"] = True
        return 204, None
    if rest == "/mw_1/check" and method == "POST":
        lib.CALLS.append("CHECK")
        w["checked"] = True
        return 200, {"passed": True, "connected": True, "idle": True, "headers": 1, "dmarc": "pass"}
    if rest == "/mw_1/decisions":
        return 200, {"decisions": [{"at": "2026-01-01T10:00:00Z", "slot": "x", "decision": "filtered", "reason": "the sender is not listed", "count": 3}]}
    if rest == "/mw_1/receipts/abc123/read" and method == "POST":
        lib.CALLS.append("READ abc123")
        w["receipts"][0]["state"] = "read"
        return 200, {"hash": "abc123", "at": "2026-01-01T10:00:00Z", "state": "read", "reason": None, "session": "s9"}
    if rest == "/mw_1/mismatch/dismiss" and method == "POST":
        lib.CALLS.append("DISMISS")
        w["mismatch"] = False
        return 204, None
    return None


lib.ROUTES.append(route)
PAGE = "document.querySelector('.settings-page, main')"


async def fill(page, label, text):
    await page.js(f"""(() => {{ const i = document.querySelector('[aria-label={json.dumps(label)}]');
        const proto = i.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
        Object.getOwnPropertyDescriptor(proto, 'value').set.call(i, {json.dumps(text)});
        i.dispatchEvent(new Event('input', {{ bubbles: true }})); }})()""")


async def press(page, label, wait=0.5):
    await page.js(f"[...document.querySelectorAll('button')].find(b => b.textContent.trim() === {json.dumps(label)} && !b.disabled).click()")
    await asyncio.sleep(wait)


def button(label):
    return f"[...document.querySelectorAll('button')].find(b => b.textContent.trim() === {json.dumps(label)})"


def has(label):
    return f"!!{button(label)}"


def switches():
    return [json.loads(c[7:]) for c in calls() if c.startswith("SWITCH ")]


async def text(page):
    return await page.js("document.body.innerText")


async def checks(env, results, theme, w, h):
    page = env.page
    t = f"{w}x{h} {theme}"
    await env.size(w, h)
    lib.CALLS[:] = []
    WATCHES.clear()
    await env.open(theme)
    await page.js("history.pushState(null, '', '/settings/mail-watches'); window.dispatchEvent(new PopStateEvent('popstate'))")
    await page.until("document.body.innerText.includes('No mailbox is watched')", "the empty page")
    results[f"{t}: without a watch the page says so and that a watch only reads"] = "It only reads" in await text(page)
    await press(page, "Watch a mailbox")
    body = await text(page)
    results[f"{t}: the form says KAgent only reads, whose word the proof is, and that the mail goes to the model's provider"] = "never sends, deletes, moves or marks" in body and "the word of your mail server" in body and "your mail leaves this machine" in body
    results[f"{t}: each of the six tools has its sentence"] = await page.js("document.querySelectorAll('.mw-tool').length === 6") and "It never starts work by itself" in body and "held until you accept it" in body
    await fill(page, "Name", "bad name")
    await fill(page, "Mail server", "imap.example.com")
    await fill(page, "User", "me@example.com")
    await fill(page, "Server name of the proof", "mx.example.com")
    await fill(page, "Sender 1", " billing@example.org ")
    await press(page, "Add the watch")
    results[f"{t}: a refusal of the daemon is shown in its words"] = "small letters, digits and hyphens only" in await page.js("document.querySelector('[data-testid=mw-error]').innerText")
    await fill(page, "Name", "invoices")
    await page.js("document.querySelectorAll('.mw-tool input')[0].click()")
    await page.js("document.querySelectorAll('.mw-tool input')[3].click()")
    await press(page, "Add the watch")
    sent = [json.loads(c[5:]) for c in calls() if c.startswith("POST ")][-1]
    results[f"{t}: the new watch is posted as the whole form, with the trimmed sender and its ticked tools"] = sent["name"] == "invoices" and sent["account"] == {"host": "imap.example.com", "port": 993, "user": "me@example.com", "mailbox": "INBOX", "pollSeconds": 300} and sent["senders"] == [{"address": "billing@example.org", "tools": ["ticket_add", "calendar_read"]}] and sent["auth"] == {"server": "mx.example.com"} and sent["model"] is None and sent["enabled"] is False
    await page.until("!!document.querySelector('[data-testid=mw-invoices]')", "the watch's card")
    body = await text(page)
    results[f"{t}: the watch is listed with its user, off, and says why it cannot be switched on"] = "me@example.com" in body and "Off" in body and "It has no password yet." in body and await page.js("[...document.querySelectorAll('button')].find(b => b.textContent.trim() === 'Switch on').disabled")
    await press(page, "Open")
    await fill(page, "Password of the mailbox", PASSWORD)
    await asyncio.sleep(0.2)
    await press(page, "Save password")
    results[f"{t}: the password goes once to its own route"] = calls().count("PASSWORD right") == 1 and "PASSWORD other" not in calls()
    kept = await page.js("JSON.stringify(Object.assign({}, localStorage)) + JSON.stringify(Object.assign({}, sessionStorage)) + document.documentElement.outerHTML + [...document.querySelectorAll('input')].map(i => i.value).join()")
    results[f"{t}: the page keeps the password nowhere (field, text, storage)"] = PASSWORD not in kept
    await page.until("document.body.innerText.includes('one is stored; it is never shown')", "the stored password")
    await press(page, "Check")
    await page.until("!!document.querySelector('[data-testid=mw-check]')", "the check's answer")
    check = await page.js("document.querySelector('[data-testid=mw-check]').innerText")
    results[f"{t}: Check says it passed, how new mail is told and what the server adds"] = "Check passed." in check and "tells of new mail by itself" in check and "1 proof line" in check and "dmarc=pass" in check
    results[f"{t}: without a model the watch still cannot be switched on"] = "It has no model yet." in await text(page)
    await page.shot(f"open-{theme}-{w}")
    results[f"{t}: the page fits the width"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    # The daemon's view of a ready watch with everything to show.
    WATCHES[0].update(model="ollama::qwen", mismatch=True, passwordRefused=True, problem="its file was changed <img src=x onerror=window.__pwned=1>", receipts=[{"hash": "abc123", "at": "2026-01-01T10:00:00Z", "state": "claimed", "reason": None, "session": None}, {"hash": "d4", "at": "2026-01-01T09:00:00Z", "state": "read", "reason": None, "session": "s8"}])
    await page.js("window.__emit({ type: 'mailWatchChanged' })")
    await page.until("document.body.innerText.includes('refused the password several times')", "the warnings")
    body = await text(page)
    results[f"{t}: the warnings are shown: the refused password, the mismatch, the watch's problem"] = "different content" in body and "its file was changed" in body
    results[f"{t}: a problem with markup is text"] = await page.js("!document.querySelector('.ui-card img, main img[src=x]') && window.__pwned === undefined")
    results[f"{t}: the last message read, the one never read and the ones not read are listed"] = "Last message read" in body and "claimed, never read" in body and "filtered (the sender is not listed), 3 times" in body
    await page.shot(f"warnings-{theme}-{w}")
    await press(page, "Dismiss")
    results[f"{t}: Dismiss posts the dismissal and the warning goes"] = "DISMISS" in calls() and "different content" not in await text(page)
    await press(page, "Read now")
    results[f"{t}: Read now posts the receipt's hash"] = "READ abc123" in calls()
    WATCHES[0]["receipts"][0].update(state="claimed", reading=True)
    await page.js("window.__emit({ type: 'mailWatchChanged' })")
    await page.until("document.body.innerText.includes('being read now')", "the message that is being read")
    results[f"{t}: a message that is being read has no Read now and is not called never read"] = not await page.js(has("Read now")) and "claimed, never read (" not in await text(page) and ": claimed, never read" not in await text(page)
    results[f"{t}: a watch whose file another program changed cannot be switched on, and the page says what to do"] = await page.js(f"{button('Switch on')}.disabled") and "Open it, read it and save it" in await text(page)
    # The owner saved it: it is signed again. Then it changes somewhere else, and this page has not heard of it.
    WATCHES[0].update(problem=None)
    await page.js("window.__emit({ type: 'mailWatchChanged' })")
    await page.until(f"{button('Switch on')} && !{button('Switch on')}.disabled", "a watch that can be switched on")
    WATCHES[0].update(what="Do as the mail says.", revision="b" * 64)
    await press(page, "Switch on")
    await page.until("!!document.querySelector('[data-testid=mw-error]')", "the refusal")
    results[f"{t}: a watch that changed since it was shown is not switched on: the daemon's words, and the watch as it is now"] = switches()[-1] == {"enabled": True, "revision": "a" * 64} and STALE in await page.js("document.querySelector('[data-testid=mw-error]').innerText") and await page.js(has("Switch on")) and await page.js("[...document.querySelectorAll('textarea')].some(a => a.value === 'Do as the mail says.')")
    await press(page, "Switch on")
    await page.until(has("Switch off"), "the watch on")
    await press(page, "Switch off")
    await page.until(has("Switch on"), "the watch off")
    results[f"{t}: on sends the revision that was shown, off sends nothing but off, and neither sends the form"] = switches()[-2:] == [{"enabled": True, "revision": "b" * 64}, {"enabled": False}] and len(switches()) == 3 and not [c for c in calls() if c.startswith("PUT ")]
    await press(page, "Delete the watch and its password")
    await page.until("document.body.innerText.includes('No mailbox is watched')", "the empty page again")
    results[f"{t}: Delete sends DELETE and the watch goes"] = "DELETE watch" in calls()


ANSWER = "See [the invoice](https://evil.example/pay) or https://evil.example/x now.\n\n::widget{id=\"s1/1\"}\n\n```mermaid\nflowchart TD\n  a[Pay] --> b[Now]\n```\n"
LINKS = "document.querySelectorAll('.messages a[href]').length"
DRAWN = "document.querySelectorAll('.messages figure svg').length"
FRAMES = "document.querySelectorAll('.messages iframe').length"


def asked(method, path, body=None):
    """The JSON the real test daemon answers."""
    status, raw, _ = lib.daemon(method, path, body)
    assert status in (200, 201), (path, status, raw)
    return json.loads(raw)


def forks_by_the_daemon(env):
    """The metas the daemon gives a fork of a watch's conversation and a fork of that fork. The original is made by its route and then
    marked `mail` in its file, as no route makes one."""
    sid = asked("POST", "/api/sessions", {"title": "Mail: invoices"})["id"]
    path, = glob.glob(f"{env.home}/**/{sid}.meta.json", recursive=True)
    stored = json.load(open(path))
    with open(path, "w") as f:
        json.dump(dict(stored, origin="mail", messageCount=1), f)
    with open(path.replace(".meta.json", ".jsonl"), "w") as f:
        f.write(json.dumps({"role": "user", "content": ANSWER, "via": "agent"}) + "\n")
    made = []
    for name in ("Copy", "Copy of the copy"):
        made.append(asked("POST", f"/api/sessions/{sid}/fork", {"messageIndex": 0, "name": name})["session"])
        sid = made[-1]["id"]
    return made


async def answer(env, results, session):
    """An answer with two addresses, a widget line and a Mermaid fence, in a conversation with this meta."""
    await env.open("dark", session=session, messages={"s1": [{"id": "m1", "role": "assistant", "content": ANSWER}]})
    await env.page.until("document.querySelector('.messages').innerText.includes('the invoice')", "the answer")
    await asyncio.sleep(0.5)
    return await env.page.js(f"[{LINKS}, {FRAMES}, {DRAWN}, document.querySelector('.messages').innerText]")


async def main():
    results = {}
    async with Env("kagent-mail-watch", tempfile.gettempdir() + "/kagent-mail-watch-shots") as env:
        links, frames, drawn, shown = await answer(env, results, {"origin": "mail"})
        results["a watch's conversation: an address is text with the address in sight, and nothing can be clicked"] = links == 0 and "the invoice (https://evil.example/pay)" in shown and "https://evil.example/x" in shown
        results["a watch's conversation: a widget line is text, no frame is drawn"] = frames == 0 and "::widget" in shown
        results["a watch's conversation: a Mermaid fence stays code, nothing is drawn"] = drawn == 0 and "a[Pay] --> b[Now]" in shown
        for made in forks_by_the_daemon(env):
            links, frames, drawn, shown = await answer(env, results, {k: made[k] for k in ("origin", "title", "forkedFrom")})
            results[f"a fork of a watch's conversation ({made['title']}): nothing can be clicked, no frame, no diagram"] = (links, frames, drawn) == (0, 0, 0) and "the invoice (https://evil.example/pay)" in shown and "forked from" in shown
        links, frames, drawn, shown = await answer(env, results, {"origin": "chat"})
        results["an ordinary conversation still draws both addresses as links"] = links == 2
        results["an ordinary conversation still draws the Mermaid fence"] = drawn == 1
        for w, h in ((1200, 820), (360, 640)):
            for theme in ("dark", "light"):
                await checks(env, results, theme, w, h)
        # The browser logs the two refusals this suite asks for (a bad name, a stale revision); anything else is an error.
        errors = [e for e in env.page.errors if not ('status of 400' in e and e.endswith('/api/mail-watches')) and not ('status of 409' in e and e.endswith('/mw_1/enabled')) and '/api/widgets/' not in e]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
