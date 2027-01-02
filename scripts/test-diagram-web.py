#!/usr/bin/env python3
"""Diagrams in an answer (docs/specs/diagrams.md sections 5 and 8) in headless Chrome against a throwaway daemon that serves the stored diagrams from its
own temporary data folder (the real route): both types draw, their code loads with the first diagram, no two texts overlap at the limits (12 actors, 40
messages, 200 spans), hostile labels show as text and run nothing, the page never scrolls sideways, the box stops at 600 px and scrolls with the actors
kept at the top, Full size opens and closes by keyboard, and a missing and a malformed diagram leave the answer readable. Mermaid fences are in diagram_mermaid_web.py (section 12). Editing a flow is in diagram_edit_web.py (section 13). Dark and light at 1280x800 and
700x500. The layout's own checks (without a browser) are diagram_layout_web.py and diagram_flow_web.py. Screenshots go to
/tmp/kagent-dg-web-shots/. Run from the repo root with a build of web/ (KAGENT_DIST=<dir> names one elsewhere) and a debug daemon."""
import asyncio, json, os, sys, tempfile
import diagram_flow_page_web
import diagram_edit_web
import diagram_flow_web
import diagram_layout_web
import diagram_mermaid_web
import picker_web_lib as lib
from picker_web_lib import Env, report

SHOTS = tempfile.gettempdir() + "/kagent-dg-web-shots"
HOSTILE = ['<img src=x onerror="window.__pwned=1">', "</svg><script>window.__pwned=1</script>", "a \"quoted\" 'label' &amp; <b>"]


def words(n, i):
    return (f"part{i} of a long label " * 4)[:n].rstrip()


def seq(title, actors, messages, evidence="illustrative"):
    return {"version": 1, "title": title, "type": "sequence", "evidence": evidence, "actors": actors,
            "messages": [{"kind": "call", **m} for m in messages]}


def falls(title, spans, evidence="measured", unit="ms"):
    return {"version": 1, "title": title, "type": "waterfall", "evidence": evidence, "unit": unit, "spans": [{"status": "ok", **s} for s in spans]}


def msg(f, t, label, kind="call"):
    return {"from": f, "to": t, "label": label, "kind": kind}


def span(i, name, start, end=None, parent=None, status="ok"):
    s = {"id": i, "name": name, "start": start, "status": status}
    if end is not None:
        s["end"] = end
    if parent:
        s["parent"] = parent
    return s


SMALL_SEQ = seq("Sign in", [{"id": "web", "label": "Browser"}, {"id": "api", "label": "API", "sub": "kagentd"}, {"id": "db", "label": "Database"}],
                [msg("web", "api", "POST /login"), msg("api", "db", "look up user"), msg("db", "api", "row", "return"), msg("api", "api", "check the password"),
                 msg("api", "web", "audit event", "async"), msg("api", "web", "401 wrong password", "fail")], "from_source")
SMALL_FALLS = falls("Slow request", [span("r", "GET /report", 0, 940), span("a", "auth", 2, 11, "r"), span("q", "query", 12, 880, "r"),
                    span("c", "cache miss", 14, 16, "q", "error"), span("t", "render", 882, 935, "r"), span("s", "send", 936, None, "r", "running"),
                    span("x", "retry", 40, 60, "q", "cancelled")])
BIG_SEQ = seq("Everything at once", [{"id": f"a{i}", "label": words(60, i), "sub": words(40, i)} for i in range(12)],
              [msg(f"a{i % 12}", f"a{(i + (0 if i % 7 == 3 else 1 + i % 4)) % 12}", "w" * 60 if i % 5 == 0 else words(60, i), ["call", "return", "async", "fail"][i % 4]) for i in range(40)], "measured")
BIG_FALLS = falls("Two hundred spans", [span(f"s{i}", "n" * 60 if i % 9 == 0 else words(60, i), i * 7, i * 7 + 40, f"s{i - 1}" if i % 12 else None, "error" if i % 13 == 5 else "ok") for i in range(200)])
HOSTILE_SEQ = seq(HOSTILE[2], [{"id": "a", "label": HOSTILE[0], "sub": "<b>sub</b>"}, {"id": "b", "label": HOSTILE[1]}], [msg("a", "b", HOSTILE[0]), msg("b", "a", HOSTILE[1], "return")])
HOSTILE_FALLS = falls("<img src=x>", [span("a", HOSTILE[0], 0, 5), span("b", HOSTILE[1], 1, 2, "a")])
MALFORMED = {"version": 1, "title": "broken", "type": "sequence", "evidence": "measured", "actors": [], "messages": []}

SESSIONS = {
    "small": [SMALL_SEQ, SMALL_FALLS],
    "bigseq": [BIG_SEQ],
    "bigfalls": [BIG_FALLS],
    "hostile": [HOSTILE_SEQ, HOSTILE_FALLS, MALFORMED, "junk", None],
    **diagram_flow_page_web.SESSIONS,
    **diagram_edit_web.SESSIONS,
}


def answer(sid, diagrams):
    """The answer text of a session: a sentence before and after each marker."""
    parts = []
    for n in range(1, len(diagrams) + 1):
        parts.append(f"Before diagram {n}.\n\n::diagram{{id=\"{sid}/{n}\"}}\n\nAfter diagram {n}.")
    return "\n\n".join(parts)


def stored(env):
    """The diagrams as the daemon stores them, in its own temporary data folder."""
    for sid, diagrams in SESSIONS.items():
        folder = f"{env.home}/data/diagrams/{sid}"
        os.makedirs(folder, mode=0o700, exist_ok=True)
        for n, d in enumerate(diagrams, 1):
            if d is not None:
                with open(f"{folder}/{n}.json", "w") as f:
                    f.write("{not json" if d == "junk" else json.dumps(d))


# A local model made both diagrams and lost the first marker's colons (seen in the runs of 2026-12-30): the page draws it under the answer.
LOST = [{"role": "user", "content": "show me"}, {"role": "assistant", "content": "", "toolCalls": [{"id": "c1", "name": "diagram_show", "input": {}}]},
        {"role": "tool", "toolCallId": "c1", "toolName": "diagram_show", "content": '::diagram{id="small/1"}\nPut this line on its own line in your answer.'},
        {"role": "assistant", "content": 'Here it is:\n\ndiagram{id="small/1"}\n\nThat is all.'}, {"role": "user", "content": "thanks"}, {"role": "assistant", "content": "Welcome."}]
CFG = dict(sessions={sid: {"title": sid} for sid in [*SESSIONS, "lost", *diagram_mermaid_web.MESSAGES]}, messages={"lost": LOST, **{sid: [{"role": "user", "content": "show me"}, {"role": "assistant", "content": answer(sid, d)}] for sid, d in SESSIONS.items()}, **diagram_mermaid_web.MESSAGES,
                                                             "editflow": diagram_edit_web.messages("editflow"),
                                                             "s1": [{"role": "user", "content": "hello"}, {"role": "assistant", "content": "no diagram here"}]})

# Every pair of texts of one drawing that cover each other by more than a pixel.
OVERLAPS = """(root) => { const out = []; for (const svg of root.querySelectorAll('svg.dg-svg')) { const t = [...svg.querySelectorAll('text')].map(e => [e.textContent, e.getBoundingClientRect()]);
  t.sort((a, b) => a[1].top - b[1].top);
  for (let i = 0; i < t.length; i++) for (let j = i + 1; j < t.length && t[j][1].top < t[i][1].bottom - 1; j++) { const a = t[i][1], b = t[j][1];
    if (Math.min(a.right, b.right) - Math.max(a.left, b.left) > 1 && Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > 2) out.push([t[i][0], t[j][0]]); } } return out.slice(0, 4); }"""
NO_SIDEWAYS = "document.documentElement.scrollWidth <= innerWidth + 1 && [...document.querySelectorAll('.md, .bubble')].every(e => e.scrollWidth <= e.clientWidth + 1)"
CHUNK = "performance.getEntriesByType('resource').some(r => /\\/Diagram-[\\w-]+\\.js/.test(r.name))"
FIG = lambda n, sid: f"document.querySelector('figure[data-diagram=\"{sid}/{n}\"]')"


async def open_chat(env, theme, sid, count):
    await env.open(theme, path=f"chat/{sid}", ready=".bubble", **CFG)
    await env.page.until(f"document.querySelectorAll('figure[data-diagram], .dg-note, .md-diagram-failed').length >= {count}", f"the diagrams of {sid}")
    await env.page.settle(0.5)


async def shot_of(env, name, expr):
    """A screenshot with `expr` scrolled to the top of the chat."""
    await env.page.js(f"{expr}.scrollIntoView({{block: 'start'}})")
    await env.page.settle(0.4)
    await env.page.shot(name)


async def small(env, results, theme, t):
    page = env.page
    await env.open(theme, path="chat/s1", ready=".bubble", **CFG)
    results[f"{t}: without a diagram its code is not loaded"] = not await page.js(CHUNK)
    await open_chat(env, theme, "small", 2)
    results[f"{t}: with the first diagram its code loads as a chunk of its own"] = await page.js(CHUNK)
    s, w = FIG(1, "small"), FIG(2, "small")
    results[f"{t}: a sequence draws with its title, badge and six arrows"] = await page.js(f"{s}.querySelector('.dg-title').textContent === 'Sign in' && {s}.querySelector('.dg-badge').textContent === 'from source' && {s}.querySelectorAll('g[data-kind]').length === 6")
    results[f"{t}: a return is dashed and a failure has a mark"] = await page.js(f"getComputedStyle({s}.querySelector('[data-kind=return] .dg-line')).strokeDasharray !== 'none' && getComputedStyle({s}.querySelector('[data-kind=call] .dg-line')).strokeDasharray === 'none' && !!{s}.querySelector('[data-kind=fail] .dg-mark')")
    results[f"{t}: the drawing is an image named by the title with the messages as its description"] = await page.js(f"(() => {{ const e = {s}.querySelector('svg[role=img]'); return e.getAttribute('aria-label') === 'Sign in' && e.querySelector('desc').textContent.includes('3. Database to API: row (return)'); }})()")
    results[f"{t}: a waterfall draws a row per span with a badge and a total"] = await page.js(f"{w}.querySelectorAll('g[data-status]').length === 7 && {w}.querySelector('.dg-badge').textContent === 'measured' && {w}.querySelector('.dg-total').textContent === 'total at least 940 ms'")
    results[f"{t}: a row's name says its status in words"] = await page.js(f"[...{w}.querySelectorAll('g[data-status] > title')].some(e => e.textContent.includes('cache miss: failed'))")
    results[f"{t}: text is at least 12 px"] = await page.js("[...document.querySelectorAll('.dg-svg text')].every(e => parseFloat(getComputedStyle(e).fontSize) >= 12)")
    for fig, kind in ((s, "sequence"), (w, "waterfall")):
        results[f"{t}: the texts of the small {kind} do not overlap"] = await page.js(f"({OVERLAPS})({fig}).length === 0")
    results[f"{t}: the page never scrolls sideways (small)"] = await page.js(NO_SIDEWAYS)
    name = t.replace(" ", "-")
    await shot_of(env, f"small-sequence-{name}", s)
    await shot_of(env, f"small-waterfall-{name}", w)


async def limits(env, results, theme, t):
    page = env.page
    name = t.replace(" ", "-")
    for sid, kind, rows, count in (("bigseq", "sequence", "g[data-kind]", 40), ("bigfalls", "waterfall", "g[data-status]", 200)):
        await open_chat(env, theme, sid, 1)
        f = FIG(1, sid)
        results[f"{t}: the {kind} at the limits draws all {count} rows"] = await page.js(f"{f}.querySelectorAll('{rows}').length === {count}")
        over = await page.js(f"({OVERLAPS})({f})")
        results[f"{t}: no label of the {kind} at the limits covers another"] = over == []
        if over:
            print("OVERLAP", kind, over)
        results[f"{t}: the {kind} stops at 600 px and scrolls in its own box"] = await page.js(f"(() => {{ const b = {f}.querySelector('.dg-scroll'); return b.clientHeight <= 600 && b.scrollHeight > b.clientHeight && getComputedStyle(b).overflow === 'auto'; }})()")
        results[f"{t}: the page never scrolls sideways ({kind} at the limits)"] = await page.js(NO_SIDEWAYS)
        await shot_of(env, f"limits-{kind}-{name}", f)
        # The top of the box keeps the actors or the axis while the rows scroll, down and sideways.
        kept = await page.js(f"(() => {{ const b = {f}.querySelector('.dg-scroll'), h = b.querySelector('.dg-sticky'); b.scrollTop = 500; b.scrollLeft = 200; const ok = b.scrollTop > 0 && Math.abs(h.getBoundingClientRect().top - b.getBoundingClientRect().top) <= 1; return ok; }})()")
        results[f"{t}: the head of the {kind} stays at the top while it scrolls"] = kept
        await page.settle(0.3)
        await page.shot(f"limits-{kind}-scrolled-{name}")


async def full_size(env, results, theme, t):
    page = env.page
    await open_chat(env, theme, "bigseq", 1)
    button = f"{FIG(1, 'bigseq')}.querySelector('button.dg-button')"
    await page.js(f"{button}.focus()")
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("!!document.querySelector('.dg-full[role=dialog]')", "full size")
    results[f"{t}: Full size opens by keyboard with the focus inside"] = await page.js("document.querySelector('.dg-full').contains(document.activeElement) && document.querySelector('.dg-full').getAttribute('aria-label') === 'Everything at once'")
    await page.settle(0.4)
    results[f"{t}: Full size covers the page, the drawing is not capped at 600 px and scrolls"] = await page.js("(() => { const d = document.querySelector('.dg-full'), r = d.getBoundingClientRect(), b = d.querySelector('.dg-scroll'); return r.width >= innerWidth - 1 && r.height >= innerHeight - 1 && b.clientHeight > innerHeight - 80 && b.scrollHeight > b.clientHeight; })()")
    results[f"{t}: the page never scrolls sideways (Full size)"] = await page.js("document.documentElement.scrollWidth <= innerWidth + 1")
    await page.shot(f"full-{t.replace(' ', '-')}")
    await page.key("Escape", "Escape", 27)
    await page.until("!document.querySelector('.dg-full')", "closed")
    results[f"{t}: Escape closes Full size and the focus returns to its button"] = await page.js(f"document.activeElement === {button}")


async def hostile(env, results, theme, t):
    page = env.page
    await open_chat(env, theme, "hostile", 5)
    s, w = FIG(1, "hostile"), FIG(2, "hostile")
    text = await page.js(f"{s}.textContent + {w}.textContent")
    squeezed = "".join(text.split())
    results[f"{t}: hostile labels show as text"] = all("".join(h.split()) in squeezed for h in HOSTILE[:2]) and HOSTILE[2] in text
    results[f"{t}: and run nothing: no element of theirs, no script"] = await page.js("!window.__pwned && !document.querySelector('.md img, .md script, .md b') && !document.querySelector('figure[data-diagram] img, figure[data-diagram] script')")
    notes = await page.js("[...document.querySelectorAll('.dg-note')].map(n => n.textContent)")
    results[f"{t}: a malformed and an unreadable diagram say they could not be drawn, a missing one that it is gone"] = notes == ["diagram could not be drawn", "diagram could not be drawn", "diagram no longer available"]
    body = await page.js("document.querySelector('.md').innerText")
    results[f"{t}: the answer around them stays readable"] = all(f"Before diagram {n}." in body and f"After diagram {n}." in body for n in range(1, 6))
    results[f"{t}: the page never scrolls sideways (hostile)"] = await page.js(NO_SIDEWAYS)
    await shot_of(env, f"hostile-{t.replace(' ', '-')}", s)
    await shot_of(env, f"missing-{t.replace(' ', '-')}", "document.querySelector('.dg-note')")


async def lost(env, results, theme, t):
    page = env.page
    await open_chat(env, theme, "lost", 1)
    results[f"{t}: a diagram whose marker the answer lost is drawn once, under that answer and before the next message"] = await page.js(
        "(() => { const f = document.querySelectorAll('figure[data-diagram=\"small/1\"]'), b = [...document.querySelectorAll('.bubble')]; const at = (s) => b.find(e => e.textContent.includes(s)); "
        "return f.length === 1 && !!(at('That is all.').compareDocumentPosition(f[0]) & 4) && !!(f[0].compareDocumentPosition(at('thanks')) & 4); })()")
    results[f"{t}: the page never scrolls sideways (lost)"] = await page.js("document.documentElement.scrollWidth <= innerWidth + 1")
    await shot_of(env, f"lost-{t.replace(' ', '-')}", "document.querySelector('figure[data-diagram]')")


async def main():
    results = {}
    diagram_layout_web.run(results, lib.ROOT)
    diagram_flow_web.run(results, lib.ROOT)
    diagram_mermaid_web.run(results, lib.ROOT)
    diagram_edit_web.run(results, lib.ROOT)
    async with Env("kagent-dg", SHOTS) as env:
        stored(env)
        for w, h in ((1280, 800), (700, 500)):
            for theme in ("dark", "light"):
                await env.size(w, h)
                t = f"{w} {theme}"
                await small(env, results, theme, t)
                await limits(env, results, theme, t)
                await full_size(env, results, theme, t)
                await hostile(env, results, theme, t)
                await lost(env, results, theme, t)
                await diagram_flow_page_web.flows(env, results, t, open_chat, NO_SIDEWAYS)
                await diagram_mermaid_web.mermaid(env, results, t, CFG, OVERLAPS, NO_SIDEWAYS, diagram_flow_page_web.CATCH)
                await diagram_mermaid_web.streaming(env, results, t, CFG)
                # The editor is not offered on a narrow window, so it runs at the wide size only.
                if w == 1280:
                    await diagram_edit_web.edit(env, results, theme, t, CFG, NO_SIDEWAYS)
        # The missing diagram is a 404 and the refused edit a 409 by design, which the browser logs.
        errors = [e for e in env.page.errors if not ("status of 404" in e and "/api/diagrams/hostile/5" in e)
                  and not ("status of 409" in e and "/api/sessions/editflow/diagrams/editflow.1/edit" in e)]
        results["no other console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
