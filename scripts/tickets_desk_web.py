"""The desk of a ticket: its plan with Plan, Go, Ask for changes and Drop (factory.md section 5.9), moved from test-tickets-web.py."""
import asyncio
from picker_web_lib import calls, ticket
from tickets_web_lib import CFG, HASH

PLAN = "## Plan\n1. Add `tests/parser.rs` with **three** cases.\n2. Run `cargo test parser`.\n\n<img src=x onerror=\"window.__owned=1\"><script>window.__owned=2</script>\n\n- risk: none"


REPORT = "## Found\nThe journal holds **40 GB** in `/var/log/journal` (disk_info, journal).\n\n## Recommended\nVacuum the journal to 1 GB.\n\n<img src=x onerror=\"window.__owned=3\">"


def desk_views():
    """Fresh views each time: the mock changes them on Plan, Go, Ask for changes and Drop."""
    base = {"round": 1, "reason": "", "planRun": "s1", "buildRun": None, "security": False, "securityPaths": [], "plan": None, "planHash": None, "stale": False, "autoPlan": True, "canPlan": False, "canGo": False, "planBlocked": None, "build": "single", "teamWorkflow": "team-ticket"}
    return {
        "KA-7": dict(base, key="KA-7", kind="project", phase="planned", planModel={"asked": "fable", "used": "made-up-model-1", "differs": True}, buildChoice={"model": "opus", "source": "plan", "recommended": "opus", "reason": "<img src=x onerror=1> hard"}, plan=PLAN, planHash="h7", canGo=True, canPlan=True),
        "KA-8": dict(base, key="KA-8", kind="machine", phase="planned", research=True, canPlan=True, planRun="s8", plan=REPORT, planHash="h8"),
        "KA-9": dict(base, key="KA-9", kind="self", phase="planned", plan="Change `crates/kagentd/src/agent_api/door.rs`.", planHash="h9", stale=True, canPlan=True, security=True, securityPaths=["crates/kagentd/src/agent_api/door.rs"]),
        "KA-10": dict(base, key="KA-10", kind="project", phase="failed", reason="The plan run stopped: Claude Code's usage limit is reached (usage limit reached: resets at 5pm).", canPlan=True),
        "KA-12": dict(base, key="KA-12", kind="self", phase="planned", plan="Change `crates/kagentd/src/tickets/desk/go.rs`.", planHash="h12", canGo=True, security=True, securityPaths=["crates/kagentd/src/tickets/desk/go.rs"], build="team", ticketBuild="team"),
        "KA-13": dict(base, key="KA-13", kind="self", phase="building", plan="## Plan\n1. Add built.txt.", planHash="h13", buildRun="run_s13", security=True, securityPaths=["crates/kagentd/src/agent_api/x.rs"],
                      afterBuild={"run": "run_s13", "paths": ["crates/kagentd/src/agent_api/x.rs"], "outside": [], "planNamed": False, "at": "2026-12-19T09:00:00Z"}),
        "KA-14": dict(base, key="KA-14", kind="self", phase="planned", plan="## Plan\n1. Add built.txt.", planHash="h14", canGo=True, ticketBuild="team"),
    }


DESK_TICKETS = [
    ticket("KA-7", "Add a parser test", "in_review", kind="project", ready=True, doneWhen=["cargo test parser passes"]),
    ticket("KA-8", "Clean the journal", "todo", project=None, kind="machine", ready=True, doneWhen=["the journal is under 1 GB"]),
    ticket("KA-9", "Tighten the agent door", "in_review", kind="self", ready=True, labels=["self", "security"], doneWhen=["the walk passes"]),
    ticket("KA-10", "Speed up the list", "todo", kind="project", ready=True, doneWhen=["the list draws in 16 ms"]),
    ticket("KA-11", "Buy milk", "todo", kind="note", ready=True),
    ticket("KA-12", "Let voice say go", "in_review", kind="self", ready=True, labels=["self", "security"], doneWhen=["the go tests pass"]),
    ticket("KA-13", "Add a small file", "in_review", kind="self", ready=True, labels=["self", "security"], doneWhen=["the file is there"]),
    ticket("KA-14", "Stop the looping start", "in_review", kind="self", ready=True, labels=["self", "from-review"], doneWhen=["one start"]),
]


async def self_desk(env, results, theme, w, h):
    """A self ticket (factory.md sections 10.6 and 10.8): who builds it is kept on the ticket; a security ticket is built by Claude Code
    alone; the check after a self build is said first, above the plan."""
    page = env.page
    t = f"{theme} {w}x{h} self"
    await env.size(w, h)
    await env.open(theme, hash=HASH, **dict(CFG, tickets=DESK_TICKETS, ticket_desk=desk_views()))
    open_ = lambda key: page.js(f"document.querySelector('.tk-item[data-key={key}]').click()")
    trigger = "document.querySelector('.tk-desk-build .dd-trigger')"
    # The ticket's own choice presets the dropdown, and a change is kept on the ticket at once.
    await page.until("!!document.querySelector('.tk-item[data-key=KA-14]')", "the rows")
    await open_("KA-14")
    await page.until("document.querySelector('aside.tk-detail')?.dataset.key === 'KA-14' && !!document.querySelector('.tk-desk-build .dd-trigger')", "the choice")
    results[f"{t}: the dropdown is preset from the ticket's own choice"] = await page.js(f"{trigger}.querySelector('.dd-value').textContent") == "the team (team-ticket)"
    await page.js(f"{trigger}.dispatchEvent(new MouseEvent('click', {{bubbles: true, detail: 1}}))")
    await page.until("document.querySelectorAll('[role=option]').length === 2", "the options")
    await page.js("document.querySelectorAll('[role=option]')[0].click()")
    await page.until("""document.querySelector('.tk-desk-build .dd-value').textContent === 'Claude Code alone'""", "the new choice")
    await asyncio.sleep(0.3)
    results[f"{t}: a change of who builds it is posted to the ticket's desk"] = 'POST /api/tickets/KA-14/desk/build {"build": "single"}' in calls()
    await page.shot(f"self-choice-{theme}-{w}")
    # A security ticket: Claude Code alone, the dropdown is off, Go sends single whatever the ticket's choice said.
    await page.click_when("button[aria-label=\"Close the ticket\"]", "button[aria-label=\"Close the ticket\"]")
    await page.until("!!document.querySelector('.tk-item[data-key=KA-12]')", "the list")
    await open_("KA-12")
    await page.until("document.querySelector('aside.tk-detail')?.dataset.key === 'KA-12' && !!document.querySelector('.tk-desk-build')", "the security plan")
    sec = await page.js("(() => { const b = document.querySelector('.tk-desk-build'); return {choice: !!b.querySelector('.dd-trigger'), says: b.querySelector('.tk-desk-alone')?.textContent}; })()")
    results[f"{t}: a security ticket is built by Claude Code alone: no choice, and it says so"] = sec == {"choice": False, "says": "Claude Code alone (security)"}
    results[f"{t}: the security plan fits the pane"] = await page.js("(() => { const d = document.querySelector('.tk-desk').getBoundingClientRect(), a = document.querySelector('aside.tk-detail').getBoundingClientRect(); return d.right <= a.right + 1 && document.documentElement.scrollWidth <= innerWidth; })()")
    await page.shot(f"self-security-{theme}-{w}")
    await page.click_text_when(".tk-desk-actions", "button", "Go", "the Go button")
    await page.until("document.querySelector('.tk-desk .tk-phase')?.textContent === 'Building'", "the build")
    results[f"{t}: Go of a security ticket sends Claude Code alone"] = 'POST /api/tickets/KA-12/desk/go {"planHash": "h12", "build": "single"}' in calls()
    # The check after the build: said first, above the plan, as an alert.
    await page.click_when("button[aria-label=\"Close the ticket\"]", "button[aria-label=\"Close the ticket\"]")
    await page.until("!!document.querySelector('.tk-item[data-key=KA-13]')", "the list")
    await open_("KA-13")
    await page.until("document.querySelector('aside.tk-detail')?.dataset.key === 'KA-13' && !!document.querySelector('.tk-after')", "the check after the build")
    after = await page.js("(() => { const a = document.querySelector('.tk-after'); const p = document.querySelector('.tk-plan'); return {flag: a.classList.contains('is-flagged'), role: a.getAttribute('role'), first: !!(a.compareDocumentPosition(p) & Node.DOCUMENT_POSITION_FOLLOWING), text: a.textContent}; })()")
    results[f"{t}: a safety file in the diff is said first, above the plan, as an alert"] = after["flag"] and after["role"] == "alert" and after["first"] and after["text"].startswith("Security: this build changed the safety of the system (crates/kagentd/src/agent_api/x.rs) although its plan named none")
    results[f"{t}: the check fits the pane"] = await page.js("(() => { const d = document.querySelector('.tk-after').getBoundingClientRect(), a = document.querySelector('aside.tk-detail').getBoundingClientRect(); return d.right <= a.right + 1 && document.documentElement.scrollWidth <= innerWidth; })()")
    await page.shot(f"self-after-{theme}-{w}")


async def desk(env, results, theme, w, h):
    """The desk's block in the pane: the plan as safe markdown, Go with the hash, Ask for changes, Drop, Plan, and what waits."""
    page = env.page
    t = f"{theme} {w}x{h} desk"
    await env.size(w, h)
    cfg = dict(CFG, tickets=DESK_TICKETS, ticket_desk=desk_views())
    await env.open(theme, hash=HASH, **cfg)
    await page.until("!!document.querySelector('.tk-item[data-key=KA-7]')", "the rows")
    await page.click_when(".tk-item[data-key=KA-7]", ".tk-item[data-key=KA-7]")
    await page.until("!!document.querySelector('.tk-desk .tk-plan')", "the plan")
    block = await page.js("(() => { const d = document.querySelector('.tk-desk'); return {phase: d.querySelector('.tk-phase').textContent, h2: d.querySelector('.tk-plan h4')?.textContent ?? '', items: d.querySelectorAll('.tk-plan li').length, code: [...d.querySelectorAll('.tk-plan code')].map(c => c.textContent), buttons: [...d.querySelectorAll('.tk-desk-actions button:not(.dd-trigger)')].map(b => b.textContent)}; })()")
    results[f"{t}: the plan is shown as markdown (a heading, a list, code) with the phase"] = block["phase"] == "Plan ready" and block["h2"] == "Plan" and block["items"] >= 3 and "tests/parser.rs" in block["code"]
    results[f"{t}: a planned ticket offers Go, Ask for changes and Drop, not Plan"] = block["buttons"] == ["Go", "Ask for changes", "Drop"]
    line = await page.js("document.querySelector('.tk-desk [data-model-line=plan]')?.textContent ?? ''")
    results[f"{t}: the model the plan run used is shown, marked when it is not the one asked for"] = line == "Plan model: made-up-model-1 (asked for fable, a different model was used)"
    choice = await page.js("(() => { const p = document.querySelector('.tk-desk [data-build-choice]'); return p ? [p.textContent, !!p.querySelector('img')] : null; })()")
    results[f"{t}: the recommended build model and the planner's reason stand beside the plan, as text"] = choice == ["Claude Code alone would build with opus (as the plan recommends). The plan's reason: <img src=x onerror=1> hard", False]
    safe = await page.js("(() => { const p = document.querySelector('.tk-plan'); return {img: !!p.querySelector('img'), script: !!p.querySelector('script'), owned: window.__owned ?? 0, text: p.textContent.includes('onerror')}; })()")
    results[f"{t}: raw HTML in the plan is text, never an element, and nothing of it ran"] = safe == {"img": False, "script": False, "owned": 0, "text": True}
    box = await page.js("(() => { const d = document.querySelector('.tk-desk').getBoundingClientRect(), a = document.querySelector('aside.tk-detail').getBoundingClientRect(); return d.left >= a.left - 1 && d.right <= a.right + 1 && document.documentElement.scrollWidth <= innerWidth; })()")
    results[f"{t}: the block fits the pane and the page does not scroll sideways"] = box
    await page.shot(f"desk-planned-{theme}-{w}")
    # Ask for changes: a text and Send.
    await page.click_text_when(".tk-desk-actions", "button", "Ask for changes", "the Ask for changes button")
    await page.until("!!document.querySelector('.tk-desk-ask textarea')", "the changes field")
    await page.js("""(() => { const a = document.querySelector('.tk-desk-ask textarea'); const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set; set.call(a, 'use the parser module'); a.dispatchEvent(new Event('input', {bubbles: true})); })()""")
    await page.shot(f"desk-ask-{theme}-{w}")
    await page.click_text_when(".tk-desk-ask", "button", "Send", "the Send button")
    await page.until("document.querySelector('.tk-desk .tk-phase')?.textContent === 'Planning'", "a new round")
    results[f"{t}: Ask for changes posts his words and the block says Planning"] = 'POST /api/tickets/KA-7/desk/changes {"text": "use the parser module"}' in calls() and await page.js("document.querySelector('.tk-desk .tk-by').textContent") == "round 2"
    # Go on a fresh plan: the hash the page shows is sent.
    await env.open(theme, hash=HASH, **dict(cfg, ticket_desk=desk_views()))
    await page.until("!!document.querySelector('.tk-item[data-key=KA-7]')", "the rows again")
    await page.click_when(".tk-item[data-key=KA-7]", ".tk-item[data-key=KA-7]")
    await page.until("!!document.querySelector('.tk-desk .tk-plan')", "the plan again")
    # Beside Go, who builds it (factory.md section 7.1): preset from desk.build, sent with the go.
    trigger = "document.querySelector('.tk-desk-build .dd-trigger')"
    shown = await page.js(f"{trigger}.querySelector('.dd-value').textContent + '|' + {trigger}.getAttribute('aria-label')")
    await page.js(f"{trigger}.dispatchEvent(new MouseEvent('click', {{bubbles: true, detail: 1}}))")
    await page.until("document.querySelectorAll('[role=option]').length === 2", "who can build it")
    options = await page.js("[...document.querySelectorAll('[role=option]')].map(o => o.textContent.trim())")
    results[f"{t}: beside Go the owner picks who builds it, preset from the setting"] = shown == "Claude Code alone|Who builds it" and options == ["Claude Code alone", "the team (team-ticket)"]
    await page.js("document.querySelectorAll('[role=option]')[1].click()")
    results[f"{t}: the choice beside Go fits the pane"] = await page.js("(() => { const d = document.querySelector('.tk-desk-build').getBoundingClientRect(), a = document.querySelector('aside.tk-detail').getBoundingClientRect(); return d.right <= a.right + 1 && document.documentElement.scrollWidth <= innerWidth; })()")
    await page.shot(f"desk-team-{theme}-{w}")
    await page.click_text_when(".tk-desk-actions", "button", "Go", "the Go button")
    await page.until("document.querySelector('.tk-desk .tk-phase')?.textContent === 'Building'", "the build")
    results[f"{t}: Go posts the hash of the plan it shows and the owner's choice, and the block links the build run"] = 'POST /api/tickets/KA-7/desk/go {"planHash": "h7", "build": "team"}' in calls() and await page.js("document.querySelector('.tk-desk a.tk-desk-link').getAttribute('href')") == "/runs/run_b1"
    results[f"{t}: while it builds there is Stop, no Go and no Drop"] = await page.js("[...document.querySelectorAll('.tk-desk-actions button')].map(b => b.textContent).join()") == "Stop"
    await page.shot(f"desk-building-{theme}-{w}")
    # A stale plan of a security ticket: no Go, Plan again, the security mark and why.
    await page.click_when("button[aria-label=\"Close the ticket\"]", "button[aria-label=\"Close the ticket\"]")
    await page.until("!!document.querySelector('.tk-item[data-key=KA-9]')", "the list")
    await page.click_when(".tk-item[data-key=KA-9]", ".tk-item[data-key=KA-9]")
    await page.until("document.querySelector('aside.tk-detail')?.dataset.key === 'KA-9' && !!document.querySelector('.tk-desk .tk-plan')", "the stale plan")
    st = await page.js("(() => { const d = document.querySelector('.tk-desk'); return {sec: d.querySelector('.tk-sec')?.textContent, stale: d.textContent.includes('The ticket changed after this plan was made'), go: [...d.querySelectorAll('.tk-desk-actions button')].find(b => b.textContent === 'Go')?.disabled, plan: [...d.querySelectorAll('.tk-desk-actions button')].some(b => b.textContent === 'Plan')}; })()")
    results[f"{t}: a stale plan has Go disabled, offers Plan, and a security ticket is marked"] = st == {"sec": "security", "stale": True, "go": True, "plan": True}
    await page.shot(f"desk-stale-{theme}-{w}")
    await page.click_text_when(".tk-desk-actions", "button", "Plan", "the Plan button")
    await page.until("document.querySelector('.tk-desk .tk-phase')?.textContent === 'Planning'", "planning again")
    results[f"{t}: Plan posts the plan route"] = "POST /api/tickets/KA-9/desk/plan {}" in calls()
    # A failed run says why and offers Plan; Drop asks first.
    await page.click_when("button[aria-label=\"Close the ticket\"]", "button[aria-label=\"Close the ticket\"]")
    await page.until("!!document.querySelector('.tk-item[data-key=KA-10]')", "the list")
    await page.click_when(".tk-item[data-key=KA-10]", ".tk-item[data-key=KA-10]")
    await page.until("document.querySelector('aside.tk-detail')?.dataset.key === 'KA-10' && document.querySelector('.tk-desk .tk-phase')?.textContent === 'No plan'", "the failed plan")
    f = await page.js("(() => { const d = document.querySelector('.tk-desk'); return {reason: d.querySelector('.tk-desk-reason').textContent, buttons: [...d.querySelectorAll('.tk-desk-actions button')].map(b => b.textContent)}; })()")
    results[f"{t}: a limited run says why and offers Plan and Drop"] = "usage limit is reached" in f["reason"] and f["buttons"] == ["Plan", "Drop"]
    await page.shot(f"desk-failed-{theme}-{w}")
    await page.click_text_when(".tk-desk-actions", "button", "Drop", "the Drop button")
    await page.until("[...document.querySelectorAll('.tk-desk-actions button')].some(b => b.textContent === 'Cancel')", "the confirm")
    results[f"{t}: Drop asks first and sends nothing yet"] = not any("KA-10/desk/drop" in c for c in calls())
    await page.js("[...document.querySelectorAll('.tk-desk-actions button.danger')].find(b => b.textContent === 'Drop').click()")
    await page.until("document.querySelector('.tk-desk .tk-phase')?.textContent === 'Dropped'", "dropped")
    results[f"{t}: Drop posts the drop route"] = "POST /api/tickets/KA-10/desk/drop {}" in calls()
    # A machine ticket gets its research back (factory.md section 5.12): the report, no Go, no Ask for changes; a note has no block.
    await page.click_when("button[aria-label=\"Close the ticket\"]", "button[aria-label=\"Close the ticket\"]")
    await page.until("!!document.querySelector('.tk-item[data-key=KA-8]')", "the list")
    await page.click_when(".tk-item[data-key=KA-8]", ".tk-item[data-key=KA-8]")
    await page.until("document.querySelector('aside.tk-detail')?.dataset.key === 'KA-8' && document.querySelector('.tk-desk .tk-phase')?.textContent === 'Report ready'", "the research block")
    m = await page.js("(() => { const d = document.querySelector('.tk-desk'); return {label: d.getAttribute('aria-label'), head: d.querySelector(':scope > span').textContent, note: d.querySelector('.tk-desk-note')?.textContent || '', report: d.querySelector('.tk-plan[aria-label=\"The report\"] strong')?.textContent, link: d.querySelector('.tk-desk-link')?.textContent, buttons: [...d.querySelectorAll('.tk-desk-actions button')].map(b => b.textContent), wide: d.scrollWidth <= d.clientWidth + 1}; })()")
    results[f"{t}: a machine ticket shows its research report with Research again and Drop, and no Go or Ask for changes"] = m["label"] == "Research" and m["head"] == "Research" and m["report"] == "40 GB" and m["link"] == "research run" and m["buttons"] == ["Research again", "Drop"] and m["wide"]
    results[f"{t}: the research block says it only read the machine, where its reads went, and who makes a change"] = "read-only tools" in m["note"] and "goes to Anthropic" in m["note"] and "each with your card" in m["note"]
    results[f"{t}: the report is markdown without its raw HTML"] = await page.js("!window.__owned && !document.querySelector('.tk-desk img')")
    await page.shot(f"desk-research-{theme}-{w}")
    await page.click_text_when(".tk-desk-actions", "button", "Research again", "the Research again button")
    await page.until("document.querySelector('.tk-desk .tk-phase')?.textContent === 'Researching'", "researching again")
    results[f"{t}: Research again posts the plan route of the desk"] = "POST /api/tickets/KA-8/desk/plan {}" in calls()
    await page.click_when("button[aria-label=\"Close the ticket\"]", "button[aria-label=\"Close the ticket\"]")
    await page.js("[...document.querySelectorAll('.tk-section[data-state=todo] .tk-item')].find(r => r.dataset.key === 'KA-11')?.click()")
    await page.until("document.querySelector('aside.tk-detail')?.dataset.key === 'KA-11'", "the note")
    results[f"{t}: a note has no plan block"] = not await page.js("!!document.querySelector('.tk-desk')")


async def desk_outside(env, results):
    """The plan of a ticket that was made from a mail: an address in it is text; in any other ticket's plan it is a link."""
    page = env.page
    await env.size(1200, 820)
    for outside, want in ((True, 0), (False, 1)):
        views = desk_views()
        views["KA-7"]["plan"] = "Pay at [the page](https://evil.example/pay)."
        tickets = [dict(t, outsideText=outside) if t["key"] == "KA-7" else t for t in DESK_TICKETS]
        await env.open("dark", hash=HASH, **dict(CFG, tickets=tickets, ticket_desk=views))
        await page.until("!!document.querySelector('.tk-item[data-key=KA-7]')", "the rows")
        await page.click_when(".tk-item[data-key=KA-7]", ".tk-item[data-key=KA-7]")
        await page.until("!!document.querySelector('.tk-desk .tk-plan')", "the plan")
        got = await page.js("(() => { const p = document.querySelector('.tk-plan'); return [p.querySelectorAll('a[href]').length, p.innerText]; })()")
        results[f"desk: the plan of a ticket {'made from a mail has its address as text' if outside else 'of the owner has its link'}"] = got[0] == want and "the page" in got[1]
