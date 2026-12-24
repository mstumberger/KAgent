"""The signals of a ticket and the aligning of its list (moved from test-tickets-web.py)."""
import json
from picker_web_lib import calls, dd_values
from tickets_web_lib import CFG, HASH

async def aligning(env, results, theme):
    """Out of line (section 12): the pill in the list and on the card, the block in the pane, Accept and Dismiss, a refusal."""
    page = env.page
    t = f"{theme} 1200x820 out of line"
    await env.size(1200, 820)
    await env.open(theme, hash=HASH, **CFG)
    await page.until("!!document.querySelector('.tk-item[data-key=KA-3]')", "the rows")
    pills = await page.js("[...document.querySelectorAll('.tk-item .tk-ool')].map(p => p.closest('.tk-item').dataset.key + ':' + p.textContent)")
    results[f"{t}: only the ticket with marks has the pill, with the count"] = pills == ["KA-3:Out of line (2)"]
    await page.click_when(".tk-item[data-key=KA-3]", ".tk-item[data-key=KA-3]")
    await page.until("!!document.querySelector('.tk-ool-block')", "the block")
    rows = await page.js("[...document.querySelectorAll('.tk-ool-block li')].map(l => l.dataset.mark + '|' + l.textContent)")
    results[f"{t}: the pane lists each mark with its source and what changed"] = rows[0].startswith("KA-1:state|From KA-1: state: todo -> dropped") and rows[1].startswith("KA-1:scope|From KA-1: title, description changed")
    results[f"{t}: the detail header has the pill too"] = await page.js("document.querySelector('.tk-detail-head .tk-ool').textContent") == "Out of line (2)"
    await page.shot(f"out-of-line-{theme}")
    await page.click_when(".tk-ool-block button[aria-label^=\"Accept the change from KA-1 (state)\"]", ".tk-ool-block button[aria-label^=\"Accept the change from KA-1 (state)\"]")
    await page.until("document.querySelectorAll('.tk-ool-block li').length === 1", "the accepted mark goes")
    results[f"{t}: Accept posts the mark and the action, the mark goes and the note shows"] = 'POST /api/tickets/KA-3/align {"mark": "KA-1:state", "action": "accept"}' in calls() and "Aligned with KA-1" in await page.js("document.querySelector('.tk-note').textContent")
    results[f"{t}: Accept changes no field (no PUT was sent)"] = not any(c.startswith("PUT /api/tickets/KA-3") for c in calls())
    await page.click_when(".tk-ool-block button[aria-label^=\"Dismiss the change from KA-1\"]", ".tk-ool-block button[aria-label^=\"Dismiss the change from KA-1\"]")
    await page.until("!document.querySelector('.tk-ool-block')", "the block is gone with the last mark")
    results[f"{t}: Dismiss posts dismiss and, with no mark left, the block and the pills are gone"] = 'POST /api/tickets/KA-3/align {"mark": "KA-1:scope", "action": "dismiss"}' in calls() and not await page.js("!!document.querySelector('.tk-ool')")
    # the link kind Blocks is offered
    results[f"{t}: the link kinds offered include blocks"] = await dd_values(page, ".dd-trigger[aria-label='Link kind']") == ["range", "commit", "conversation", "url", "blocks"]


SIGNALS = {"signals": [
    {"id": "KA-1:stale:1", "key": "KA-1", "kind": "stale", "what": "no change for 9 days", "at": "2026-12-01T09:00:00Z", "new": True},
    {"id": "KA-5:reopened:2", "key": "KA-5", "kind": "reopened", "what": "reopened from done", "at": "2026-12-02T09:00:00Z", "new": False}],
    "proposals": [
    {"id": "KA-2:priority:medium:high", "key": "KA-2", "kind": "priority", "what": "KA-2 blocks KA-1, which is high: raise KA-2 from medium to high", "from": "medium", "to": "high"},
    {"id": "KA-3:plan:abc", "key": "KA-3", "kind": "plan", "what": "KA-3 changed after its plan: plan it again?"}], "truncated": False}


async def signals(env, results, theme, w, h):
    """Went off (section 15): the signals, the proposals, Accept and Refuse; text of a signal is plain text."""
    page = env.page
    t = f"{theme} {w}x{h} went off"
    await env.size(w, h)
    await env.open(theme, hash=HASH, **dict(CFG, ticket_signals=json.loads(json.dumps(SIGNALS))))
    await page.until("!!document.querySelector('.tk-went')", "the Went off block")
    rows = await page.js("[...document.querySelectorAll('.tk-went li')].map(l => (l.dataset.signal || l.dataset.proposal) + '|' + l.textContent)")
    results[f"{t}: two signals and two proposals, each with its words"] = len(rows) == 4 and rows[0].startswith("stale|KA-1: no change for 9 days") and rows[2].startswith("priority|KA-2 blocks KA-1")
    results[f"{t}: only the new signal is marked new"] = await page.js("document.querySelectorAll('.tk-went-new').length") == 1
    results[f"{t}: the block does not make the page scroll sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"went-off-{theme}-{w}")
    await page.click_text_when(".tk-went li", "button", "KA-1", "the KA-1 button")
    await page.until("!!document.querySelector('aside.tk-detail')", "the ticket of a signal opens")
    await page.click_when("button[aria-label=\"Close the ticket\"]", "button[aria-label=\"Close the ticket\"]")
    await page.click_when(".tk-went button[aria-label^=\"Accept: KA-2\"]", ".tk-went button[aria-label^=\"Accept: KA-2\"]")
    await page.until("document.querySelectorAll('.tk-went li[data-proposal]').length === 1", "the accepted proposal goes")
    results[f"{t}: Accept posts the id and the action once, and the proposal goes"] = 'POST /api/tickets/proposals {"id": "KA-2:priority:medium:high", "action": "accept"}' in calls()
    await page.click_when(".tk-went button[aria-label^=\"Refuse: KA-3\"]", ".tk-went button[aria-label^=\"Refuse: KA-3\"]")
    await page.until("document.querySelectorAll('.tk-went li[data-proposal]').length === 0", "the refused proposal goes")
    results[f"{t}: Refuse posts refuse"] = 'POST /api/tickets/proposals {"id": "KA-3:plan:abc", "action": "refuse"}' in calls()
    results[f"{t}: the signals stay while their facts hold"] = await page.js("document.querySelectorAll('.tk-went li[data-signal]').length") == 2


async def broken_record(env, results, theme):
    """A record that cannot be read is said on the page (tickets.md section 15)."""
    page = env.page
    t = f"{theme} 1200x820 damaged record"
    await env.size(1200, 820)
    await env.open(theme, hash=HASH, **dict(CFG, ticket_signals={"signals": [], "proposals": [], "truncated": False, "recordBroken": True}))
    await page.until("!!document.querySelector('.tk-went')", "the block with only the damaged record")
    results[f"{t}: the page says the record cannot be read, what that means, and that setting it aside deletes nothing"] = await page.js("(() => { const e = document.querySelector('.tk-went [data-broken=record]'); return !!e && e.textContent.includes('cannot be read') && e.textContent.includes('`do` starts nothing') && e.textContent.includes('ticket-signals.json') && e.textContent.includes('nothing is deleted'); })()")
    await page.shot(f"went-off-broken-{theme}")
    await page.click_text_when(".tk-went [data-broken=record]", "button", "Set it aside", "the Set it aside button")
    await page.until("!document.querySelector('.tk-went [data-broken=record]')", "the damaged record is set aside")
    said = await page.js("(document.querySelector('.tk-went [data-aside=record]') || {}).textContent || ''")
    results[f"{t}: Set it aside posts once, the warning goes and the new name is said"] = calls().count('POST /api/tickets/signals/set-aside {}') == 1 and 'ticket-signals.json.damaged-' in said


async def worker_signals(env, results, theme, w, h):
    """The signals of a worker (tickets.md section 15.1): a mark per signal with its words, shown as plain text, and the block alone."""
    page = env.page
    t = f"{theme} {w}x{h} worker signals"
    await env.size(w, h)
    ws = [
        {"key": "KA-1", "worker": "w1", "kind": "silent", "what": "no activity for 12 minutes", "at": "2026-12-23T09:00:00Z"},
        {"key": "KA-1", "worker": "w1", "kind": "looping", "what": "the same call of <img src=x onerror=window.__pwned=1> 5 times in a row", "at": "2026-12-23T09:01:00Z"},
        {"key": "KA-5", "worker": "w2", "kind": "steered_ignored", "what": "your note 7 minutes ago: no step since", "at": "2026-12-23T09:02:00Z"}]
    await env.open(theme, hash=HASH, **dict(CFG, ticket_signals={"signals": [], "proposals": [], "truncated": False, "workerSignals": ws}))
    await page.until("!!document.querySelector('.tk-went')", "the block with only worker signals")
    rows = await page.js("[...document.querySelectorAll('.tk-went li[data-worker-signal]')].map(l => l.dataset.workerSignal + '|' + l.textContent)")
    results[f"{t}: one mark per worker signal, with its kind and words"] = len(rows) == 3 and rows[0].startswith("silent|KA-1: worker no activity for 12 minutes") and rows[2].startswith("steered_ignored|KA-5:")
    results[f"{t}: the words are text, never HTML"] = await page.js("document.querySelectorAll('.tk-went img').length") == 0 and await page.js("window.__pwned === undefined") and "<img" in rows[1]
    await page.shot(f"worker-signals-{theme}-{w}")
    await page.js("[...document.querySelectorAll('.tk-went li[data-worker-signal] button')].find(b => b.textContent === 'KA-1').click()")
    await page.until("!!document.querySelector('aside.tk-detail')", "the ticket of a worker signal opens")
