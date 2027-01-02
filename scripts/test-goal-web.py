#!/usr/bin/env python3
"""The goal of a conversation in the window (session-goal.md section 14), in headless Chrome against the mocked API (picker_web_lib.py;
this suite answers the four goal routes through its `ROUTES` hook). `/goal <text>` sets the goal and is never sent as a message; the bare
command sends nothing; the strip above the composer shows the text, the state and the count from the conversation's meta
(`sessionMetaChanged`), with Pause, Resume and Remove calling their routes; a goal text with markup is text; `/goal --turns N <text>` sets the limit
too; a paused goal at its limit goes on with ten more turns, never above 50; no goal, no strip. Dark and light at 1200x820 and 360x640. Screenshots go to /tmp/kagent-goal-shots/. Run from the
repo root with KAGENT_DIST set to a build of web/."""
import tempfile
import asyncio, json, sys
import picker_web_lib as lib
from picker_web_lib import Env, calls, report

TEXT = "get the tests green <img src=x onerror=window.__pwned=1>"
STRIP = "document.querySelector('[data-testid=goal-strip]')"


def route(method, path, body):
    if "/goal" in path and path.startswith("/api/sessions/"):
        lib.CALLS.append(f"{method} {path} {json.dumps(body, sort_keys=True) if body is not None else ''}".strip())
        return (204, None) if method == "DELETE" else (200, {"goal": None})
    return None


lib.ROUTES.append(route)


def goal(state="active", turns=2, max_turns=10, reason=None):
    return {"text": TEXT, "state": state, "turns": turns, "maxTurns": max_turns, "reason": reason, "setAt": "2026-01-01T10:00:00Z"}


async def meta(page, g):
    """The daemon's `sessionMetaChanged` for the open conversation, with its meta as the page has it and `goal`."""
    await page.js(f"(() => {{ const g = {json.dumps(g)}; window.__emit({{ type: 'sessionMetaChanged', sessionId: 's1', meta: Object.assign({{}}, window.__meta, {{ goal: g }}) }}); }})()")
    await asyncio.sleep(0.3)


async def submit(page, text):
    await page.js(f"""(() => {{ const t = document.querySelector('.composer textarea');
        Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, {json.dumps(text)});
        t.dispatchEvent(new Event('input', {{ bubbles: true }})); }})()""")
    await asyncio.sleep(0.2)
    await page.js("document.querySelector('.composer').requestSubmit()")
    await asyncio.sleep(0.4)


async def press(page, label):
    await page.js(f"[...{STRIP}.querySelectorAll('button')].find(b => b.textContent.trim() === {json.dumps(label)}).click()")
    await asyncio.sleep(0.4)


async def checks(env, results, theme, w, h):
    page = env.page
    t = f"{w}x{h} {theme}"
    await env.size(w, h)
    lib.CALLS[:] = []
    await env.open(theme)
    await page.js("(async () => { const r = await fetch('/api/sessions', { headers: { Authorization: 'Bearer ' + localStorage.getItem('kagent.token') } }); const j = await r.json(); window.__meta = (j.sessions || j).find(x => x.id === 's1'); })()")
    await asyncio.sleep(0.3)
    results[f"{t}: without a goal there is no strip"] = await page.js(f"!{STRIP}")
    await submit(page, "/goal")
    results[f"{t}: the bare command sends nothing"] = not [c for c in calls() if "/goal" in c or "/messages" in c]
    await submit(page, "/goal  get the tests green ")
    results[f"{t}: /goal sets the goal by PUT with the text"] = 'PUT /api/sessions/s1/goal {"text": "get the tests green"}' in calls()
    results[f"{t}: /goal is not sent as a message and the composer is empty"] = not [c for c in calls() if "/messages" in c] and await page.js("document.querySelector('.composer textarea').value === ''")
    await submit(page, "/goal --turns 25 sort the inbox")
    results[f"{t}: /goal --turns sets the limit with the goal"] = 'PUT /api/sessions/s1/goal {"maxTurns": 25, "text": "sort the inbox"}' in calls()
    await submit(page, "/goal --turns 25")
    results[f"{t}: a limit without a goal sends nothing"] = len([c for c in calls() if c.startswith("PUT /api/sessions/s1/goal")]) == 2
    await meta(page, goal())
    await page.until(f"!!{STRIP}", "the strip")
    text = await page.js(f"{STRIP}.innerText")
    results[f"{t}: the strip shows the goal, that it works and the count"] = "get the tests green" in text and "Working" in text and "turn 2 of 10" in text
    results[f"{t}: a goal with markup is text"] = await page.js(f"!{STRIP}.querySelector('img') && window.__pwned === undefined")
    results[f"{t}: an active goal offers Pause and Remove, not Resume"] = await page.js(f"[...{STRIP}.querySelectorAll('button')].map(b => b.textContent.trim()).join() === 'Pause,Remove'")
    results[f"{t}: the strip fits the width"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"active-{theme}-{w}")
    await press(page, "Pause")
    results[f"{t}: Pause calls the pause route"] = "POST /api/sessions/s1/goal/pause" in calls()
    await meta(page, goal("paused", reason="paused by you"))
    text = await page.js(f"{STRIP}.innerText")
    results[f"{t}: a paused goal says so with its reason and offers Resume"] = "Paused" in text and "paused by you" in text and await page.js(f"[...{STRIP}.querySelectorAll('button')].map(b => b.textContent.trim()).join() === 'Resume,Remove'")
    await press(page, "Resume")
    results[f"{t}: Resume calls the resume route"] = "POST /api/sessions/s1/goal/resume" in calls()
    await meta(page, goal("paused", turns=10, reason="turn limit"))
    await press(page, "10 more turns")
    results[f"{t}: a goal at its limit goes on with ten more turns"] = 'POST /api/sessions/s1/goal/resume {"maxTurns": 20}' in calls()
    await meta(page, goal("paused", turns=45, max_turns=45, reason="turn limit"))
    await press(page, "5 more turns")
    results[f"{t}: the raised limit is never above 50"] = 'POST /api/sessions/s1/goal/resume {"maxTurns": 50}' in calls()
    await meta(page, goal("paused", turns=50, max_turns=50, reason="turn limit"))
    results[f"{t}: a goal at 50 turns cannot be resumed"] = await page.js(f"[...{STRIP}.querySelectorAll('button')].find(b => b.textContent.trim() === 'Resume').disabled")
    await meta(page, goal("blocked", turns=4, reason="needs your password"))
    text = await page.js(f"{STRIP}.innerText")
    results[f"{t}: a blocked goal says so with its reason and offers only Remove"] = "Blocked" in text and "needs your password" in text and await page.js(f"[...{STRIP}.querySelectorAll('button')].map(b => b.textContent.trim()).join() === 'Remove'")
    await page.shot(f"blocked-{theme}-{w}")
    await press(page, "Remove")
    results[f"{t}: Remove calls DELETE"] = "DELETE /api/sessions/s1/goal" in calls()
    await meta(page, None)
    results[f"{t}: a removed goal takes the strip away"] = await page.js(f"!{STRIP}")


async def main():
    results = {}
    async with Env("kagent-goal", tempfile.gettempdir() + "/kagent-goal-shots") as env:
        for w, h in ((1200, 820), (360, 640)):
            for theme in ("dark", "light"):
                await checks(env, results, theme, w, h)
        errors = list(env.page.errors)
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
