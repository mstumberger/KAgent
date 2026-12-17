#!/usr/bin/env python3
"""The speed of the conversation view, as a test (docs/specs/ui-performance.md sections 4 and 5). Fails when a budget is exceeded.

1. The long conversation (400 messages) behaves as a list that is drawn in part: the end is shown, the scroll position does not jump when items
   above are measured, the end is followed while the owner is at it and left alone when they scrolled up, a selection and the focus stay
   drawn, a jump to a message lands on it, the items are in order with their place and the length of the list for a screen reader.
2. A burst of pieces faster than the frames, and frames that stop, lose nothing.
3. The scenario of scripts/perf-web.py, three runs: the structural budgets (renders, DOM elements) hold in every run, the timing budgets
   in the best of the three (the machine is shared: a run can be slow for reasons that are not the page's).

Run from the repo root. KAGENT_PERF_DIST names a build made with `vite build --mode perf` (else one is built in a temporary directory)."""
import tempfile
import asyncio
import json
import os
import sys
import picker_web_lib as lib
import perf_web_lib as pl

# The budgets (section 5 of the spec: measured "after", with the headroom stated there).
BUDGET = dict(
    piece_ms_median=4.0,        # the owner's floor; measured after about 0.5
    long_tasks_over_50ms=0,
    frames_dropped=3,
    heap_growth_after_gc_mb=15.0,
    dom_elements=600,           # measured about 241 for 400 messages
    first_render_ms=800,        # measured 110 to 430 under load
    switch_back_ms=40,          # measured 4 to 6 (55 before)
    resize_step_ms=50,          # layout + style recalculation of one window size of the sweep (docs/specs/ui-performance.md section 5)
)
# The window sizes of the resize sweep (width, height): wide, laptop, narrow window, phone width, back to the start.
SWEEP = [(1600, 900), (1200, 820), (900, 520), (700, 600), (480, 800), (360, 640), (1200, 820)]
# Per streamed piece: the components that must not render at all, and the ceiling of those that may (the bubble of the answer and its markdown).
NEVER = ("App", "Chat", "Sidebar", "WorkPanel", "Toasts")
CEILING = dict(StreamBubble=1.05, Bubble=1.05, Markdown=1.05, MarkdownBlock=1.25)

SETTLE = "window.__frame2().then(() => window.__frame2()).then(() => window.__frame2())"
EMIT = "window.__emit(%s)"


def emit(page, ev):
    return page.js(EMIT % json.dumps(dict(ev, sessionId="s1")))


async def functional(env, results):
    page = env.page
    msgs = pl.history()
    await env.open("dark", init=pl.INIT, messages={"s1": msgs}, sessions={"s1": {"title": "Long conversation", "updatedAt": "2026-11-28T09:00:00Z"}})
    await page.until(f"(() => {{ const b = document.querySelectorAll('.bubble.assistant'); const l = b[b.length - 1]; return !!l && l.textContent.includes({json.dumps(pl.MARKER)}); }})()", "the last message", seconds=30)
    await page.js(SETTLE)
    r = results
    r["long: the end of the conversation is shown, at the bottom"] = await page.js("(() => { const m = document.querySelector('.messages'); return m.scrollHeight - m.scrollTop - m.clientHeight < 40; })()")
    n = await page.js("document.querySelectorAll('.msg-slot').length")
    r["long: only part of the 400 messages is drawn"] = 5 <= n <= 80
    r["long: the list says it is a feed of 400 articles, each with its place"] = await page.js("(() => { const m = document.querySelector('.messages'); const s = [...m.querySelectorAll('.msg-slot')]; return m.getAttribute('role') === 'feed' && m.getAttribute('aria-label').includes('400') && s.every((e) => e.getAttribute('role') === 'article' && e.getAttribute('aria-setsize') === '400' && Number(e.getAttribute('aria-posinset')) === Number(e.dataset.i) + 1); })()")
    r["long: the items are in order in the page (the order of the keyboard)"] = await page.js("(() => { const i = [...document.querySelectorAll('.msg-slot')].map((e) => Number(e.dataset.i)); return i.every((v, k) => k === 0 || v === i[k - 1] + 1) && i[i.length - 1] === 399; })()")
    # Scroll up in steps through items nobody has measured: what is on the screen does not move.
    dev = await page.js("""(async () => {
      const m = document.querySelector('.messages'); const settle = () => %s;
      m.scrollTop = m.scrollHeight / 2; await settle();
      const out = [];
      for (let k = 0; k < 14; k++) {
        const mr = m.getBoundingClientRect();
        const ref = [...m.querySelectorAll('.msg-slot')].find((s) => s.getBoundingClientRect().top >= mr.top + 10);
        const i = ref.dataset.i; const t0 = ref.getBoundingClientRect().top;
        m.scrollTop -= 400; await settle();
        const again = m.querySelector('.msg-slot[data-i="' + i + '"]');
        out.push(again ? Math.abs(again.getBoundingClientRect().top - t0 - 400) : 999);
      }
      return out; })()""" % SETTLE)
    r[f"long: scrolling up through unmeasured items does not move what is on the screen (worst {max(dev):.1f} px)"] = max(dev) <= 3
    r["long: the work done by scrolling is bounded (DOM elements)"] = await page.js("document.getElementsByTagName('*').length") < BUDGET["dom_elements"] * 1.5
    # The top of the conversation.
    await page.js("document.querySelector('.messages').scrollTop = 0")
    await page.js(SETTLE)
    r["long: the first message is drawn at the top"] = await page.js("document.querySelector('.msg-slot[data-i=\"0\"]') !== null && document.querySelector('.msg-slot[data-i=\"0\"]').textContent.includes('question 0')")
    # Jump to a message.
    await page.js("window.dispatchEvent(new CustomEvent('kagent-jump-message', { detail: 150 }))")
    await asyncio.sleep(0.4)
    await page.js(SETTLE)
    off = await page.js("(() => { const m = document.querySelector('.messages'); const s = m.querySelector('.msg-slot[data-i=\"150\"]'); return s ? s.getBoundingClientRect().top - m.getBoundingClientRect().top : 9999; })()")
    r[f"long: a jump to message 150 lands on it (at {off:.0f} px from the top)"] = -5 <= off <= 60
    # A selection across messages, and the focus, stay drawn when the screen is far away.
    await page.js("""(() => { const a = document.querySelector('.msg-slot[data-i="150"]'); const b = document.querySelector('.msg-slot[data-i="153"]');
      const range = document.createRange(); range.setStart(a.querySelector('.bubble'), 0); range.setEnd(b.querySelector('.bubble'), 1);
      const sel = getSelection(); sel.removeAllRanges(); sel.addRange(range); window.__selected = sel.toString().length; })()""")
    await page.js("document.querySelector('.messages').scrollTop = 0")
    await page.js(SETTLE)
    await asyncio.sleep(0.2)
    r["long: a selection across several messages keeps its messages drawn when the screen is elsewhere"] = await page.js("document.querySelector('.msg-slot[data-i=\"150\"]') !== null && document.querySelector('.msg-slot[data-i=\"153\"]') !== null && getSelection().toString().length === window.__selected && window.__selected > 100")
    await page.js("getSelection().removeAllRanges(); document.querySelector('.messages').scrollTop = 0")
    await page.js(SETTLE)
    await page.js("(() => { const b = document.querySelector('.msg-slot[data-i=\"3\"] .tool-head'); if (b) b.focus(); })()")
    await page.js("document.querySelector('.messages').scrollTop = 6000")
    await page.js(SETTLE)
    await asyncio.sleep(0.2)
    r["long: the item with the keyboard focus stays drawn and focused when the screen is elsewhere"] = await page.js("document.activeElement && document.activeElement.classList.contains('tool-head') && document.activeElement.closest('.msg-slot').dataset.i === '3'")
    await page.js("document.activeElement.blur(); document.querySelector('.messages').scrollTop = document.querySelector('.messages').scrollHeight")
    await page.js(SETTLE)
    await asyncio.sleep(0.2)
    # Stick to the bottom while streaming, unless the owner scrolled up.
    near = "(() => { const m = document.querySelector('.messages'); return m.scrollHeight - m.scrollTop - m.clientHeight; })()"
    await emit(page, {"type": "turnStarted", "turnId": "t2", "input": "go"})
    await emit(page, {"type": "messageAppended", "message": {"role": "user", "content": "stream again"}})
    await asyncio.sleep(0.2)
    answer = pl.long_answer()
    pieces = [answer[i:i + 20] for i in range(0, 1200, 20)]
    for p in pieces[:30]:
        await emit(page, {"type": "textDelta", "turnId": "t2", "text": p})
        await asyncio.sleep(0.03)
    await page.js(SETTLE)
    r["stick: the end is followed while the answer grows and the owner is at it"] = await page.js(near) < 40
    await page.js("document.querySelector('.messages').scrollTop -= 700")
    await page.js(SETTLE)
    top = await page.js("document.querySelector('.messages').scrollTop")
    for p in pieces[30:]:
        await emit(page, {"type": "textDelta", "turnId": "t2", "text": p})
        await asyncio.sleep(0.03)
    await page.js(SETTLE)
    r["stick: an owner who scrolled up is left where they are while the answer grows"] = abs(await page.js("document.querySelector('.messages').scrollTop") - top) <= 2
    await page.js("document.querySelector('.messages').scrollTop = document.querySelector('.messages').scrollHeight")
    await page.js(SETTLE)
    await emit(page, {"type": "textDelta", "turnId": "t2", "text": "\n\nmore words after the owner came back to the end " * 3})
    await page.js(SETTLE)
    r["stick: back at the end, the answer is followed again"] = await page.js(near) < 40
    # The window changes size: the end stays the end.
    await env.size(900, 520)
    await page.js(SETTLE)
    await asyncio.sleep(0.2)
    r["resize: the end stays in view when the window changes size"] = await page.js(near) < 60
    await env.size(1200, 820)
    await page.js(SETTLE)
    await emit(page, {"type": "turnFinished", "turnId": "t2", "status": "completed", "usage": {"inputTokens": 0, "outputTokens": 0}})
    await resize_sweep(env, results)
    await burst_and_hidden(env, results)
    await other_views(env, results)


async def layout_ms(page):
    m = (await page.send("Performance.getMetrics"))["metrics"]
    v = {e["name"]: e["value"] for e in m}
    return (v["LayoutDuration"] + v["RecalcStyleDuration"]) * 1000


async def resize_sweep(env, results):
    """The window goes through a set of sizes: each step's layout and style cost is under the budget (best of 2 passes, the machine is shared),
    the end of the conversation stays in view, the window of drawn items stays small and nothing in the page is wider than the window."""
    page, r = env.page, results
    await page.send("Performance.enable")
    near = "(() => { const m = document.querySelector('.messages'); return m.scrollHeight - m.scrollTop - m.clientHeight; })()"
    await page.js("document.querySelector('.messages').scrollTop = document.querySelector('.messages').scrollHeight")
    await page.js(SETTLE)
    cost = {}
    for _ in range(2):
        for w, h in SWEEP:
            before = await layout_ms(page)
            await env.size(w, h)
            await page.js(SETTLE)
            cost[(w, h)] = min(cost.get((w, h), 1e9), round(await layout_ms(page) - before, 1))
    worst = max(cost.values())
    r[f"resize: the layout and style cost of a size step is {worst} ms at most over {len(SWEEP)} steps (budget {BUDGET['resize_step_ms']}; {cost})"] = worst <= BUDGET["resize_step_ms"]
    await env.size(1200, 820)
    await page.js(SETTLE)
    await asyncio.sleep(0.2)
    r["resize: after the sweep the end of the conversation is in view"] = await page.js(near) < 60
    r["resize: after the sweep only part of the 400 messages is drawn"] = await page.js("document.querySelectorAll('.msg-slot').length") <= 80
    await env.size(360, 640)
    await page.js(SETTLE)
    r["resize: at phone width nothing makes the page scroll sideways"] = await page.js("document.documentElement.scrollWidth <= window.innerWidth + 1")
    await env.size(1200, 820)
    await page.js(SETTLE)


# Other views (ui-performance.md section 6): the store change that is not theirs, and the views that must not render at it.
# {view button label: (the counted component, the event that is not its own)}
OTHER = {"Alerts": ("Alerts", "tasksChanged"), "Changes": ("Changes", "ticketChanged"), "Tasks": ("Tasks", "changeRecorded"), "Tickets": ("Tickets", "runUpdated"), "Runs": ("Runs", "tasksChanged")}
OWN = {"Alerts": "alertRaised", "Changes": "changeRecorded", "Tasks": "tasksChanged", "Tickets": "ticketChanged", "Runs": "runUpdated"}


async def other_views(env, results):
    """A view open, an event that bumps a key the view does not read: it renders 0 times. Its own key's event renders it (the test is not blind)."""
    page, r = env.page, results
    await env.open("dark", init=pl.INIT, messages={"s1": [{"role": "user", "content": "go"}]}, sessions={"s1": {"title": "Views", "updatedAt": "2026-11-28T09:00:00Z"}})
    await page.until("document.querySelectorAll('.bubble').length === 1", "the question")
    for label, (name, other) in OTHER.items():
        await page.js("(() => { const b = [...document.querySelectorAll('.sb-nav-item')].find((e) => e.textContent.trim().toLowerCase() === %s || e.getAttribute('aria-label') === %s); if (b) b.click(); })()" % (json.dumps(label.lower()), json.dumps(label)))
        await asyncio.sleep(0.5)
        await page.js(SETTLE)
        await page.js("window.__renders = {}")
        for _ in range(5):
            await emit(page, {"type": other})
            await page.js(SETTLE)
        n = await page.js("(window.__renders || {})[%s] || 0" % json.dumps(name))
        r[f"{label}: five store changes that are not its own render it {n} times (budget 0)"] = n == 0
        await page.js("window.__renders = {}")
        await emit(page, {"type": OWN[label]})
        await page.js(SETTLE)
        m = await page.js("(window.__renders || {})[%s] || 0" % json.dumps(name))
        r[f"{label}: a change of its own key renders it ({m} times)"] = m >= 1


async def burst_and_hidden(env, results):
    """Pieces faster than frames, and frames that never come: the text is complete."""
    page, r = env.page, results
    await env.open("dark", init=pl.INIT, messages={"s1": [{"role": "user", "content": "go"}]}, sessions={"s1": {"title": "Burst", "updatedAt": "2026-11-28T09:00:00Z"}})
    await page.until("document.querySelectorAll('.bubble').length === 1", "the question")
    await emit(page, {"type": "turnStarted", "turnId": "t3", "input": "go"})
    words = [f"w{i}" for i in range(2000)]
    await page.js("window.__renders = {}")
    await page.js("(() => { const words = %s; for (const w of words) window.__emit({ type: 'textDelta', sessionId: 's1', turnId: 't3', text: w + ' ' }); })()" % json.dumps(words))
    await page.until("(() => { const b = [...document.querySelectorAll('.bubble.assistant')].pop(); return !!b && b.textContent.includes('w1999'); })()", "the burst shown")
    shown = await page.js("[...document.querySelectorAll('.bubble.assistant')].pop().textContent.trim()")
    r["burst: 2000 pieces faster than the frames are all shown, in order"] = shown == " ".join(words)
    renders = await page.js("window.__renders")
    r[f"burst: and drawn in a few frames, not 2000 times (StreamBubble rendered {renders.get('StreamBubble')} times)"] = renders.get("StreamBubble", 0) <= 6
    # Frames stop: the page asks for a frame and never gets it (a hidden tab).
    await emit(page, {"type": "messageAppended", "message": {"role": "assistant", "content": "stored"}})
    await page.js("window.__raf = window.requestAnimationFrame; window.requestAnimationFrame = () => 0")
    await page.js("(() => { for (const w of ['alpha', 'beta', 'gamma']) window.__emit({ type: 'textDelta', sessionId: 's1', turnId: 't3', text: w + ' ' }); })()")
    await asyncio.sleep(0.5)
    r["hidden: with no frames the pieces are shown by the timer, complete"] = await page.js("[...document.querySelectorAll('.bubble.assistant')].pop().textContent.trim()") == "alpha beta gamma"
    await page.js("window.__emit({ type: 'textDelta', sessionId: 's1', turnId: 't3', text: 'delta' })")
    await emit(page, {"type": "messageAppended", "message": {"role": "assistant", "content": "alpha beta gamma delta"}})
    await page.js("window.requestAnimationFrame = window.__raf")
    await asyncio.sleep(0.3)
    r["hidden: the stored answer replaces the streamed one, once"] = await page.js("[...document.querySelectorAll('.bubble.assistant')].map(b => b.textContent.trim())") == ["stored", "alpha beta gamma delta"]


def judge(runs, results):
    best = lambda k: min(r[k] for r in runs)
    for k in ("piece_ms_median", "first_render_ms", "switch_back_ms"):
        results[f"budget: {k} best of {len(runs)} = {best(k)} (budget {BUDGET[k]})"] = best(k) <= BUDGET[k]
    # A long task or a dropped frame is the machine's as often as the page's: judged on the best run, as the timings.
    for k in ("long_tasks_over_50ms", "frames_dropped"):
        results[f"budget: {k} best of {len(runs)} = {best(k)} (budget {BUDGET[k]})"] = best(k) <= BUDGET[k]
    for i, r in enumerate(runs):
        t = f"run {i + 1}"
        results[f"{t}: the heap grew {r['heap_growth_after_gc_mb']} MB after the stream and a collection (budget {BUDGET['heap_growth_after_gc_mb']})"] = r["heap_growth_after_gc_mb"] <= BUDGET["heap_growth_after_gc_mb"]
        results[f"{t}: {r['dom_elements']} DOM elements for 400 messages (budget {BUDGET['dom_elements']})"] = r["dom_elements"] <= BUDGET["dom_elements"] and r["dom_elements_after_stream"] <= BUDGET["dom_elements"]
        results[f"{t}: the conversation opens at its end, and the stream is shown"] = r["at_bottom"] and r["streamed_text_shown"]
        per = r["renders_per_piece"]
        results[f"{t}: a streamed piece renders {', '.join(f'{k} {v}' for k, v in sorted(per.items()))}"] = all(per.get(k, 0) == 0 for k in NEVER) and all(v <= CEILING.get(k, 0) for k, v in per.items())
        results[f"{t}: no error in the page"] = not r["errors"]


async def main():
    results = {}
    made = not os.environ.get("KAGENT_PERF_DIST")
    dist = os.environ.get("KAGENT_PERF_DIST") or pl.build_perf()
    try:
        lib.DIST = dist
        async with lib.Env("kagent-perf", tempfile.gettempdir() + "/kagent-perf-shots") as env:
            await functional(env, results)
            runs = []
            for _ in range(3):
                runs.append(await pl.one_run(env))
            errors = [e for e in env.page.errors if "recording" not in e and "/images/" not in e]
            results["no console errors"] = not errors
            if errors:
                print("ERRORS", errors[:5])
        judge(runs, results)
        for i, r in enumerate(runs):
            print(f"--- run {i + 1}")
            print(pl.table(r))
    finally:
        pl.cleanup(dist, made)
    return lib.report(results)


sys.exit(asyncio.run(main()))
