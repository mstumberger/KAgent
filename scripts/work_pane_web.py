"""The work panes, the narrow sheet and the widget of the work panel (moved from test-work-web.py)."""
import asyncio
import picker_web_lib as lib
from picker_web_lib import calls, opened, reads, set_task
from work_web_lib import LOG, WORK, emit, kids, section

async def pane_checks(env, results, theme):
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    await env.open(theme, **WORK)
    await kids(page, ("c1", "Disk usage", "explore", "running"), ("c2", "Memory usage", "general", "done"))
    await page.until("!!document.querySelector('.agent-card')", "the cards of the transcript")
    results[f"{t}: no pane while no tab is open, and the 380 px are not reserved"] = await page.js("!document.querySelector('aside.side-pane') && !document.querySelector('main.with-pane')")
    full = await page.js("Math.round(document.querySelector('.view').getBoundingClientRect().width)")
    n = len(opened())
    await page.click_when(".agent-card[data-child=c1] .agent-open", ".agent-card[data-child=c1] .agent-open")
    await page.until("!!document.querySelector('aside.side-pane')", "the Subagent tab")
    lay = await lib.measured(page, results, f"{t}: the pane beside the view", "(() => { const p = document.querySelector('aside.side-pane').getBoundingClientRect(), v = document.querySelector('.view').getBoundingClientRect(), m = document.querySelector('main'); return {pane: Math.round(p.width), view: Math.round(v.width), row: getComputedStyle(m).flexDirection, cls: m.className, right: Math.round(innerWidth - p.right), border: getComputedStyle(document.querySelector('aside.side-pane')).borderLeftWidth}; })()")
    results[f"{t}: a click on an Agents card opens the Subagent tab and the conversation stays"] = lay["pane"] == 380 and lay["row"] == "row" and lay["cls"] == "with-pane" and await page.js("!!document.querySelector('form.composer') && !document.querySelector('.agent-readonly')")
    results[f"{t}: the view gives the pane its 380 px and keeps the rest"] = lay["view"] == full - 380 and lay["border"] == "1px"
    await page.until("document.querySelector('.pane-subagent .bubble') !== null", "the child's messages")
    results[f"{t}: the tab reads the child session once and shows its messages as bubbles, no composer in the pane; the message box of steering.md is a form of its own"] = opened()[n:] == ["c1"] and await page.js("[...document.querySelectorAll('.pane-subagent .bubble .content')].map(e => e.textContent)") == ["Find what uses the disk", "du says /var holds 12 GB"] and await page.js("!document.querySelector('aside.side-pane form.composer')")
    await lib.in_themes(page, results, f"{t}: one tab has a header with its icon, its title and a Close button", "(() => { const h = document.querySelector('.side-head'); return Math.round(h.getBoundingClientRect().height) === 32 && !!h.querySelector('.side-icon svg') && h.querySelector('.side-title').textContent === 'Disk usage' && h.querySelector('.side-close').getAttribute('aria-label') === 'Close' && !document.querySelector('.side-tabs'); })()")
    results[f"{t}: the line of the child shows title, profile, state, time and Stop"] = await page.js("(() => { const l = document.querySelector('.pane-subagent .pane-line'); return l.textContent.includes('Disk usage') && l.textContent.includes('explore') && l.textContent.includes('running') && !!l.querySelector('.work-stop'); })()")
    await page.shot(f"pane-subagent-{theme}")
    # a live message arrives by events and the pane follows the end
    await emit(page, {"type": "messageAppended", "sessionId": "c1", "message": {"role": "assistant", "content": "second answer"}})
    results[f"{t}: a message of the child that arrives by event shows in the pane"] = await page.js("[...document.querySelectorAll('.pane-subagent .bubble .content')].pop().textContent") == "second answer"
    # --- more tabs: a tab bar (a finished child opens from its transcript card: the
    # Agents section lists the live ones only, work-windows.md section 5.2)
    await page.click("body")
    await page.click(".work-capsule")
    await page.click_when(".agent-card[data-child=c2] .agent-open", ".agent-card[data-child=c2] .agent-open")
    await page.click_when(".task-row[data-task=bg_run] .work-line-main", ".task-row[data-task=bg_run] .work-line-main")
    await page.click_when(".plan-approved .work-stop", ".plan-approved .work-stop")
    await page.until("document.querySelectorAll('.side-tab').length === 4", "four tabs")
    bar = await lib.measured(page, results, f"{t}: the tab bar", "(() => { const b = document.querySelector('.side-tabs'); const cs = getComputedStyle(b); return {titles: [...document.querySelectorAll('.side-tab .side-title')].map(e => e.textContent.slice(0, 12)), active: [...document.querySelectorAll('.side-tab.active')].length, activeKey: document.querySelector('.side-tab.active').dataset.key, overflow: cs.overflowX, scrolls: b.scrollWidth > b.clientWidth, maxw: Math.max(...[...document.querySelectorAll('.side-tab')].map(x => x.getBoundingClientRect().width)), line: getComputedStyle(document.querySelector('.side-tab.active')).borderBottomWidth, close: [...document.querySelectorAll('.side-tab-x')].length}; })()")
    results[f"{t}: several tabs make a tab bar: one button each with its title and its own x, the active one with the 2 px line"] = bar["titles"] == ["Disk usage", "Memory usage", "cargo test -", "Plan"] and bar["active"] == 1 and bar["activeKey"] == "plan:s1" and bar["line"] == "2px" and bar["close"] == 4
    results[f"{t}: a tab is at most 140 px and the bar scrolls sideways when the tabs do not fit"] = bar["maxw"] <= 140 and bar["overflow"] in ("auto", "scroll")
    await page.click_when(".side-tab[data-key=\"subagent:c1\"] .side-tab-main", ".side-tab[data-key=\"subagent:c1\"] .side-tab-main")
    await asyncio.sleep(0.2)
    results[f"{t}: opening a tab that is open makes it the active one; only one is active"] = await page.js("document.querySelectorAll('.side-tab.active').length") == 1 and await page.js("document.querySelector('.side-tab.active').dataset.key") == "subagent:c1"
    await page.click_when(".agent-row[data-child=c1] .work-line-main", ".agent-row[data-child=c1] .work-line-main")
    await asyncio.sleep(0.2)
    results[f"{t}: a line of Agents for a child that has a tab does not open a second one"] = await page.js("document.querySelectorAll('.side-tab').length") == 4
    # Plan tab
    await page.click_when(".side-tab[data-key=\"plan:s1\"] .side-tab-main", ".side-tab[data-key=\"plan:s1\"] .side-tab-main")
    await asyncio.sleep(0.2)
    results[f"{t}: the Plan tab shows the approved plan as Markdown"] = await page.js("(() => { const p = document.querySelector('.pane-plan'); return p.querySelector('h3') && p.querySelector('h3').textContent === 'Free the disk' && p.querySelectorAll('li').length === 2; })()")
    await page.shot(f"pane-tabs-{theme}")
    # Escape with the focus inside the pane closes the active tab
    await page.js("document.querySelector('.pane-plan .pane-scroll').setAttribute('tabindex', '0'); document.querySelector('.pane-plan .pane-scroll').focus()")
    await page.key("Escape", "Escape", 27)
    results[f"{t}: Escape with the focus in the pane closes the active tab"] = await page.js("document.querySelectorAll('.side-tab').length") == 3 and await page.js("!document.querySelector('.side-tab[data-key=\"plan:s1\"]')")
    await page.click_when(".side-tab[data-key=\"subagent:c2\"] .side-tab-x", ".side-tab[data-key=\"subagent:c2\"] .side-tab-x")
    await asyncio.sleep(0.2)
    results[f"{t}: a tab closes with its x"] = await page.js("document.querySelectorAll('.side-tab').length") == 2
    # --- Output tab: follows while running, pauses when scrolled up
    await page.click_when(".side-tab[data-key=\"output:bg_run\"] .side-tab-main", ".side-tab[data-key=\"output:bg_run\"] .side-tab-main")
    await page.until("document.querySelector('.pane-log') && document.querySelector('.pane-log').textContent.includes('line 399')", "the output")
    lg = await lib.measured(page, results, f"{t}: the output", "(() => { const l = document.querySelector('.pane-log'); const cs = getComputedStyle(l); return {atEnd: l.scrollHeight - l.scrollTop - l.clientHeight <= 8, mono: cs.fontFamily.includes('mono'), size: cs.fontSize, wrap: cs.whiteSpace, head: document.querySelector('.pane-output .pane-line').textContent}; })()")
    results[f"{t}: the Output tab shows the command, its state and the output in a monospace 12 px pre, at the end"] = lg["atEnd"] and lg["mono"] and lg["size"] == "12px" and lg["wrap"] == "pre-wrap" and "cargo test" in lg["head"]
    r0 = [r for r in reads() if r[0] == "bg_run"]
    results[f"{t}: it is read with ?tail=8000"] = bool(r0) and all(r[1] == 8000 for r in r0)
    await asyncio.sleep(2.4)
    r1 = len([r for r in reads() if r[0] == "bg_run"])
    results[f"{t}: while the task runs it is read again every second"] = r1 >= len(r0) + 2
    await page.js("document.querySelector('.pane-log').scrollTop = 0")
    await asyncio.sleep(0.3)
    paused = await page.js("document.querySelector('.pane-log').dataset.following") == "false" and await page.js("!!document.querySelector('.pane-jump')")
    set_task(id="bg_run", text=LOG + "NEW LINE AT THE END\n")
    await asyncio.sleep(1.5)
    results[f"{t}: scrolled up, following pauses and the floating arrowDown button shows"] = paused and await page.js("document.querySelector('.pane-log').scrollTop") < 50 and await page.js("document.querySelector('.pane-jump').getAttribute('aria-label')") == "Jump to the end"
    await page.shot(f"pane-output-{theme}")
    await page.click(".pane-jump")
    await asyncio.sleep(0.3)
    await lib.in_themes(page, results, f"{t}: the button resumes: the end is shown with the new line", "(() => { const l = document.querySelector('.pane-log'); return l.scrollHeight - l.scrollTop - l.clientHeight <= 8 && l.textContent.includes('NEW LINE AT THE END') && !document.querySelector('.pane-jump'); })()")
    # the end event: one last read, then it stops
    set_task(id="bg_run", status="done", exitCode=0, text=LOG + "NEW LINE AT THE END\nfinished\n")
    await emit(page, {"type": "backgroundTask", "taskId": "bg_run", "sessionId": "s1", "status": "done"})
    await asyncio.sleep(1.5)
    n1 = len([r for r in reads() if r[0] == "bg_run"])
    await asyncio.sleep(2.2)
    n2 = len([r for r in reads() if r[0] == "bg_run"])
    results[f"{t}: after the end event the output has its last read and no more reads follow"] = await page.js("document.querySelector('.pane-log').textContent.includes('finished')") and n2 == n1 and await page.js("document.querySelector('.pane-output .work-state').textContent") == "exit 0"
    # --- tabs belong to their session; the other session has no pane, this one gets them back
    await page.js("document.querySelector('.sb-item:not(.active) .sb-row-main') && [...document.querySelectorAll('.sb-item .sb-row-main')].find(b => b.textContent.includes('Other chat')).click()")
    await page.until("!document.querySelector('aside.side-pane')", "no pane in another session")
    await page.js("[...document.querySelectorAll('.sb-item .sb-row-main')].find(b => b.textContent.includes('Free the disk')).click()")
    await page.until("!!document.querySelector('aside.side-pane')", "the tabs back")
    results[f"{t}: tabs belong to the open session: another one has no pane, and the tabs come back"] = await page.js("document.querySelectorAll('.side-tab').length") == 2
    # closing the last tab removes the pane
    await page.js("[...document.querySelectorAll('.side-tab-x')].forEach(b => b.click())")
    await asyncio.sleep(0.3)
    await page.js("[...document.querySelectorAll('.side-tab-x')].forEach(b => b.click())")
    await asyncio.sleep(0.3)
    results[f"{t}: with the last tab closed the pane goes and its 380 px are free again"] = await page.js("!document.querySelector('aside.side-pane')") and await page.js("Math.round(document.querySelector('.view').getBoundingClientRect().width)") == full
    # --- a plan that waits
    await env.open(theme, **{**WORK, "approvals": [{"kind": "plan", "preview": "# New plan\n\n- step one\n", "requestId": "r1", "sessionId": "s1", "tool": "plan_exit", "input": {}, "summary": "plan", "reason": "", "risk": "low", "privileged": False, "canRemember": False, "ruleKey": ""}]})
    await page.click(".work-capsule")
    waits = await page.js("(() => { const s = " + section("plan") + "; return s.querySelector('.plan-waits .work-line-title').textContent + '|' + s.querySelector('.plan-waits .work-stop').textContent; })()")
    await page.click_when(".plan-waits .work-stop", ".plan-waits .work-stop")
    await page.until("!!document.querySelector('.pane-plan')", "the plan tab")
    results[f"{t}: a plan that waits says so with Show; the Plan tab shows it with the note"] = waits == "A plan waits for your approval|Show" and await page.js("document.querySelector('.pane-plan .work-note').textContent") == "Approve or reject it in the conversation" and await page.js("document.querySelector('.pane-plan h3').textContent") == "New plan"
    await page.shot(f"pane-plan-waits-{theme}")


async def narrow_checks(env, results):
    page = env.page
    await env.size(700, 500)
    await env.open("dark", **WORK)
    await kids(page, ("c1", "Disk usage", "explore", "running"))
    await page.until("!!document.querySelector('.work-capsule')", "the capsule at 700x500")
    await page.click(".work-capsule")
    room = await page.js("(() => { const c = document.querySelector('form.composer').getBoundingClientRect(), p = document.querySelector('.work-panel').getBoundingClientRect(), m = document.querySelector('.messages').getBoundingClientRect(); return {composerIn: c.bottom <= innerHeight && c.top >= 0, panelAbove: p.bottom <= c.top, messages: Math.round(m.height), panelH: Math.round(p.height), maxh: getComputedStyle(document.querySelector('.work-panel')).maxHeight}; })()")
    results["700x500: the panel leaves the composer its room and the messages some height"] = room["composerIn"] and room["panelAbove"] and room["messages"] >= 60 and room["panelH"] <= 230
    await page.shot("work-panel-700x500")
    await page.click_when(".agent-row .work-line-main", ".agent-row .work-line-main")
    await page.until("!!document.querySelector('aside.side-pane')", "the pane at 700x500")
    ov = await page.js("(() => { const a = document.querySelector('aside.side-pane'), r = a.getBoundingClientRect(), cs = getComputedStyle(a); return {pos: cs.position, w: Math.round(r.width), right: Math.round(innerWidth - r.right), top: Math.round(r.top), scrim: !!document.querySelector('.side-scrim'), z: cs.zIndex}; })()")
    results["700x500: below 900 px the pane is an overlay at the right with a scrim"] = ov["pos"] == "absolute" and ov["w"] == 380 and ov["right"] <= 6 and ov["scrim"]
    await page.shot("pane-overlay-700x500")
    await page.click_when(".side-close", ".side-close")
    await asyncio.sleep(0.2)
    results["700x500: the overlay closes with its button"] = await page.js("!document.querySelector('aside.side-pane') && !document.querySelector('.side-scrim')")
    await page.click_when(".agent-row .work-line-main", ".agent-row .work-line-main")
    await page.until("!!document.querySelector('.side-scrim')", "the pane again")
    await page.click_when(".side-scrim", ".side-scrim")
    await asyncio.sleep(0.2)
    results["700x500: a click on the scrim closes it too"] = await page.js("!document.querySelector('aside.side-pane')")


async def widget_checks(env, results, theme):
    page = env.page
    t = f"widget {theme}"
    await env.size(340, 460)
    await env.open(theme, query="?overlay", **WORK)
    await kids(page, ("c1", "Disk usage", "explore", "running"), ("c2", "Memory usage", "general", "queued"))
    await page.until("!!document.querySelector('.work-capsule')", "the capsule of the widget")
    cap = await lib.measured(page, results, f"{t}: the capsule", "(() => { const c = document.querySelector('.work-capsule'), r = c.getBoundingClientRect(), bar = document.querySelector('.widget-bar').getBoundingClientRect(); return {above: r.bottom <= bar.top, size: getComputedStyle(c).fontSize, todoChip: !!document.querySelector('.widget-todo'), items: [...c.querySelectorAll('.cap-item')].map(i => i.textContent.trim())}; })()")
    results[f"{t}: the capsule (11 px) is above the bar, in the place of the todo chip, which goes"] = cap["above"] and cap["size"] == "11px" and not cap["todoChip"] and cap["items"] == ["2", "1", "plan", "3/7"]
    await page.shot(f"work-widget-{theme}")
    await page.click(".work-capsule")
    await page.until("!!document.querySelector('.sheet')", "the sheet Work")
    sh = await lib.measured(page, results, f"{t}: the sheet", "(() => { const d = document.querySelector('.sheet'); return {label: d.getAttribute('aria-label'), titles: [...d.querySelectorAll('.work-section-title')].map(e => e.textContent), disabled: [...d.querySelectorAll('button.work-line-main')].every(b => b.disabled), full: Math.round(d.getBoundingClientRect().width) >= 320}; })()")
    results[f"{t}: a click opens the sheet Work with the four sections, full width"] = sh["label"] == "Work" and sh["titles"] == ["Agents", "Background", "Plan", "Progress"] and sh["full"]
    results[f"{t}: the lines open nothing in the widget (no pane) and there is no side pane"] = sh["disabled"] and await page.js("!document.querySelector('aside.side-pane')")
    await page.shot(f"work-sheet-{theme}")
    await page.click_when(".sheet .agent-row[data-child=c1] .work-stop", ".sheet .agent-row[data-child=c1] .work-stop")
    await asyncio.sleep(0.3)
    results[f"{t}: Stop of a child works in the sheet"] = "POST /api/sessions/s1/subagents/c1/stop" in calls()
    await page.click_when(".sheet .task-row[data-task=bg_run] .work-stop", ".sheet .task-row[data-task=bg_run] .work-stop")
    await asyncio.sleep(0.4)
    results[f"{t}: Stop of a command works in the sheet"] = "POST /api/background/bg_run/stop" in calls() and await page.js("document.querySelector('.sheet .task-row[data-task=bg_run] .work-state').textContent") == "killed"
    await page.key("Escape", "Escape", 27)
    results[f"{t}: Escape closes the sheet"] = await page.js("!document.querySelector('.sheet')")
