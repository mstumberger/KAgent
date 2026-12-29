#!/usr/bin/env python3
"""S43: the toast stack of the notices and the work panel in headless Chrome against a mocked API.

The mock and the page driver are picker_web_lib.py; the window's event stream is its FAKE_WS, so a check feeds the page
the events the daemon would send (`window.__emit`). Dark at 1200x820 (layout and colour in both themes) and 340x460 (the widget); screenshots go to
/tmp/kagent-s43-shots/. Run from the repo root after `cargo build` and `npm run build` in web/."""
import tempfile
import picker_web_lib as lib
import asyncio, json, sys
from picker_web_lib import FAKE_LIVE, Env, calls, report
from work_web_lib import CFG, CHILD, NOW, PLAN, TODO, WORK, clear, emit, kids, notice, section
from work_notice_web import notice_checks, voice_check
from work_pane_web import pane_checks, narrow_checks, widget_checks


async def activity_checks(env, results, theme, label, compact):
    page = env.page
    t = f"{label} {theme}"
    await env.open(theme, query="?overlay" if compact else "", init=FAKE_LIVE, **CFG)
    results[f"{t}: Activity: no notice, no capsule and no Activity section"] = await page.js("!document.querySelector('.work-capsule')")
    await emit(page, notice("gemini::a is out of quota", "provider:gemini:quota", level="error", kind="error", session="s1"))
    await emit(page, notice("gemini::a is out of quota again", "provider:gemini:quota", level="error", kind="error", session="s1"))
    await emit(page, notice("elsewhere", "k:x", session="s2"))
    await emit(page, notice("Gemini answers again", "provider:gemini:quota", level="info", kind="recovery", session="s1"))
    for i in range(22):
        await emit(page, notice(f"note {i}", session="s1", level="info"))
    await clear(page)
    results[f"{t}: Activity: closed toasts leave no stack"] = await page.js("!document.querySelector('.toasts')")
    results[f"{t}: Activity: the capsule shows a bell with the count of the notices of the open conversation (20)"] = await page.js("document.querySelector('.work-capsule .cap-activity').textContent.trim()") == "20"
    await page.click(".work-capsule")
    await page.until("!!document.querySelector('.work-section[data-section=activity]')", "the Activity section")
    rows = await page.js("[...document.querySelectorAll('.activity-row')].map(r => r.querySelector('.activity-text').textContent)")
    results[f"{t}: Activity lists the last 20 of the open conversation, newest first, and none of another one"] = len(rows) == 20 and rows[0] == "note 21" and rows[-1] == "note 2" and "elsewhere" not in rows
    row = await page.js("(() => { const r = document.querySelector('.activity-row'); return {level: r.querySelector('.activity-level').textContent, time: /\\d/.test(r.querySelector('time').textContent), icon: !!r.querySelector('svg')}; })()")
    results[f"{t}: an Activity line has the icon, the level and the time"] = row == {"level": "info", "time": True, "icon": True}
    results[f"{t}: Activity counts its lines in the header"] = await page.js("document.querySelector('.work-section[data-section=activity] .work-section-count').textContent") == "20"
    await page.shot(f"activity-{t.replace(' ', '-')}")
    # a merged entry shows the count
    await env.open(theme, query="?overlay" if compact else "", init=FAKE_LIVE, **CFG)
    await emit(page, notice("gemini::a is out of quota", "provider:gemini:quota", level="error", kind="error", session="s1"))
    await emit(page, notice("gemini::a is out of quota (2)", "provider:gemini:quota", level="error", kind="error", session="s1"))
    await clear(page)
    await page.click(".work-capsule")
    await page.until("!!document.querySelector('.activity-row')", "the entry")
    results[f"{t}: Activity: the same key twice is one line with x2 and the latest text, though the toast was closed"] = await page.js("[...document.querySelectorAll('.activity-row')].map(r => r.querySelector('.activity-text').textContent + '|' + r.querySelector('.activity-count').textContent)") == ["gemini::a is out of quota (2)|x2"]


async def work_checks(env, results, theme):
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    # --- nothing going on: no capsule, no pane, no old chips
    await env.open(theme, **{**CFG, "sessions": {"s1": {"title": "Free the disk", "updatedAt": "2026-11-27T09:00:00Z"}}})
    results[f"{t}: with nothing to show there is no capsule, no pane and no todo panel or plan chip"] = await page.js("!document.querySelector('.work-capsule') && !document.querySelector('aside.side-pane') && !document.querySelector('.todo-panel') && !document.querySelector('.plan-chip-row') && !document.querySelector('main.with-pane')")
    # --- the capsule
    await env.open(theme, **WORK)
    await kids(page, ("c1", "Disk usage", "explore", "running"), ("c2", "Memory usage", "general", "queued"))
    await page.until("!!document.querySelector('.work-capsule')", "the capsule")
    cap = await lib.measured(page, results, f"{t}: the capsule", "(() => { const c = document.querySelector('.work-capsule'), r = c.getBoundingClientRect(), composer = document.querySelector('form.composer').getBoundingClientRect(); return {h: Math.round(r.height), above: r.bottom <= composer.top, items: [...c.querySelectorAll('.cap-item')].map(i => i.className.replace('cap-item ', '') + ':' + i.textContent.trim()), expanded: c.getAttribute('aria-expanded'), controls: c.getAttribute('aria-controls'), title: c.title, radius: getComputedStyle(c).borderTopLeftRadius, pulse: c.querySelectorAll('.agent-dot.pulse').length, left: Math.round(r.left)}; })()")
    results[f"{t}: the capsule is 26 px high, above the composer, and counts 2 agents, 1 command, the plan and 3/7"] = cap["h"] == 26 and cap["above"] and cap["items"] == ["cap-agents:2", "cap-commands:1", "cap-plan plan:plan", "cap-todo:3/7"]
    results[f"{t}: the capsule is a button with aria-expanded, aria-controls and its words as the title"] = cap["expanded"] == "false" and bool(cap["controls"]) and cap["title"] == "2 agents, 1 command, plan approved, 3 of 7 to do" and float(cap["radius"].replace("px", "")) >= 13
    results[f"{t}: the first two items carry the pulsing dot while something runs"] = cap["pulse"] == 2
    await page.shot(f"work-capsule-{theme}")
    await page.click(".work-capsule")
    await page.until("!!document.querySelector('.work-panel')", "the panel")
    panel = await lib.measured(page, results, f"{t}: the panel", "(() => { const p = document.querySelector('.work-panel'); return {id: p.id, role: p.getAttribute('role'), expanded: document.querySelector('.work-capsule').getAttribute('aria-controls') === p.id && document.querySelector('.work-capsule').getAttribute('aria-expanded'), heads: [...p.querySelectorAll('.work-section-head')].map(h => Math.round(h.getBoundingClientRect().height) + ':' + h.querySelector('.work-section-title').textContent), counts: [...p.querySelectorAll('.work-section-count')].map(c => c.textContent), maxh: getComputedStyle(p).maxHeight, h: p.getBoundingClientRect().height}; })()")
    results[f"{t}: the panel has four sections of a 28 px header and opens from the capsule"] = panel["expanded"] == "true" and panel["role"] == "region" and panel["heads"] == ["28:Agents", "28:Background", "28:Plan", "28:Progress"]
    results[f"{t}: the headers count: '1 running', '1 running', 'approved', '4 of 7'"] = panel["counts"] == ["1 running", "1 running", "approved", "4 of 7"]
    # The wide window puts the panel in the work column (the panes of this branch), which scrolls
    # itself: the panel has no max-height of its own there.
    results[f"{t}: in the wide window the panel is the work column, which scrolls itself"] = panel["maxh"] == "none" and await page.js("!!document.querySelector('aside.chat-work .work-panel')")
    await page.shot(f"work-panel-{theme}")
    # --- Agents
    ag = await page.js("[...document.querySelectorAll('.agent-row')].map(r => r.querySelector('.work-line-title').textContent + '|' + r.querySelector('.work-line-note').textContent + '|' + r.querySelector('.agent-status').textContent + '|' + !!r.querySelector('.work-stop') + '|' + /\\d/.test(r.querySelector('.work-time').textContent || 'x'))")
    results[f"{t}: Agents lists both children with profile, state, time and Stop while they wait or run"] = ag == ["Disk usage|explore|running|true|true", "Memory usage|general|queued|true|false"]
    await page.click_when(".agent-row[data-child=c2] .work-stop", ".agent-row[data-child=c2] .work-stop")
    await asyncio.sleep(0.3)
    results[f"{t}: Stop of a child is the route of S31"] = "POST /api/sessions/s1/subagents/c2/stop" in calls()
    await emit(page, {"type": "subagentUpdated", "sessionId": "s1", "child": CHILD("c2", "Memory usage", "general"), "status": "cancelled"})
    await emit(page, {"type": "subagentUpdated", "sessionId": "s1", "child": {**CHILD("c1", "Disk usage", "explore"), "endedAt": "2026-11-27T10:00:05Z"}, "status": "done"})
    await emit(page, {"type": "subagentUpdated", "sessionId": "s1", "child": CHILD("c1", "Disk usage", "explore"), "status": "running"})
    # --- Background
    bg = await page.js("[...document.querySelectorAll('.task-row')].map(r => r.querySelector('.work-command').textContent.slice(0, 12) + '|' + r.querySelector('.work-state').textContent + '|' + r.querySelector('.work-state').className.replace('work-state tone-', '') + '|' + !!r.querySelector('.work-stop'))")
    results[f"{t}: Background lists the commands with their state: running, exit 0 (ok), exit 1 (bad), killed (signal)"] = bg == ["cargo test -", "running|run|True", "df -h|exit 0|ok|False", "false|exit 1|bad|False", "sleep 99|killed|signal|False"][:1] + [] or bg == ["cargo test --workspace -- --nocapture --test-threads=1"[:12] + "|running|run|true"] + ["df -h|exit 0|ok|false", "false|exit 1|bad|false", "sleep 99|killed|signal|false"]
    cmd = await lib.measured(page, results, f"{t}: a command's line", "(() => { const c = document.querySelector('.task-row .work-command'); const cs = getComputedStyle(c); return {family: cs.fontFamily.includes('mono'), size: cs.fontSize, ellipsis: cs.textOverflow, full: c.title}; })()")
    results[f"{t}: a command is one line, monospace 12 px, cut with an ellipsis, the whole command in the title"] = cmd["family"] and cmd["size"] == "12px" and cmd["ellipsis"] == "ellipsis" and cmd["full"].startswith("cargo test --workspace")
    await page.click_when(".task-row[data-task=bg_run] .work-stop", ".task-row[data-task=bg_run] .work-stop")
    await asyncio.sleep(0.4)
    results[f"{t}: Stop of a command is POST /api/background/:taskId/stop and the list is read again"] = "POST /api/background/bg_run/stop" in calls() and await page.js("document.querySelector('.task-row[data-task=bg_run] .work-state').textContent") == "killed" and await page.js("!document.querySelector('.task-row[data-task=bg_run] .work-stop')")
    await page.js("window.__emit({type: 'backgroundTask', taskId: 'bg_run', sessionId: 's1', status: 'killed'})")
    # --- Plan
    results[f"{t}: Plan says Off and the approved plan with its first line and Open"] = await page.js("(() => { const s = " + section("plan") + "; return s.querySelector('.plan-state .work-state').textContent === 'off' && s.querySelector('.plan-approved .work-line-title').textContent === 'Free the disk' && s.querySelector('.plan-approved .work-stop').textContent === 'Open'; })()")
    await emit(page, {"type": "planUpdated", "sessionId": "s1", "active": True})
    results[f"{t}: Planning is on in the ice colour with Cancel plan"] = await page.js("(() => { const s = " + section("plan") + "; const st = s.querySelector('.plan-state .work-state'); return st.textContent === 'on' && st.className.includes('tone-ice') && s.querySelector('.plan-state .work-stop').textContent === 'Cancel plan'; })()") and await page.js("document.querySelector('.work-capsule .cap-plan').textContent") == "planning"
    await page.click_when(".plan-state .work-stop", ".plan-state .work-stop")
    await asyncio.sleep(0.3)
    results[f"{t}: Cancel plan is POST /api/sessions/:id/plan {{active: false}}"] = calls()[-1] == 'POST /api/sessions/s1/plan {"active": false}' and await page.js("document.querySelector('.plan-state .work-state').textContent") == "off"
    # --- Progress
    await page.click_when(".todo-items li:last-child .todo-line", ".todo-items li:last-child .todo-line")
    await asyncio.sleep(0.3)
    results[f"{t}: Progress ticks with PUT /api/sessions/:id/todo, as before"] = calls()[-1].startswith("PUT /api/sessions/s1/todo") and await page.js("document.querySelector('.work-section[data-section=progress] .work-section-count').textContent") == "5 of 7"
    await lib.in_themes(page, results, f"{t}: the todo list has no box of its own", "(() => { const p = document.querySelector('.todo-panel'); const cs = getComputedStyle(p); return cs.borderTopWidth === '0px' && cs.backgroundColor === 'rgba(0, 0, 0, 0)' && cs.marginLeft === '0px'; })()")
    await page.shot(f"work-sections-{theme}")
    # --- folding
    await page.click(".work-section[data-section=agents] .work-section-toggle")
    stored = json.loads(await page.js("localStorage.getItem('kagent.work.closed')"))
    results[f"{t}: a click on a header folds the section and kagent.work.closed remembers it"] = stored == ["agents"] and await page.js("!document.querySelector('.agent-row')")
    await page.send("Page.reload")
    await page.until("!!document.querySelector('.work-capsule')", "the capsule after the reload")
    # The panel opens again by itself (its state is kept in this browser): the folded
    # section stays folded.
    await page.until("!!document.querySelector('.task-row')", "the panel after the reload")
    results[f"{t}: after a reload the folded section stays folded"] = await page.js("!document.querySelector('.agent-row') && !!document.querySelector('.task-row')")
    await page.click(".work-section[data-section=agents] .work-section-toggle")
    await page.click(".work-capsule")


async def plan_event_check(env, results, theme):
    """v0.0.3 A3: an approval sends sessionMetaChanged; the Plan section changes without a turn end."""
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    await env.open(theme, **{**WORK, "sessions": {**WORK["sessions"], "s1": {"title": "Free the disk", "updatedAt": "2026-11-27T09:00:00Z", "todo": TODO}}})
    await page.click(".work-capsule")
    results[f"{t}: before an approval there is no approved plan and no plan item in the capsule"] = await page.js("!(" + section("plan") + ").querySelector('.plan-approved') && !document.querySelector('.work-capsule .cap-plan')")
    meta = {"id": "s1", "title": "Free the disk", "updatedAt": NOW, "approvedPlan": {"path": "/p", "text": PLAN}}
    await emit(page, {"type": "sessionMetaChanged", "sessionId": "s1", "meta": meta})
    results[f"{t}: sessionMetaChanged with the approved plan changes the Plan section and the capsule at once"] = await page.js("(() => { const s = " + section("plan") + "; return !!s.querySelector('.plan-approved') && s.querySelector('.plan-approved .work-line-title').textContent === 'Free the disk' && !!document.querySelector('.work-capsule .cap-plan'); })()")


async def main():
    results = {}
    async with Env("kagent-s43", tempfile.gettempdir() + "/kagent-s43-shots", settle=True) as env:
        # Once, in the dark theme: what depends on the theme is measured in both by lib.in_themes and lib.measured (factory.md section 11.6).
        # The widget (340x460) is a page of its own, not a size: the notices and the Activity run there too.
        for w, h, label, compact in ((1200, 820, "1200x820", False), (340, 460, "340x460", True)):
            await env.size(w, h)
            await notice_checks(env, results, "dark", label, compact, first=not compact)
            await activity_checks(env, results, "dark", label, compact)
        await work_checks(env, results, "dark")
        await plan_event_check(env, results, "dark")
        await pane_checks(env, results, "dark")
        await widget_checks(env, results, "dark")
        await narrow_checks(env, results)
        await voice_check(env, results)
        errors = [e for e in env.page.errors]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
