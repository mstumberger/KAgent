"""The detail of the context card for test-context-web.py (context.md section 3): what the mock answers for `?detail=1`, and its checks."""
import asyncio, json

# "full": groups and notSent; "old": an older daemon (neither). `reads` counts the detail reads.
DETAIL_STATE = {"kind": "full", "reads": 0, "scale": 1}


def item(iid, label, tokens, **kw):
    return dict({"id": iid, "label": label, "chars": tokens * 3, "tokens": tokens}, **kw)


def detail_of(kind):
    if kind == "old":
        return {}
    k = DETAIL_STATE["scale"]
    memory = [item("user.md", "user.md", 2_000), item("machine.md", "machine.md", 1_000)]
    system = {"part": "system", "items": [
        item("rules", "Rules of KAgent", 10_000),
        item("memory", "Memory files", 12_000 * k, children=memory, more={"count": 3, "chars": 27_000, "tokens": 9_000}),
        item("agents", "AGENTS.md", 3_600),
    ]}
    tools = {"part": "tools", "items": [
        item("files", "files", 40_000, count=6, children=[item("files/read", "read_file", 25_000), item("files/write", "write_file", 15_000)]),
        item("mcp", "mcp__browser", 3_000, count=2, note="shortened"),
    ], "more": {"count": 212, "chars": 36_900, "tokens": 12_300}}
    messages = {"part": "messages", "items": [
        item("owner", "Owner", 600, count=4, children=[item("m2", "please look at the disk and tell me what takes the room, the whole list of folders", 500, index=2),
                                                       item("m60", "and the second question, far down", 100, index=60)]),
        item("assistant", "Assistant", 1_000, count=41, note="of the first 212 messages"),
    ]}
    return {"groups": [system, tools, messages], "notSent": {"tools": [], "skillsByName": [], "shortened": {"count": 0, "chars": 0}}}


ROWS = """[...document.querySelectorAll('.cx-card .cx-item, .cx-card .cx-more')].map(r => [r.querySelector('.cx-iname').textContent, r.querySelector('.cx-inum')?.textContent || null, r.querySelector('.cx-ipct')?.textContent || null])"""
CHEVRONS = """[...document.querySelectorAll('.cx-legend li')].map(li => [li.dataset.part, li.querySelector('.cx-line').tagName, li.querySelector('.cx-line').getAttribute('aria-expanded')])"""


def toggle(path):
    return f"document.querySelector('.cx-card [data-item=\"{path}\"]').click()"


def part_row(pid):
    return f".cx-legend li[data-part={pid}] button.cx-line"


async def open_card(page):
    await page.click(".cx-ring")
    await page.until("!!document.querySelector('.cx-card .cx')", "the card")


async def close_card(page):
    await page.key("Escape", "Escape", 27)
    await page.until("!document.querySelector('.cx-card')", "the card closed")


async def detail_checks(env, results, theme, state, view, part, emit):
    page, t = env.page, theme
    DETAIL_STATE.update(kind="full", reads=0, scale=1)
    parts = [part("system", "System prompt", 25_600), part("tools", "Tools", 55_300), part("messages", "Messages", 1_600), part("reasoning", "Reasoning", 400)]
    state["view"] = view(parts=parts)
    await emit(page, state["view"])
    await open_card(page)
    await page.until("!!document.querySelector('.cx-legend button.cx-line')", "the parts with a chevron")
    results[f"{t}: the detail is read when the card opens"] = DETAIL_STATE["reads"] >= 1
    c = await page.js(CHEVRONS)
    results[f"{t}: chevrons only on the parts with a group, all closed"] = c == [["system", "BUTTON", "false"], ["tools", "BUTTON", "false"], ["messages", "BUTTON", "false"], ["reasoning", "DIV", None]]
    results[f"{t}: the sizes line, once"] = await page.js("[...document.querySelectorAll('.cx-card [data-estimates]')].map(e => e.textContent)") == ["Sizes of items are estimates by characters."]

    await page.click(part_row("system"))
    await page.until("!!document.querySelector('.cx-card .cx-item')", "the system items")
    rows = await page.js(ROWS)
    results[f"{t}: opening a part shows its items, with the share of the window"] = rows == [["Rules of KAgent", "10.0K", "5 %"], ["Memory files", "12.0K", "6 %"], ["AGENTS.md", "3.6K", "2 %"]]
    results[f"{t}: the items add up to their part"] = abs(sum(float(r[1][:-1]) for r in rows) - 25.6) < 0.01
    results[f"{t}: items are not li of the legend"] = await page.js("document.querySelectorAll('.cx-legend li').length") == 4
    await page.js(toggle("system/memory"))
    await page.until("document.querySelectorAll('.cx-card .cx-item').length === 5", "the memory files")
    rows = await page.js(ROWS)
    results[f"{t}: a child level, with what is not listed as the last row"] = [r[0] for r in rows] == ["Rules of KAgent", "Memory files", "user.md", "machine.md", "and 3 more, 9.0K", "AGENTS.md"]
    indent = await page.js("['system/memory', 'system/memory/user.md'].map(p => parseFloat(getComputedStyle(document.querySelector(`[data-item=\"${p}\"]`)).paddingLeft))")
    results[f"{t}: each level is indented"] = indent[1] > indent[0] > 0

    # Keyboard: Enter on a row opens and closes it, Escape still closes the card.
    await page.js(f"document.querySelector('{part_row('tools')}').focus()")
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until(f"document.querySelector('{part_row('tools')}').getAttribute('aria-expanded') === 'true'", "Enter opens")
    rows = await page.js(ROWS)
    names = [r[0] for r in rows]
    results[f"{t}: count and note texts, and the group's 'more'"] = "files (6)" in names and "mcp__browser (2) shortened" in names and "and 212 more, 12.3K" in names
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until(f"document.querySelector('{part_row('tools')}').getAttribute('aria-expanded') === 'false'", "Enter closes")
    results[f"{t}: Enter on a row toggles it"] = True
    await page.key("Enter", "Enter", 13, text="\r")

    # A re-read (an event of the open conversation) keeps the rows open and shows the new sizes.
    reads = DETAIL_STATE["reads"]
    DETAIL_STATE["scale"] = 2
    await emit(page, state["view"])
    await page.until("document.querySelector('[data-item=\"system/memory\"] .cx-inum')?.textContent === '24.0K'", "the detail read again")
    results[f"{t}: an event reads the detail again, open rows stay open"] = DETAIL_STATE["reads"] == reads + 1 and await page.js("!!document.querySelector('[data-item=\"system/memory/user.md\"]')") \
        and await page.js(f"document.querySelector('{part_row('tools')}').getAttribute('aria-expanded')") == "true"
    DETAIL_STATE["scale"] = 1
    await emit(page, state["view"])
    await page.until("document.querySelector('[data-item=\"system/memory\"] .cx-inum')?.textContent === '12.0K'", "the first sizes again")
    reads = DETAIL_STATE["reads"]
    await page.js("window.__emit(" + json.dumps({"type": "contextUsage", "sessionId": "other", "usage": dict(state["view"], sessionId="other")}) + ")")
    await asyncio.sleep(0.2)
    results[f"{t}: another conversation's event reads nothing"] = DETAIL_STATE["reads"] == reads

    # Numbers line up: every token and percentage column ends at the same place, and the actions keep their own height.
    ends = await page.js("['.cx-num, .cx-inum', '.cx-pct, .cx-ipct'].map(s => new Set([...document.querySelectorAll('.cx-card ' + s)].map(e => Math.round(e.getBoundingClientRect().right))).size)")
    results[f"{t}: tokens and percentages line up on every level"] = ends == [1, 1]
    results[f"{t}: the two actions have their own compact height"] = await page.js("[...document.querySelectorAll('.cx-action')].map(b => b.getBoundingClientRect().height)") == [24, 24]
    size = await page.js("(() => { const c = document.querySelector('.cx-card'), l = c.querySelector('.cx-list'), a = c.querySelector('.cx-action').getBoundingClientRect(), r = c.getBoundingClientRect(); return {w: r.width, top: r.top, h: c.querySelector('.cx').getBoundingClientRect().height, vh: innerHeight, scrolls: l.scrollHeight > l.clientHeight, actionsIn: a.bottom <= r.bottom && a.top >= 0}; })()")
    results[f"{t}: 380 px wide, at most 70 % high, the list scrolls, the actions stay"] = size["w"] == 380 and size["h"] <= size["vh"] * 0.7 + 1 and size["scrolls"] and size["actionsIn"] and size["top"] >= 0
    await page.shot(f"{t}-detail-open")
    await close_card(page)
    results[f"{t}: Escape closes the card with rows open"] = True

    await env.size(400, 780)
    await asyncio.sleep(0.3)
    await open_card(page)
    await page.until("!!document.querySelector('.cx-legend button.cx-line')", "the narrow card")
    await page.click(part_row("tools"))
    narrow = await page.js("(() => { const c = document.querySelector('.cx-card'), r = c.getBoundingClientRect(), l = c.querySelector('.cx-list'); return [r.left >= 0, r.right <= innerWidth, l.scrollWidth <= l.clientWidth, document.documentElement.scrollWidth <= innerWidth]; })()")
    results[f"{t}: at 400 px: the card inside the window, no horizontal scroll"] = narrow == [True, True, True, True]
    await page.shot(f"{t}-detail-narrow")
    await close_card(page)
    await env.size(1200, 820)
    await asyncio.sleep(0.3)

    # An older daemon: today's card, no chevrons, no error.
    DETAIL_STATE["kind"] = "old"
    reads = DETAIL_STATE["reads"]
    await open_card(page)
    for _ in range(50):
        if DETAIL_STATE["reads"] > reads:
            break
        await asyncio.sleep(0.1)
    await asyncio.sleep(0.3)
    c = await page.js(CHEVRONS)
    results[f"{t}: an older daemon: today's card"] = [r[1] for r in c] == ["DIV"] * 4 and not await page.js("!!document.querySelector('.cx-card [data-estimates], .cx-card [data-not-sent], .cx-card .cx-error')")
    await close_card(page)
    DETAIL_STATE["kind"] = "full"
