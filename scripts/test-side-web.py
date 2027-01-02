#!/usr/bin/env python3
"""side-question.md section 1: `/btw` and the panel of a side question, in headless Chrome against a mocked API.

The routes under /api/sessions/s1/side are this suite's; `sideAnswer` events come through the fake event socket. Checks: `/btw <question>`
sends no message, also while a turn runs; the answer as it is written; the lines for a waiting local model, a price, a failure and a stop;
Copy, "Ask in the conversation", Close, Escape; an answer that comes before the request returned; another window's answer; the box of `/btw`
alone; the panel per conversation; what is typed and attached stays. Dark and light, 1200x820 and 700x500. Screenshots go to
/tmp/kagent-side-shots/. Run from the repo root after a build of web/ (KAGENT_DIST, KAGENT_TEST_STUB as in test-context-web.py)."""
import asyncio, json, sys, tempfile
import picker_web_lib as lib
from picker_web_lib import ROUTES, Env, report

SHOTS = tempfile.gettempdir() + "/kagent-side-shots"
MSGS = [{"role": "user", "content": "first question"}, {"role": "assistant", "content": "first answer"}]
STATE = {"asked": [], "stopped": [], "declined": 0, "reply": None, "early": False, "n": 0, "order": []}
PRICE = {"error": {"code": "cost", "message": "dear"}, "estimateMicro": 420_000, "currency": "USD", "tokens": 52_000}


def route(method, path, body):
    if path == "/api/sessions/s1/side" and method == "POST":
        STATE["asked"].append(body)
        STATE["order"].append("ask")
        reply = STATE["reply"]
        if reply:
            STATE["reply"] = None
            return reply
        STATE["n"] += 1
        return 202, {"sideId": f"side_{STATE['n']}", "model": "deepseek::deepseek-flash", "waits": STATE["early"]}
    if path == "/api/sessions/s1/side/decline" and method == "POST":
        STATE["declined"] += 1
        STATE["order"].append("decline")
        return 204, b""
    if path.startswith("/api/sessions/s1/side/") and method == "DELETE":
        STATE["stopped"].append(path.rsplit("/", 1)[1])
        return 404, {"error": {"code": "not_found", "message": "this side question is over"}}
    return None


ROUTES.append(route)
PANEL = "document.querySelector('.btw-panel')"
VIEW = f"""(() => {{ const p = {PANEL}; return p ? {{phase: p.dataset.phase, question: p.querySelector('.btw-question')?.textContent, answer: p.querySelector('.btw-body .md')?.textContent.trim(),
  note: p.querySelector('.btw-body .btw-note')?.textContent, error: p.querySelector('.btw-error')?.textContent, model: p.querySelector('.btw-model')?.textContent, cost: p.querySelector('.btw-cost')?.textContent,
  buttons: [...p.querySelectorAll('button')].map(b => b.textContent)}} : null; }})()"""
INPUT = "textarea[aria-label=Message]"
MESSAGES = "document.querySelectorAll('.bubble').length"


async def write(page, sel, text, enter=True):
    await page.js(f"""(() => {{ const el = document.querySelector({json.dumps(sel)}); el.focus();
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(el, {json.dumps(text)}); el.dispatchEvent(new Event('input', {{bubbles: true}})); }})()""")
    if enter:
        await page.key("Enter", "Enter", 13)


async def emit(page, state, text, side=None, **kw):
    ev = {"type": "sideAnswer", "sessionId": "s1", "sideId": side or f"side_{STATE['n']}", "state": state, "text": text, **kw}
    await page.js(f"window.__emit({json.dumps(ev)})")


async def phase(page, name):
    await page.until(f"{PANEL}?.dataset.phase === '{name}'", f"the panel in phase {name}")
    return await page.js(VIEW)


async def open_chat(page, title):
    """Another conversation from the side menu; a small window shows the menu over the page first."""
    row = f"[...document.querySelectorAll('.sb-item')].find(r => r.querySelector('.sb-title')?.textContent === {json.dumps(title)})?.querySelector('.sb-row-main')"
    if not await page.js(f"!!({row}) && ({row}).getBoundingClientRect().width > 0"):
        await page.click("#sidebar-toggle")
    await page.until(f"!!({row})", f"the row of {title}")
    await page.js(f"({row}).click()")


async def press(page, text):
    await page.click_text_when(".btw-panel", "button", text, f"{text} in the panel")


async def checks(env, results, t, size):
    page = env.page
    k = f"{t} {size[0]}"
    STATE.update(asked=[], stopped=[], reply=None, early=False)
    await env.size(*size)
    await env.open(t, ready=INPUT, messages={"s1": MSGS, "s2": MSGS}, sessions={"s2": {"title": "Other chat"}})
    await page.until(f"{MESSAGES} === 2", "the transcript")

    # While a turn runs, Enter still asks; nothing goes to the messages.
    await page.js('window.__emit({"type": "turnStarted", "sessionId": "s1", "turnId": "t1", "input": "x"})')
    await page.until("[...document.querySelectorAll('.composer button')].some(b => b.textContent === 'Stop')", "the running turn")
    await write(page, INPUT, "/btw which file was that?")
    v = await phase(page, "writing")
    results[f"{k}: /btw asks the side route while a turn runs"] = STATE["asked"] == [{"question": "which file was that?"}] and v["question"] == "which file was that?"
    results[f"{k}: no message was sent and the composer is empty"] = not any("/messages" in c for c in lib.CALLS) and await page.js(f"document.querySelector('{INPUT}').value") == ""
    results[f"{k}: it says it waits"] = v["note"] == "Waiting for the answer..." and "Stop" in v["buttons"]
    await emit(page, "writing", "It was")
    await page.until(f"{VIEW}.answer === 'It was'", "the first words")
    await write(page, INPUT, "/btw another")
    await asyncio.sleep(0.2)
    results[f"{k}: a second one waits for the first and stays in the composer"] = len(STATE["asked"]) == 1 and await page.js(f"document.querySelector('{INPUT}').value") == "/btw another"
    await emit(page, "done", "other", side="side_of_another_window")
    await emit(page, "done", "It was `src/main.rs`.", cost={"micro": 21_000, "currency": "USD", "estimated": True})
    v = await phase(page, "done")
    results[f"{k}: the whole answer, the model and the cost"] = v["answer"] == "It was src/main.rs." and v["cost"] == "≈ 0.02 USD" and bool(v["model"])
    results[f"{k}: the transcript has nothing of it"] = await page.js(f"{MESSAGES}") == 2
    fits = await page.js(f"(() => {{ const p = {PANEL}.getBoundingClientRect(), m = document.querySelector('.messages').getBoundingClientRect(); return p.right <= innerWidth && p.bottom <= innerHeight && m.height > 60 && document.documentElement.scrollWidth <= innerWidth; }})()")
    results[f"{k}: the panel fits and the messages keep their room"] = fits
    await page.shot(f"{t}-{size[0]}-answer")

    # The question moves into the composer behind what is typed there.
    await write(page, INPUT, "draft", enter=False)
    await press(page, "Ask in the conversation")
    await page.until(f"document.querySelector('{INPUT}').value === 'draft\\nwhich file was that?'", "the question in the composer")
    results[f"{k}: Ask in the conversation fills the composer and sends nothing"] = not any("/messages" in c for c in lib.CALLS)

    # It belongs to its conversation.
    await open_chat(page, "Other chat")
    await page.until(f"!{PANEL}", "no panel in the other conversation")
    await open_chat(page, "Chat s1")
    await phase(page, "done")
    results[f"{k}: it is shown in its own conversation only"] = True
    await press(page, "Close")
    await page.until(f"!{PANEL}", "the panel closed")

    # The price first; Ask says yes to exactly that price.
    STATE["reply"] = (409, PRICE)
    await write(page, INPUT, "/btw a dear one")
    v = await phase(page, "price")
    results[f"{k}: the price is shown before anything is sent"] = "0.42 USD" in v["note"] and "Cancel" in v["buttons"]
    await page.shot(f"{t}-{size[0]}-price")
    # Cancel tells the daemon, which records the no; then the same question again, and Ask.
    declined = STATE["declined"]
    await press(page, "Cancel")
    await page.until(f"!{PANEL}", "the panel closed by Cancel")
    await asyncio.sleep(0.2)
    results[f"{k}: Cancel on the price tells the daemon once and sends no question"] = STATE["declined"] == declined + 1 and STATE["asked"][-1] == {"question": "a dear one"}
    STATE["reply"] = (409, PRICE)
    await write(page, INPUT, "/btw a dear one")
    await phase(page, "price")
    STATE["early"] = True
    declined = STATE["declined"]
    await press(page, "Ask")
    v = await phase(page, "writing")
    results[f"{k}: Ask sends the accepted price"] = STATE["asked"][-1] == {"question": "a dear one", "accept": 420_000}
    results[f"{k}: a yes to the price is no decline"] = STATE["declined"] == declined
    results[f"{k}: a local model that is busy is named as the reason"] = v["note"].startswith("Waiting: this model answers one")
    await press(page, "Stop")
    v = await phase(page, "stopped")
    results[f"{k}: Stop calls the daemon, and one that is over there ends here"] = STATE["stopped"] == [f"side_{STATE['n']}"]

    # Another question in place of a price that is shown: the no to that price goes to the daemon first, then the question.
    STATE["reply"] = (409, PRICE)
    await write(page, INPUT, "/btw a dear one")
    await phase(page, "price")
    declined, STATE["order"] = STATE["declined"], []
    await write(page, INPUT, "/btw another one")
    await phase(page, "writing")
    results[f"{k}: another question in place of a shown price declines that price first"] = STATE["declined"] == declined + 1 and STATE["order"] == ["decline", "ask"] and STATE["asked"][-1] == {"question": "another one"}
    await press(page, "Stop")
    await phase(page, "stopped")
    # And the bare command in place of a shown price: the box opens, and the price is declined.
    STATE["reply"] = (409, PRICE)
    await write(page, INPUT, "/btw a dear one")
    await phase(page, "price")
    declined = STATE["declined"]
    await write(page, INPUT, "/btw ", enter=True)
    await phase(page, "open")
    await asyncio.sleep(0.2)
    results[f"{k}: the empty box in place of a shown price declines it"] = STATE["declined"] == declined + 1
    await press(page, "Close")
    await page.until(f"!{PANEL}", "the panel closed")

    # A refusal, then the box of the bare command.
    STATE["reply"] = (409, {"error": {"code": "conflict", "message": "The conversation is too long for a side question. /compact makes room."}})
    await write(page, INPUT, "/btw too long")
    v = await phase(page, "failed")
    results[f"{k}: a refusal says why"] = v["error"].startswith("The conversation is too long")
    await write(page, INPUT, "/btw ", enter=True)
    await phase(page, "open")
    await write(page, ".btw-ask textarea", "from the box")
    await phase(page, "writing")
    results[f"{k}: /btw alone opens the box, Enter asks"] = STATE["asked"][-1] == {"question": "from the box"}
    await emit(page, "failed", "half", error="provider down")
    v = await phase(page, "failed")
    results[f"{k}: a failure keeps what came and says why"] = (v["answer"], v["error"]) == ("half", "provider down")
    await page.js(f"{PANEL}.querySelector('.btw-close').focus()")
    await page.key("Escape", "Escape", 27)
    await page.until(f"!{PANEL}", "Escape closes the panel")
    results[f"{k}: Escape closes it"] = True

    # An answer that is faster than the request's own reply.
    await page.js(f"""(() => {{ const real = window.fetch; window.fetch = async (...a) => {{ const r = await real(...a); if (String(a[0]).endsWith('/side')) {{ window.fetch = real;
      window.__emit({{type: 'sideAnswer', sessionId: 's1', sideId: 'side_{STATE['n'] + 1}', state: 'done', text: 'fast'}}); await new Promise(d => setTimeout(d, 100)); }} return r; }}; }})()""")
    await write(page, INPUT, "/btw quick")
    v = await phase(page, "done")
    results[f"{k}: an answer before the reply is not lost"] = v["answer"] == "fast"


async def main():
    results = {}
    async with Env("kagent-side", SHOTS) as env:
        for theme, size in (("dark", (1200, 820)), ("light", (700, 500))):
            await checks(env, results, theme, size)
        # A refused question is a 409, which the browser logs by itself.
        errors = [e for e in env.page.errors if "409" not in str(e) and "404" not in str(e)]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
