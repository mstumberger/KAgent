"""Mermaid fences (docs/specs/diagrams.md section 12). `run`: the reader and the rows of notes and blocks without a browser
(scripts/diagram-mermaid/main.ts, built by vite and run by node). `mermaid`: the page, with the helpers of scripts/test-diagram-web.py,
which imports this. Alone: python3 scripts/diagram_mermaid_web.py runs the checks without a browser."""
import json, os, shutil, subprocess, sys, tempfile


def run(results, root):
    """The checks of main.ts as entries of `results`."""
    out = tempfile.mkdtemp(prefix=".dg-mermaid.", dir=f"{root}/web")
    try:
        subprocess.run([f"{root}/web/node_modules/.bin/vite", "build", "--ssr", f"{root}/scripts/diagram-mermaid/main.ts", "--outDir", out, "--emptyOutDir", "--logLevel", "error"],
                       cwd=f"{root}/web", check=True, timeout=120)
        entry = next(f for f in os.listdir(out) if f.startswith("main."))
        said = subprocess.run(["node", f"{out}/{entry}"], capture_output=True, text=True, timeout=60)
        checks = 0
        for line in said.stdout.splitlines():
            if line.startswith(("PASS ", "FAIL ")):
                checks += 1
                results[line[5:]] = line.startswith("PASS ")
            elif line.startswith("INFO "):
                print("  " + line[5:])
        results["mermaid: the checks ran to the end"] = said.returncode == 0 and checks > 150
        if said.returncode:
            print(said.stderr[-3000:])
    finally:
        shutil.rmtree(out, ignore_errors=True)


def fenced(source, lang="mermaid"):
    return f"```{lang}\n{source}\n```"


FLOW = """---
title: Release steps
---
flowchart LR
    subgraph ci [Checks]
        B[Build] --> T{Tests pass?}
    end
    A([Commit]) --> B
    T -->|yes| D[(Registry)]
    T -. no .-> A
    T --x F[Blocked]"""
SEQ = """sequenceDiagram
    participant U as User
    participant A as API
    participant D as Database
    Note left of U: Starts signed out
    U->>A: log in
    loop Up to three times
        A->>D: look up
        alt found
            D-->>A: row
        else not found
            D--xA: nothing
        end
    end
    Note over A,D: The password is checked here
    A->>A: check
    Note right of D: Writes an audit row
    A-->>U: token"""
LONG = "a long label of words a long label of words a long label of"
LIMITS = ("sequenceDiagram\n" + "".join(f"participant p{i} as {LONG[:56]} {i}\n" for i in range(12)) + f"loop {LONG}\nalt {LONG}\nopt {LONG}\npar {LONG}\n"
          + "".join(f"p{i % 12}->>p{(i * 5) % 12}: {LONG}\nNote {['left of p0', 'right of p11', 'over p0,p11', 'over p3'][i % 4]}: {LONG}\n" for i in range(40)) + "end\nend\nend\nend")
HOSTILE = ['<script>window.__pwned=1</script>', '<b onclick="window.__pwned=1">x</b>', "</svg><a href=javascript:1>"]
HOSTILE_FLOW = f'flowchart TD\n A["{HOSTILE[0]}"] -->|"{HOSTILE[2]}"| B["{HOSTILE[1].replace(chr(34), "#quot;")}"]'
NOT_DRAWN = ["classDiagram\n  A <|-- B", "flowchart TD\n  A --- B", "sequenceDiagram\n  box\n  a->>b: x\n  end"]
ANSWERS = {
    "mmdsmall": "Both:\n\n" + fenced(FLOW) + "\n\nand\n\n" + fenced(SEQ, "Mermaid") + "\n\nDone.",
    "mmdlimits": fenced(LIMITS),
    "mmdnot": "\n\n".join(fenced(s) for s in NOT_DRAWN) + "\n\n" + fenced("flowchart TD\n A-->B", "text") + "\n\nDone.",
    "mmdhostile": fenced(HOSTILE_FLOW) + "\n\n" + fenced(f"sequenceDiagram\n a->>b: {HOSTILE[0]}\n Note over a: {HOSTILE[2]}"),
}
MESSAGES = {sid: [{"role": "user", "content": "show me"}, {"role": "assistant", "content": a}] for sid, a in ANSWERS.items()}

FIGS = "document.querySelectorAll('figure.dg')"
F = lambda n: f"{FIGS}[{n}]"
# Every pair of rows of a sequence (a note, a block's edge, a message) that cover each other.
ROWS = """(f) => { const svg = f.querySelectorAll('.dg-scroll svg.dg-svg')[1]; const r = [...svg.querySelectorAll('[data-mark], g[data-kind]')].map(g => g.getBBox()).sort((a, b) => a.y - b.y);
  return r.filter((a, i) => i && a.y < r[i - 1].y + r[i - 1].height - 0.5).length; }"""


def button(scope, label):
    return f"[...{scope}.querySelectorAll('button')].find(b => b.textContent === {json.dumps(label)} || b.getAttribute('aria-label') === {json.dumps(label)})"


async def open_mermaid(env, theme, sid, count, cfg):
    await env.open(theme, path=f"chat/{sid}", ready=".bubble", **cfg)
    await env.page.until(f"{FIGS}.length >= {count}", f"the Mermaid diagrams of {sid}")
    await env.page.settle(0.5)


async def mermaid(env, results, t, cfg, overlaps, no_sideways, catch):
    page, theme = env.page, t.split()[1]
    name = t.replace(" ", "-")
    t = f"{t} mermaid"

    await open_mermaid(env, theme, "mmdsmall", 2, cfg)
    f, s = F(0), F(1)
    results[f"{t}: a flowchart draws with its title, the badge, nodes, arrows and the group"] = await page.js(
        f"(() => {{ const f = {f}; return f.querySelector('.dg-title').textContent === 'Release steps' && f.querySelector('.dg-badge').textContent === 'Mermaid' && f.dataset.type === 'flow' "
        "&& f.querySelectorAll('.dg-node').length === 5 && f.querySelectorAll('g[data-edge]').length === 5 && f.querySelectorAll('rect.dg-group').length === 1; })()")
    results[f"{t}: a sequence draws with its messages, notes and blocks"] = await page.js(
        f"(() => {{ const s = {s}; return s.querySelector('.dg-title').textContent === 'Sequence' && s.querySelectorAll('g[data-kind]').length === 6 "
        "&& [...s.querySelectorAll('[data-mark]')].map(m => m.dataset.mark).join() === 'note,open,open,part,close,close,note,note'; })()")
    results[f"{t}: the description names notes and blocks in their place"] = await page.js(
        f"(() => {{ const d = {s}.querySelector('desc').textContent; return d.startsWith('Note left of User: Starts signed out\\n1. User to API: log in\\n[loop: Up to three times]\\n2. API to Database: look up\\n[alt: found]') && d.includes('[end of loop]\\nNote over API and Database:'); }})()")
    results[f"{t}: no note or block covers a message or another"] = await page.js(f"({ROWS})({s}) === 0")
    over = await page.js(f"({overlaps})({s})")
    results[f"{t}: no text of the sequence covers another"] = over == []
    results[f"{t}: the page never scrolls sideways"] = await page.js(no_sideways)
    for fig, kind in ((f, "flow"), (s, "sequence")):
        await page.js(f"{fig}.scrollIntoView({{block: 'start'}})")
        await page.settle(0.4)
        await page.shot(f"mermaid-{kind}-{name}")

    # Show code and back: the block as it would stand without this, selectable.
    toggle = button(s, "Show code")
    pressed = await page.js(f"{toggle}.getAttribute('aria-pressed')")
    await page.js(f"{toggle}.click()")
    await page.settle(0.3)
    results[f"{t}: Show code switches to the code block, which can be selected"] = pressed == "false" and await page.js(
        f"(() => {{ const s = {s}, c = s.querySelector('pre.md-code code'); return !!c && c.textContent === {json.dumps(SEQ)} && !s.querySelector('svg.dg-svg') && getComputedStyle(c).userSelect !== 'none' "
        f"&& {button('s', 'Show drawing')}.getAttribute('aria-pressed') === 'true' && !{button('s', 'Full size')} && !{button('s', 'Save as SVG')}; }})()")
    results[f"{t}: the page never scrolls sideways with the code shown"] = await page.js(no_sideways)
    await page.shot(f"mermaid-code-{name}")
    await page.js(f"{button(s, 'Show drawing')}.click()")
    await page.settle(0.4)
    results[f"{t}: and Show drawing brings the drawing back"] = await page.js(f"!!{s}.querySelector('svg.dg-svg') && !{s}.querySelector('pre')")

    for fig, kind, sel in ((f, "flow", ".dg-node"), (s, "sequence", "[data-mark]")):
        count = await page.js(f"{fig}.querySelectorAll('{sel}').length")
        await page.js(f"{button(fig, 'Full size')}.click()")
        await page.until("!!document.querySelector('.dg-full')", "full size")
        await page.settle(0.4)
        results[f"{t}: Full size of the {kind} shows the whole drawing"] = await page.js(f"document.querySelector('.dg-full').querySelectorAll('{sel}').length === {count} && document.querySelector('.dg-full .dg-badge').textContent === 'Mermaid'")
        await page.key("Escape", "Escape", 27)
        await page.until("!document.querySelector('.dg-full')", "closed")
        await page.js(catch)
        await page.js(f"{button(fig, 'Save as SVG')}.click()")
        await page.until("window.__saved.length === 1", f"the SVG of the {kind}")
        await page.js(f"{button(fig, 'Save as PNG')}.click()")
        await page.until("window.__saved.length === 2", f"the PNG of the {kind}", 30)
        results[f"{t}: Save works for the {kind}"] = await page.js("(async () => { const [a, b] = window.__saved, x = await a.blob.text(); "
                                                                  f"return a.blob.type === 'image/svg+xml' && b.blob.type === 'image/png' && b.blob.size > 1000 && x.includes({json.dumps('Starts signed out' if kind == 'sequence' else 'Registry')}); }})()")

    await open_mermaid(env, theme, "mmdlimits", 1, cfg)
    f = F(0)
    results[f"{t}: at the limits all 40 messages, 40 notes and 8 block edges are drawn"] = await page.js(f"{f}.querySelectorAll('g[data-kind]').length === 40 && {f}.querySelectorAll('[data-mark]').length === 48")
    results[f"{t}: at the limits no note or block covers a message or another"] = await page.js(f"({ROWS})({f}) === 0")
    over = await page.js(f"({overlaps})({f})")
    results[f"{t}: at the limits no text covers another"] = over == []
    if over:
        print("OVERLAP mermaid", over)
    results[f"{t}: the page never scrolls sideways at the limits"] = await page.js(no_sideways)
    await page.js(f"{f}.scrollIntoView({{block: 'start'}}); {f}.querySelector('.dg-scroll').scrollTop = 0")
    await page.settle(0.4)
    await page.shot(f"mermaid-limits-{name}")

    await env.open(theme, path="chat/mmdnot", ready=".bubble", **cfg)
    await page.until("document.querySelectorAll('pre.md-code').length === 4", "the code blocks")
    await page.settle(1.0)
    results[f"{t}: what is not understood stays exactly the code block, with no box and no error"] = await page.js(
        f"(() => {{ const p = [...document.querySelectorAll('pre.md-code')]; return !{FIGS}.length && !document.querySelector('.dg-note, .md-diagram-failed') "
        f"&& p.map(e => e.textContent).join('~') === {json.dumps('~'.join(NOT_DRAWN + ['flowchart TD' + chr(10) + ' A-->B']))} && p[0].dataset.lang === 'mermaid'; }})()")
    await page.shot(f"mermaid-code-only-{name}")

    await open_mermaid(env, theme, "mmdhostile", 2, cfg)
    squeezed = "".join((await page.js(f"{F(0)}.textContent + {F(1)}.textContent")).split())
    results[f"{t}: hostile labels show as text"] = all("".join(h.split()) in squeezed for h in HOSTILE)
    results[f"{t}: and run nothing"] = await page.js("!window.__pwned && !document.querySelector('figure.dg script, figure.dg b, figure.dg a, figure.dg img')")


async def streaming(env, results, t, cfg):
    """An answer that is being written: its open fence is code; closed, it is drawn."""
    page, theme = env.page, t.split()[1]
    t = f"{t} mermaid"
    await env.open(theme, path="chat/s1", ready=".bubble", **cfg)
    emit = lambda ev: page.js("window.__emit(%s)" % json.dumps(dict(ev, sessionId="s1")))
    send = lambda text: emit({"type": "textDelta", "turnId": "t1", "text": text})
    await emit({"type": "turnStarted", "turnId": "t1", "input": "draw"})
    # A closed one first: the drawing's code is then loaded, so an open fence that were drawn would be at once.
    await send("First:\n\n```mermaid\nflowchart TD\n  X --> Y\n```\n\n")
    await page.until(f"{FIGS}.length === 1", "the drawing of the closed fence")
    await send("```mermaid\nflowchart TD\n  A --> B\n")
    await page.until(f"!!document.querySelector('pre.md-code') || {FIGS}.length > 1", "the open fence")
    await page.settle(1.0)
    results[f"{t}: while the fence is open its code shows"] = await page.js(f"{FIGS}.length === 1 && !!document.querySelector('pre.md-code') && document.querySelector('pre.md-code').textContent.includes('A --> B')")
    await send("```\n\nThat is it.")
    await page.until(f"{FIGS}.length === 2", "the drawing after the fence closed")
    results[f"{t}: once closed it is drawn, while the answer goes on"] = await page.js(f"{F(1)}.querySelectorAll('.dg-node').length === 2 && !document.querySelector('pre.md-code')")


if __name__ == "__main__":
    found = {}
    run(found, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    bad = [name for name, ok in found.items() if not ok]
    print("\n".join(f"FAIL {name}" for name in bad) or f"all {len(found)} checks passed")
    sys.exit(1 if bad else 0)
