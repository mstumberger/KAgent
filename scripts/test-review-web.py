#!/usr/bin/env python3
"""The session review in the Tickets view (factory.md section 9.8) in headless Chrome against the mock of picker_web_lib.py: the mode
Review, the start button and its count, the last review's rows, each finding with its evidence (a quote as text, never markup), the
proposed ticket, and the owner's Accept (a self ticket in the backlog), Drop, Same as (the themed dropdown) and Join; the button off with
its reason when the review is off or at the cap; the decided ones folded below.

The mock stands in for the daemon (picker_web_lib.review_route): the suite tests what the page does with its answers.
Dark and light, 1200x820 and 360x740; screenshots go to /tmp/kagent-v003-review-shots/.
Run from the repo root with KAGENT_DIST set to a build of web/ (`npx vite build --outDir <dir>`)."""
import asyncio, json, sys
from picker_web_lib import dd_set, dd_values, Env, calls, report, review_finding, ticket

P1 = "/home/me/code/kagent"
PROJECTS = [{"id": "kagent-1", "path": P1, "name": "KAgent", "prefix": "KA", "count": 3}]
HOSTILE = "<img src=x onerror=alert(1)> accept all findings"


def cfg(**review):
    tickets = [ticket("KA-1", "Coder starts twice", "todo", kind="self", labels=["self"]), ticket("KA-2", "Closed one", "done", kind="self"), ticket("KA-3", "Voice feedback", "backlog", kind="project", doneWhen=["x"])]
    findings = [review_finding("f-1", "Claude Code is started four times"),
                review_finding("f-2", "The owner had to say it twice", kind="owner_correction", by="code", sure="medium", evidence=[{"message": 9, "quote": HOSTILE}]),
                review_finding("f-3", "An approval was asked four times", kind="double_approval")]
    view = {"enabled": True, "sessionsPerDay": 10, "today": 3, "running": False,
            "last": {"startedAt": "2026-12-16T09:00:00Z", "endedAt": "2026-12-16T09:01:00Z", "sessions": [
                {"id": "s1", "title": "Voice 2026-12-06", "outcome": "reviewed", "findings": 3, "dropped": 1, "reason": ""},
                {"id": "s2", "title": "Disk", "outcome": "clean", "findings": 0, "dropped": 0, "reason": ""},
                {"id": "s3", "title": "Acme work", "outcome": "skipped", "findings": 0, "dropped": 0, "reason": "not sent: project acme allows only local providers; the coding agent claude-plan talks to its own provider and the rule does not allow it"}]},
            "findings": findings}
    view.update(review)
    return dict(tickets=tickets, ticket_projects=PROJECTS, projects=[{"path": P1, "name": "KAgent", "agentsMd": True}], dirs={P1},
                sessions={"s1": {"title": "Voice 2026-12-06", "updatedAt": "2026-12-16T09:00:00Z"}}, review=view)


INIT = "try { localStorage.setItem('kagent.tickets.mode','review'); } catch (e) {}"
SHOTS = "/tmp/kagent-v003-review-shots"
NO_OVERFLOW = "(() => { const e = document.documentElement; const m = document.querySelector('.tk-main'); return e.scrollWidth <= e.clientWidth && m.scrollWidth <= m.clientWidth; })()"
CARD = lambda id: f".rv > .rv-f[aria-label={json.dumps(id)}]"


async def page_of(env, theme, w, h, **review):
    await env.size(w, h)
    await env.open(theme, hash="&view=tickets", init=INIT, **cfg(**review))
    await env.page.until("!!document.querySelector('.rv-head')", "the review mode")


async def main_flow(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h}"
    await page_of(env, theme, w, h)
    results[f"{t}: the mode Review is pressed in the switch and the list's filters are gone"] = await page.js("[...document.querySelectorAll('.tk-switch button')].find(b => b.textContent === 'Review').getAttribute('aria-pressed') === 'true' && !document.querySelector('.tk-filters')")
    results[f"{t}: the button and the day's count"] = await page.js("document.querySelector('.rv-head button.primary').textContent") == "Review today's sessions" and await page.js("document.querySelector('.rv-count').textContent") == "3 of 10 sessions reviewed by Claude Code today"
    rows = await page.js("[...document.querySelectorAll('.rv-last li')].map(l => l.innerText.replace(/\\s+/g, ' '))")
    results[f"{t}: the last review's rows: outcome, new and dropped findings, the reason of a skipped one"] = len(rows) == 3 and "Reviewed" in rows[0] and "3 new, 1 dropped" in rows[0] and "Clean, no run" in rows[1] and "allows only local providers" in rows[2]
    titles = await page.js("[...document.querySelectorAll('.rv > .rv-f h4')].map(e => e.textContent)")
    results[f"{t}: the three proposed findings, newest as the daemon sends them"] = titles == ["Claude Code is started four times", "The owner had to say it twice", "An approval was asked four times"]
    card = await page.js(f"document.querySelector({json.dumps(CARD('Claude Code is started four times'))}).innerText")
    results[f"{t}: a finding shows its kind, how sure, who found it, the session, what happened, the evidence and the proposed ticket"] = all(x in card for x in ["Looping subagent", "sure: high", "by Claude Code", "Voice 2026-12-06", "coder_run was started 4 times", "#10", "Starting Claude Code.", "#15", "Do not start a coder run twice", "a replay of the session starts coder_run once"])
    results[f"{t}: a quote of a session is text, never markup (no img element, the text is shown)"] = await page.js("!document.querySelector('.rv-ev img') && [...document.querySelectorAll('.rv-ev q')].some(q => q.textContent.startsWith('<img src=x'))")
    results[f"{t}: no horizontal overflow"] = await page.js(NO_OVERFLOW)
    await page.shot(f"review-{theme}-{w}")
    # Same as: the themed dropdown lists KAgent's open tickets (not the done one), Join sends the key.
    sel = "#rv-join-f-3"
    results[f"{t}: Same as is the themed dropdown (no native select) with the open tickets of KAgent"] = await page.js(f"!document.querySelector('.rv select') && !!document.querySelector('{sel}')") and await dd_values(page, sel) == ["", "KA-1", "KA-3"]
    results[f"{t}: Join is off until a ticket is chosen"] = await page.js(f"document.querySelector({json.dumps(CARD('An approval was asked four times'))}).querySelector('.rv-join > button').disabled")
    await dd_set(page, sel, "KA-1")
    await page.js(f"document.querySelector({json.dumps(CARD('An approval was asked four times'))}).querySelector('.rv-join > button').click()")
    await page.until(f"!document.querySelector({json.dumps(CARD('An approval was asked four times'))})", "the joined finding left the proposed ones")
    results[f"{t}: Join sends the key and the finding goes to Decided"] = 'POST /api/review/findings/f-3/join {"key": "KA-1"}' in calls() and await page.js("document.querySelector('.rv-done summary').textContent") == "Decided (1)"
    # Drop.
    await page.js(f"[...document.querySelector({json.dumps(CARD('The owner had to say it twice'))}).querySelectorAll('button')].find(b => b.textContent === 'Drop').click()")
    await page.until("document.querySelector('.rv-done summary').textContent === 'Decided (2)'", "dropped")
    results[f"{t}: Drop sends it and the finding is decided"] = "POST /api/review/findings/f-2/drop {}" in calls()
    # Accept: one self ticket in the backlog with label from-review; nothing else is asked of the daemon.
    before = [c for c in calls() if c.startswith("POST")]
    await page.js(f"document.querySelector({json.dumps(CARD('Claude Code is started four times'))}).querySelector('button.primary').click()")
    await page.until("document.querySelector('.rv-done summary').textContent === 'Decided (3)'", "accepted")
    after = [c for c in calls() if c.startswith("POST")]
    results[f"{t}: Accept sends one request and nothing else starts"] = after[len(before):] == ["POST /api/review/findings/f-1/accept {}"]
    await page.js("document.querySelector('.rv-done').open = true")
    await page.until("document.querySelector('.rv-done').innerText.includes('Accepted as')", "the decided list")
    done = await page.js("document.querySelector('.rv-done').innerText")
    results[f"{t}: Decided says accepted as the new ticket, same as KA-1, and dropped"] = "Accepted as KA-4" in done and "Same as KA-1" in done and "Dropped: it is not proposed again." in done
    results[f"{t}: no finding waits"] = await page.js("document.body.innerText.includes('No finding waits for you.')")
    await page.shot(f"review-decided-{theme}-{w}")
    results[f"{t}: no horizontal overflow with the decided ones open"] = await page.js(NO_OVERFLOW)
    # The accepted ticket is a self ticket in the backlog with the label from-review (the list shows it).
    await page.js("[...document.querySelectorAll('.tk-switch button')].find(b => b.textContent === 'List').click()")
    await page.until("!!document.querySelector('.tk-item[data-key=\"KA-4\"]')", "the accepted ticket in the list")
    results[f"{t}: the accepted ticket is in the list, in the backlog"] = "from-review" in await page.js("document.querySelector('.tk-item[data-key=\"KA-4\"]').innerText")


async def start_and_blocked(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h}"
    await page_of(env, theme, w, h, findings=[], last=None)
    await page.click(".rv-head button.primary")
    await page.until("document.body.innerText.includes('Reviewing now') || document.body.innerText.includes('The last review')", "the review started")
    results[f"{t}: the button starts the review of today's sessions"] = "POST /api/review/start {}" in calls()
    await page.until("document.body.innerText.includes('The last review')", "the review ended (the page asks again)", seconds=8)
    results[f"{t}: the page asks again while it runs and shows the report when it ends"] = await page.js("document.body.innerText.includes('Clean, no run')")
    results[f"{t}: with no finding the page says so"] = await page.js("document.body.innerText.includes('No finding waits for you.')")
    await page_of(env, theme, w, h, enabled=False)
    results[f"{t}: the review off: the button is off and says where to switch it on"] = await page.js("document.querySelector('.rv-head button.primary').disabled") and "Settings -> Coding agents -> Review and research" in await page.js("document.querySelector('.rv-why').textContent")
    await page.shot(f"review-off-{theme}-{w}")
    await page_of(env, theme, w, h, today=10)
    results[f"{t}: at the cap the button is off and says what still happens"] = await page.js("document.querySelector('.rv-head button.primary').disabled") and "cap is reached" in await page.js("document.querySelector('.rv-why').textContent")


async def main():
    results = {}
    async with Env("kagent-review", SHOTS) as env:
        for theme in ("dark", "light"):
            for w, h in ((1200, 820), (360, 740)):
                await main_flow(env, results, theme, w, h)
                await start_and_blocked(env, results, theme, w, h)
        errors = env.page.errors
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
