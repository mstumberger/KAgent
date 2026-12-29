"""The window of ticket autowork (factory.md section 12.11): quick add in a project, a ticket with no kind, the desk on a card, the To do
column's line, Start and Stop, and out of the Inbox."""
import asyncio
import json
from picker_web_lib import ROUTES, calls, dd_set, ticket
from picker_fixtures_web_lib import CALLS, TICKETS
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
    results[f"{t}: for the backlog, where nothing is planned, the panel says nothing about planning"] = not await page.js("!!document.querySelector('[data-testid=tk-new-planned]')")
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


def desk_of(phase, reason="", position=None, can_start=False):
    return {"phase": phase, "position": position, "reason": reason, "canStart": can_start}


def desk_view(key, phase="waiting", **extra):
    base = {"key": key, "kind": "project", "phase": phase, "round": 0, "reason": "", "planRun": None, "planSession": None, "buildRun": None, "security": False, "securityPaths": [],
            "plan": None, "planHash": None, "stale": False, "autoPlan": True, "canPlan": False, "canGo": False, "planBlocked": None, "build": "single", "teamWorkflow": "team-ticket"}
    base.update(extra)
    return base


def work(key, title, desk=None, state="todo", **extra):
    extra = dict(dict(kind="project", doneWhen=["it works"]), **extra)
    return ticket(key, title, state, P1, **(dict(extra, desk=desk) if desk else extra))


def board_tickets():
    return [work("KA-1", "Waits in the queue", desk_of("queued", "the queue is paused", 2)),
            work("KA-2", "Being planned", desk_of("planning")),
            work("KA-3", "Held by the switch", desk_of("held", "the switch of this project is off", can_start=True)),
            work("KA-4", "Being built", desk_of("building"), "in_progress"),
            ticket("KA-5", "Made by quick add", "todo", P1),
            ticket("IN-1", "In the Inbox with no kind", "backlog", None)]


def stop_routes(method, path, body):
    """The stand-in of what Start and Stop call (api.md): the calls are recorded, the answers are empty."""
    if method == "POST" and (path.endswith("/desk/start") or path.endswith("/stop")):
        CALLS.append(f"POST {path} {json.dumps(body)}")
        return 200, {}
    return None


def move_route(method, path, body):
    """The stand-in of Move to project (factory.md section 12.11; the daemon's rules are tested in tickets/tests_move.rs)."""
    if method != "POST" or not path.endswith("/move"):
        return None
    CALLS.append(f"POST {path} {json.dumps(body)}")
    old = next(t for t in TICKETS["tickets"] if t["key"] == path.split("/")[3])
    new = dict(old, key="KA-20", project=body["project"], kind=body["kind"], doneWhen=body.get("doneWhen") or old["doneWhen"])
    old["state"] = "dropped"
    TICKETS["tickets"].append(new)
    return 201, {"ticket": new, "from": old}


ROUTES.append(stop_routes)
ROUTES.append(move_route)


async def board_states(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h} autowork"
    await env.size(w, h)
    await open_board(env, theme, tickets=board_tickets())
    mark = lambda key: page.js(f"document.querySelector('.tk-item[data-key={key}] [data-phase]')?.textContent ?? ''")
    results[f"{t}: each card shows what the desk does with it"] = [await mark(k) for k in ("KA-1", "KA-2", "KA-3", "KA-4")] == ["queued 2nd", "planning", "held: the switch of this project is off", "building"]
    results[f"{t}: a ticket with no kind says it will not start, in a project and in the Inbox, never ready"] = await page.js("['KA-5', 'IN-1'].every(k => { const c = document.querySelector(`.tk-item[data-key=${k}]`); return c.textContent.includes('No kind: will not start') && !c.querySelector('.tk-ready'); })")
    kinds = "[...document.querySelectorAll('.tk-item[data-key={key}] .tk-nokind-pick button')].map(b => b.dataset.kind)"
    results[f"{t}: the picker offers work and this computer in a project, only this computer in the Inbox"] = await page.js(kinds.format(key="KA-5")) == ["project", "self", "machine"] and await page.js(kinds.format(key="IN-1")) == ["machine"]
    await page.shot(f"autowork-board-{theme}-{w}")
    await page.js("document.querySelector('.tk-item[data-key=IN-1] [data-kind=machine]').focus()")
    await page.key("Enter", "Enter", 13, text="\r")
    await asyncio.sleep(0.6)
    sent = [c for c in calls() if "/api/tickets/IN-1" in c and not c.startswith("GET")]
    results[f"{t}: one key press on a kind saves it, and the card does not open"] = len(sent) == 1 and '"kind": "machine"' in sent[0] and not await page.js("!!document.querySelector('aside.tk-detail')")


async def start_stop(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h} start and stop"
    await env.size(w, h)
    views = {"KA-1": desk_view("KA-1"), "KA-2": desk_view("KA-2", "planning", planRun="c9", planSession="s9"), "KA-3": desk_view("KA-3"), "KA-4": desk_view("KA-4", "building", buildRun="run_9")}
    await open_board(env, theme, tickets=board_tickets(), ticket_desk=views)

    async def pane(key):
        await page.js(f"document.querySelector('.tk-item[data-key={key}]').click()")
        await page.until(f"document.querySelector('aside.tk-detail')?.dataset.key === '{key}' && !!document.querySelector('.tk-desk .tk-desk-actions')", f"the desk of {key}")

    names = "[...document.querySelectorAll('.tk-desk-actions button')].map(b => b.textContent)"

    async def press(label, path):
        await page.js(f"[...document.querySelectorAll('.tk-desk-actions button')].find(b => b.textContent === '{label}').click()")
        for _ in range(40):
            if any(path in c for c in calls()):
                return True
            await asyncio.sleep(0.1)
        return False

    await pane("KA-3")
    why = await page.js("document.querySelector('.tk-desk-why')?.textContent ?? ''")
    results[f"{t}: the pane of a held ticket says why and offers Start"] = "held: the switch of this project is off" in why and "Start" in await page.js(names)
    results[f"{t}: Start asks the desk to queue it"] = await press("Start", "POST /api/tickets/KA-3/desk/start")
    await pane("KA-2")
    results[f"{t}: Stop of a plan run stops that subagent of the desk's session"] = await press("Stop", "POST /api/sessions/s9/subagents/c9/stop")
    await pane("KA-4")
    results[f"{t}: Stop of a build stops its run"] = await press("Stop", "POST /api/runs/run_9/stop")
    await pane("KA-1")
    why = await page.js("document.querySelector('.tk-desk-why')?.textContent ?? ''")
    results[f"{t}: a queued ticket says its place and the reason it waits"] = "queued 2nd" in why and "the queue is paused" in why
    ok = await press("Stop (back to Backlog)", "/api/tickets/KA-1")
    results[f"{t}: Stop of a queued ticket moves it back to the backlog"] = ok and any('"state": "backlog"' in c and "/api/tickets/KA-1" in c for c in calls())
    results[f"{t}: the pane does not make the page scroll sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth")


async def todo_hint(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h} todo hint"
    await env.size(w, h)
    await open_board(env, theme, tickets=board_tickets())
    await dd_set(page, ".dd-trigger[aria-label=Project]", P1)
    text = "[...document.querySelectorAll('.tk-column[data-state=todo] .tk-hint [data-hint]')].map(p => p.dataset.hint)"
    results[f"{t}: with the switch off the To do column says a move starts nothing and links to the switch"] = await page.js(text) == ["off"] and "starts nothing" in await page.js("document.querySelector('.tk-hint').textContent")
    switched = [dict(x, autoStart=x.get("path") == P1) for x in CFG["ticket_projects"]]
    await open_board(env, theme, tickets=board_tickets(), ticket_projects=switched)
    await dd_set(page, ".dd-trigger[aria-label=Project]", P1)
    results[f"{t}: the daemon's word that it is on shows the other line, whatever the settings' keys spell"] = await page.js(text) == ["on"]
    await open_board(env, theme, tickets=board_tickets())
    await dd_set(page, ".dd-trigger[aria-label=Project]", P1)
    await page.js("document.querySelector('.tk-hint button').click()")
    await page.until("location.pathname.includes('projects') && !document.querySelector('.tk-column')", "settings, projects")
    results[f"{t}: the link opens Settings, Projects"] = "projects" in await page.js("location.pathname + location.hash")
    await open_board(env, theme, tickets=board_tickets())
    await dd_set(page, ".dd-trigger[aria-label=Project]", P1)
    await type_in(page, ".tk-column[data-state=todo] .tk-quick input", "Add a parser test")
    await enter(page)
    await page.until("!!document.querySelector('[data-testid=tk-new-planned]')", "the note on the panel")
    results[f"{t}: where the switch is off the panel says a new ready ticket is still planned at once"] = "still planned at once" in await page.js("document.querySelector('[data-testid=tk-new-planned]').textContent")


async def move_out(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h} out of the Inbox"
    await env.size(w, h)
    lined = ticket("IN-2", "Has its lines already", "backlog", None, doneWhen=["a model wrote <this>"])
    await open_board(env, theme, tickets=board_tickets() + [lined], ticket_desk={k: desk_view(k) for k in ("KA-1", "KA-20", "IN-1", "IN-2")})
    open_ = lambda key: page.js(f"document.querySelector('.tk-item[data-key={key}]').click()")
    await open_("KA-1")
    await page.until("document.querySelector('aside.tk-detail')?.dataset.key === 'KA-1'", "a ticket in a project")
    results[f"{t}: a ticket in a project has no Move"] = not await page.js("!!document.querySelector('.tk-moveout')")
    await open_("IN-2")
    await page.until("!!document.querySelector('.tk-moveout [data-testid=tk-move-copied]')", "the copied lines")
    results[f"{t}: the block shows the done-when lines it will copy"] = await page.js("[...document.querySelectorAll('[data-testid=tk-move-copied] li')].map(l => l.textContent)") == ["a model wrote <this>"]
    await open_("IN-1")
    await page.until("document.querySelector('aside.tk-detail')?.dataset.key === 'IN-1' && !!document.querySelector('.tk-moveout')", "the move block")
    button = "[...document.querySelectorAll('.tk-moveout button')].find(b => b.textContent === 'Move')"
    results[f"{t}: Move is off until a project is picked and there is a done-when line"] = await page.js(f"{button}.disabled")
    await dd_set(page, "#tk-move-project", P1)
    results[f"{t}: with no done-when line on the ticket Move stays off"] = await page.js(f"{button}.disabled")
    await type_in(page, "#tk-move-done", "the parser test passes")
    await page.until(f"!{button}.disabled", "Move on")
    results[f"{t}: the block fits the pane and the page does not scroll sideways"] = await page.js("(() => { const d = document.querySelector('.tk-moveout').getBoundingClientRect(), a = document.querySelector('aside.tk-detail').getBoundingClientRect(); return d.right <= a.right + 1 && document.documentElement.scrollWidth <= innerWidth; })()")
    await page.shot(f"move-out-{theme}-{w}")
    await page.js(f"{button}.focus()")
    await enter(page)
    await page.until("document.querySelector('aside.tk-detail')?.dataset.key === 'KA-20'", "the new ticket")
    sent = [c for c in calls() if c.endswith("}") and "/api/tickets/IN-1/move" in c]
    results[f"{t}: Move sends the project, the kind and the line once, and opens the new ticket"] = len(sent) == 1 and json.loads(sent[0].split(" ", 2)[2]) == {"project": P1, "kind": "project", "doneWhen": ["the parser test passes"]}
    results[f"{t}: the Inbox ticket leaves the backlog"] = await page.js("!document.querySelector('.tk-column[data-state=backlog] .tk-item[data-key=IN-1]')")


async def autowork(env, results, theme, w, h):
    await quick_add(env, results, theme, w, h)
    await board_states(env, results, theme, w, h)
    await start_stop(env, results, theme, w, h)
    await todo_hint(env, results, theme, w, h)
    await move_out(env, results, theme, w, h)
