"""Leaving things out in the context card, for test-context-web.py (context.md sections 3 and 10): the mocked
`/api/sessions/s1/context/off` and the detail that follows what it holds, and the checks."""
import re
import asyncio, json

from context_web_lib import DETAIL_STATE, item, open_card, close_card, part_row, toggle

LISTS = {"toolGroup": "toolGroups", "mcpServer": "mcpServers", "tool": "tools", "skill": "skills", "memory": "memories"}
# `off`: what the daemon holds; `puts`: the bodies of the PUTs; `refuse`: the reason the next PUTs are refused with.
LEAVE = {"off": {}, "puts": [], "refuse": ""}
LABEL = {"web": "web", "docs": "docs (label)", "web_fetch": "web_fetch", "tea": "tea", "printer": "printer"}


def entry(kind, name):
    return {"kind": kind, "name": name}


def leave_detail():
    """The detail as the daemon makes it from `off`: what is left out is gone from the groups and listed in `notSent`."""
    off = LEAVE["off"]

    def can(iid, label, tokens, kind, **kw):
        return item(iid, label, tokens, leave=entry(kind, iid.split("__")[-1] if kind == "mcpServer" else iid), **kw)

    def kept(rows):
        return [r for r in rows if r["leave"]["name"] not in off.get(LISTS[r["leave"]["kind"]], [])]

    tools = kept([can("web", "web", 9_000, "toolGroup", count=1, children=[item("web_fetch", "web_fetch", 9_000, leave=entry("tool", "web_fetch"))]),
                  can("mcp__docs", "MCP: docs", 3_000, "mcpServer", count=1)])
    skills = kept([can("tea", "tea", 1_000, "skill")])
    memories = kept([can("printer", "printer", 300, "memory")])
    groups = [
        {"part": "system", "items": [item("rules", "Rules of KAgent", 10_000), item("skills", "Skills index", 1_000, children=skills)]},
        {"part": "tools", "items": [item("agent", "agent", 2_000, count=1)] + tools},
    ] + ([{"part": "notes", "items": [item("recalled", "Recalled memories", 300, count=len(memories), children=memories)]}] if memories else [])
    left = [dict(entry(kind, name), label=LABEL[name]) for kind, key in LISTS.items() for name in off.get(key, [])]
    unsent = {"tools": [], "skillsByName": [], "shortened": {"count": 0, "chars": 0}}
    if left:
        unsent["leftOut"] = left
    return {"groups": groups, "notSent": unsent}


def route(method, path, body):
    if path != "/api/sessions/s1/context/off":
        return None
    if method == "PUT":
        LEAVE["puts"].append(body)
        if LEAVE["refuse"]:
            return 400, {"error": {"code": "invalid_input", "message": LEAVE["refuse"]}}
        LEAVE["off"] = {k: v for k, v in body.items() if v}
        DETAIL_STATE["data"] = leave_detail()
    return 200, {k: LEAVE["off"].get(k, []) for k in LISTS.values()}


def row(name):
    return f".cx-card [data-leave='{name}']"


def button(name):
    return f"{row(name)} > .cx-leave"


CONFIRM = """(() => { const c = document.querySelector('.cx-card .cx-confirm'); return c && {text: c.querySelector('span').textContent.replace(/\\s+/g, ' ').trim(),
  buttons: [...c.querySelectorAll('button')].map(b => [b.textContent, b.disabled]), focus: document.activeElement?.textContent}; })()"""
LEFT = """(() => { const c = document.querySelector('.cx-card'); return {count: c.querySelector('[data-left-count]')?.textContent || null,
  block: [...c.querySelectorAll('[data-unsent=leftOut] [data-leftout]')].map(r => [r.dataset.leftout, r.querySelector('.cx-iname').textContent]),
  error: c.querySelector('.cx-error')?.textContent || null, rows: [...c.querySelectorAll('[data-leave]')].map(r => r.dataset.leave)}; })()"""


# Takes the card's `@media (hover: none)` rules out of the page (the next theme loads it again): the rules of a screen with a mouse.
NO_TOUCH_RULE = """(() => { for (const sheet of document.styleSheets) for (let i = sheet.cssRules.length - 1; i >= 0; i--) {
  const r = sheet.cssRules[i]; if (r.media?.mediaText === '(hover: none)' && r.cssText.includes('.cx-leave')) sheet.deleteRule(i); } })()"""


def opacity(name):
    return f"getComputedStyle(document.querySelector(\"{button(name)}\")).opacity"


async def press(page, selector):
    await page.js(f"document.querySelector({json.dumps(selector)}).click()")


async def leave_checks(env, results, theme, state, view, part, emit):
    page, t = env.page, theme
    LEAVE.update(off={}, puts=[], refuse="")
    DETAIL_STATE.update(kind="full", data=leave_detail())
    parts = [part("system", "System prompt", 11_000), part("tools", "Tools", 14_000), part("notes", "Notes", 300)]
    state["view"] = view(used=41_200, parts=parts)
    await emit(page, state["view"])
    await open_card(page)
    await page.until("!!document.querySelector('.cx-legend button.cx-line')", "the parts with a chevron")
    for pid in ("system", "tools", "notes"):
        await page.click(part_row(pid))
    for path in ("system/skills", "tools/web", "notes/recalled"):
        await page.until(f"!!document.querySelector('.cx-card [data-item=\"{path}\"]')", path)
        await page.js(toggle(path))
    await page.until(f"!!document.querySelector(\"{row('memory:printer')}\")", "the memory row")
    got = await page.js(LEFT)
    results[f"{t}: Leave out only on the rows that can be left out"] = got["rows"] == ["skill:tea", "toolGroup:web", "tool:web_fetch", "mcpServer:docs", "memory:printer"] \
        and await page.js("document.querySelectorAll('.cx-card .cx-leave').length") == 5 and got["count"] is None and got["block"] == []
    # Headless Chrome is a screen without hover, as a touch screen is: the buttons are always there.
    results[f"{t}: on a screen without hover the button is always visible"] = await page.js(opacity("mcpServer:docs")) == "1"
    results[f"{t}: the buttons keep their own small height in the composer's bar"] = await page.js("[...new Set([...document.querySelectorAll('.cx-card .cx-leave')].map(b => b.getBoundingClientRect().height))]") == [18]
    await page.js(NO_TOUCH_RULE)
    hidden = await page.js(opacity("mcpServer:docs"))
    await page.js(f"document.querySelector(\"{button('mcpServer:docs')}\").focus()")
    shown = await page.js(opacity("mcpServer:docs"))
    results[f"{t}: with a mouse the button is hidden and shows on keyboard focus"] = (hidden, shown) == ("0", "1")

    # The click asks; Cancel sends nothing.
    await press(page, button("toolGroup:web"))
    await page.until("!!document.querySelector('.cx-card .cx-confirm')", "the confirm")
    c = await page.js(CONFIRM)
    named = re.fullmatch(r'Leave "([^"]+)" out of this conversation\? The next request is sent without the prompt cache \(about 41\.2K tokens as new input\)\.', c["text"])
    results[f"{t}: the row turns into the confirm that names it, with the cost, Cancel focused"] = bool(named) and \
        c["buttons"] == [["Leave out", False], ["Cancel", False]] and c["focus"] == "Cancel" and LEAVE["puts"] == []
    await page.js("document.querySelector('.cx-confirm').scrollIntoView({block: 'center'})")
    await page.shot(f"{t}-leave-confirm")
    await press(page, ".cx-card .cx-confirm [data-cancel]")
    await page.until("!document.querySelector('.cx-card .cx-confirm')", "cancelled")
    results[f"{t}: Cancel sends nothing"] = LEAVE["puts"] == [] and (await page.js(LEFT))["rows"].count("toolGroup:web") == 1

    # Confirm: the whole list is sent, the card reads again.
    for name in ("toolGroup:web", "mcpServer:docs", "memory:printer"):
        await press(page, button(name))
        await page.until("!!document.querySelector('.cx-card .cx-confirm')", "the confirm")
        await press(page, ".cx-card .cx-confirm [data-confirm]")
        await page.until(f"!document.querySelector(\"{row(name)}\") && !document.querySelector('.cx-card .cx-confirm')", f"{name} left out")
    results[f"{t}: the PUT carries the whole new list"] = LEAVE["puts"][0] == {"toolGroups": ["web"], "mcpServers": [], "tools": [], "skills": [], "memories": []} \
        and LEAVE["puts"][-1] == {"toolGroups": ["web"], "mcpServers": ["docs"], "tools": [], "skills": [], "memories": ["printer"]}
    got = await page.js(LEFT)
    results[f"{t}: the count line and that it applies to the next request"] = got["count"] == "3 left out of this conversation · Applies to the next request"
    await press(page, ".cx-card [data-not-sent] > button")
    got = await page.js(LEFT)
    results[f"{t}: Left out by you lists them, a group by its name as under Tools"] = got["block"] == [["toolGroup:web", "Web"], ["mcpServer:docs", "MCP: docs"], ["memory:printer", "printer"]]
    results[f"{t}: Put back says the same name"] = await page.js("[...document.querySelectorAll('.cx-card [data-leftout] .cx-leave')].map(b => b.getAttribute('aria-label'))") == ["Put back: Web", "Put back: MCP: docs", "Put back: printer"]
    await page.js("(() => { const l = document.querySelector('.cx-card .cx-list'); l.scrollTop = l.scrollHeight; })()")
    await page.shot(f"{t}-left-out")
    await page.js("document.querySelector('.cx-card .cx-list').scrollTop = 0")
    await page.shot(f"{t}-left-count")
    await emit(page, state["view"])
    await page.until("!document.querySelector('.cx-card [data-applies]')", "the next request")
    results[f"{t}: Applies to the next request goes away on the event"] = (await page.js(LEFT))["count"] == "3 left out of this conversation"

    # A turn runs: nothing can be changed.
    await page.js("window.__emit(" + json.dumps({"type": "turnStarted", "sessionId": "s1", "turnId": "t9"}) + ")")
    await page.until("document.querySelector('.cx-card .cx-leave')?.disabled === true", "disabled while running")
    results[f"{t}: disabled with a title while a turn runs"] = await page.js(
        "[...document.querySelectorAll('.cx-card .cx-leave')].every(b => b.disabled && b.title === 'Wait for the turn to end')")
    await page.js("window.__emit(" + json.dumps({"type": "turnFinished", "sessionId": "s1", "turnId": "t9", "status": "done"}) + ")")
    await page.until("document.querySelector('.cx-card .cx-leave')?.disabled === false", "enabled again")

    # A refusal is shown with the daemon's reason.
    LEAVE["refuse"] = "unknown memory 'printer'"
    put_back = ".cx-card [data-leftout='memory:printer'] .cx-leave"
    await press(page, put_back)
    await page.until("!!document.querySelector('.cx-card .cx-confirm')", "the confirm")
    c = await page.js(CONFIRM)
    results[f"{t}: Put back asks the same way"] = c["text"].startswith('Put "printer" back into this conversation? The next request is sent without the prompt cache') and c["buttons"][0][0] == "Put back"
    await press(page, ".cx-card .cx-confirm [data-confirm]")
    await page.until("!!document.querySelector('.cx-card .cx-error')", "the refusal")
    results[f"{t}: a 400 shows the daemon's reason"] = (await page.js(LEFT))["error"] == "unknown memory 'printer'"
    LEAVE["refuse"] = ""
    # That refusal was asked for: the browser's own line about it is not an error of the page.
    page.errors[:] = [e for e in page.errors if not ("400 (Bad Request)" in e and e.endswith("/context/off"))]

    await press(page, put_back)
    await page.until("!!document.querySelector('.cx-card .cx-confirm')", "the confirm")
    await press(page, ".cx-card .cx-confirm [data-confirm]")
    await page.until(f"!!document.querySelector(\"{row('memory:printer')}\") && !document.querySelector('.cx-card .cx-confirm') && !document.querySelector(\".cx-card [data-leftout='memory:printer']\")", "put back")
    got = await page.js(LEFT)
    results[f"{t}: Put back sends the list without it"] = LEAVE["puts"][-1]["memories"] == [] and got["error"] is None \
        and got["count"] == "2 left out of this conversation · Applies to the next request" and "memory:printer" in got["rows"]
    await close_card(page)
    await picture(env, results, t, state, view, part)
    LEAVE["off"] = {}
    DETAIL_STATE["data"] = None


async def picture(env, results, t, state, view, part):
    """The card with one thing left out and the button of another row, for what's new (1000x680)."""
    page = env.page
    LEAVE["off"] = {"mcpServers": ["docs"]}
    DETAIL_STATE["data"] = leave_detail()
    state["view"] = view(used=41_200, parts=[part("system", "System prompt", 11_000), part("tools", "Tools", 11_000), part("notes", "Notes", 300)])
    await env.size(1000, 680)
    said = [{"role": "user", "content": "Summarise the last week of the server log."},
            {"role": "assistant", "content": "Three restarts of the web service, all after the nightly update."}]
    await env.open(t, ready=".cx-ring", messages={"s1": said})
    await open_card(page)
    await page.until("!!document.querySelector('.cx-legend button.cx-line')", "the parts")
    await page.click(part_row("tools"))
    await page.until("!!document.querySelector('.cx-card [data-item=\"tools/web\"]')", "the groups")
    await page.js(toggle("tools/web"))
    await page.until(f"!!document.querySelector(\"{row('tool:web_fetch')}\")", "the tool")
    await page.js(NO_TOUCH_RULE)
    await page.js(f"document.querySelector(\"{button('tool:web_fetch')}\").focus()")
    results[f"{t}: what was left out is counted when the card is opened again"] = (await page.js(LEFT))["count"] == "1 left out of this conversation"
    await page.shot(f"{t}-leave-picture")
    await close_card(page)
    await env.size(1200, 820)
