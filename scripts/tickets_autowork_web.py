"""The window of ticket autowork (factory.md section 12.11): quick add in a project, a ticket with no kind, the desk on a card, the To do
column's line, Start and Stop, and out of the Inbox."""
from picker_web_lib import calls, dd_set, ticket
from tickets_web_lib import CFG, HASH, P1, P2

SET = "(el, v) => { const proto = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype; Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, v); el.dispatchEvent(new Event('input', {bubbles: true})); }"


async def type_in(page, selector, text):
    await page.js(f"(({SET}))((() => {{ const el = document.querySelector('{selector}'); el.focus(); return el; }})(), {text!r})")


async def enter(page):
    await page.key("Enter", "Enter", 13, text="\r")


def posts():
    return [c for c in calls() if c.startswith("POST /api/tickets ")]


async def open_board(env, theme, **extra):
    page = env.page
    await env.open(theme, hash=HASH, **dict(CFG, **extra))
    await page.until("!!document.querySelector('.tickets')", "the tickets view")
    await page.click_text_when(".tk-switch", "button", "Board", "the Board button")
    await page.until("document.querySelectorAll('.tk-column').length === 6 && !!document.querySelector('.tk-item')", "the board")


async def quick_add(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h} quick add"
    await env.size(w, h)
    await open_board(env, theme)
    await dd_set(page, ".dd-trigger[aria-label=Project]", P1)
    box = ".tk-column[data-state=backlog] .tk-quick input"
    await type_in(page, box, "Add a parser test")
    await enter(page)
    await page.until("!!document.querySelector('form.tk-new')", "the panel")
    form = await page.js("(() => { const f = document.querySelector('form.tk-new'); return {title: f.querySelector('#tk-new-title').value, kind: f.querySelector('input[name=tk-kind]:checked').value, project: f.querySelector('#tk-new-project').value, focus: document.activeElement.id}; })()")
    results[f"{t}: in a project it opens the panel with the title, work in a project, that project, and the done-when line focused"] = form == {"title": "Add a parser test", "kind": "project", "project": P1, "focus": "tk-new-done"}
    results[f"{t}: and sends no ticket yet; the one-line field is empty again"] = posts() == [] and await page.js(f"document.querySelector('{box}').value") == ""
    await type_in(page, "#tk-new-done", "cargo test parser passes")
    await page.until("!document.querySelector('form.tk-new button.primary').disabled", "Create on")
    await page.js("document.querySelector('form.tk-new button.primary').click()")
    await page.until("!document.querySelector('form.tk-new') && !!document.querySelector('.tk-column[data-state=backlog] .tk-item[data-key=KA-7]')", "the ticket in its column")
    results[f"{t}: Create posts it in the column's state with the kind and the line"] = posts() == ['POST /api/tickets {"title": "Add a parser test", "state": "backlog", "project": "' + P1 + '", "kind": "project", "doneWhen": ["cargo test parser passes"]}']
    await dd_set(page, ".dd-trigger[aria-label=Project]", "inbox")
    await type_in(page, ".tk-column[data-state=todo] .tk-quick input", "Back up the keys")
    await enter(page)
    await page.until("!!document.querySelector('.tk-item[data-key=IN-2]')", "the quick-added ticket")
    results[f"{t}: in the Inbox it makes the ticket at once, with no kind and no panel"] = posts()[-1] == 'POST /api/tickets {"title": "Back up the keys", "state": "todo", "project": null}' and await page.js("!document.querySelector('form.tk-new')")


async def autowork(env, results, theme, w, h):
    await quick_add(env, results, theme, w, h)
