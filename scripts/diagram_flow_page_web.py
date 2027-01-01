"""A flow in the page (docs/specs/diagrams.md sections 9.3 to 9.7), and Save as SVG / PNG for every type. scripts/test-diagram-web.py imports this: its
diagrams are stored with the others, and `flows` runs once for each size and theme with that suite's helpers. The diagrams are three graphs of the
trial (scripts/diagram-flow/graphs.json), the widest legal picture and hostile texts."""
import base64, json, os

HERE = os.path.dirname(os.path.abspath(__file__))
GRAPHS = json.load(open(f"{HERE}/diagram-flow/graphs.json"))
HOSTILE = ['<img src=x onerror="window.__pwned=1">', "</svg><script>window.__pwned=1</script>", "url(#a) \" onload=\"x"]


def flow(title, nodes, edges, evidence="illustrative"):
    """A flow as the daemon stores it: its defaults filled in."""
    return {"version": 1, "title": title, "type": "flow", "evidence": evidence, "nodes": [{"kind": "step", **n} for n in nodes], "edges": [{"kind": "normal", **e} for e in edges]}


def graph(name):
    g = GRAPHS[name]
    return flow(g["title"], g["nodes"], g["edges"])


LONG = "a long label of words a long label of words a long label of"
WIDE = flow("The widest: 40 nodes / a star", [{"id": f"n{i}", "label": LONG, "group": f"g{i % 8}" if i else "hub"} if i < 8 else {"id": f"n{i}", "label": LONG} for i in range(40)],
            [{"from": "n0", "to": f"n{1 + k % 39}", "label": LONG} for k in range(60)])
HOSTILE_FLOW = flow(HOSTILE[0], [{"id": "a", "label": HOSTILE[0], "sub": "<b>sub</b>", "group": HOSTILE[2]}, {"id": "b", "label": HOSTILE[1], "kind": "fail"}],
                    [{"from": "a", "to": "b", "label": HOSTILE[1], "kind": "fail"}])
TOO_BIG = flow("too big", [{"id": f"n{i}", "label": "x"} for i in range(41)], [])

SESSIONS = {"flowtool": [graph("2-tool-approval")], "flowsystem": [graph("5-system")], "flowdense": [graph("8-dense")], "flowwide": [WIDE], "flowhostile": [HOSTILE_FLOW, TOO_BIG]}

# Records what the page would download instead of downloading it.
CATCH = """(() => { window.__saved = []; const blobs = new Map(), make = URL.createObjectURL.bind(URL);
  URL.createObjectURL = (b) => { const u = make(b); blobs.set(u, b); return u; };
  HTMLAnchorElement.prototype.click = function () { window.__saved.push({ name: this.download, blob: blobs.get(this.href) }); }; })()"""
PNG_SIZE = "(async () => { const s = window.__saved.at(-1); const i = await createImageBitmap(s.blob); return [s.name, i.width, i.height, s.blob.type]; })()"
SVG_FACTS = """(async () => { const s = window.__saved.at(-1), text = await s.blob.text(), doc = new DOMParser().parseFromString(text, 'image/svg+xml'), all = [...doc.querySelectorAll('*')];
  const attrs = all.flatMap(e => [...e.attributes].map(a => [a.name, a.value]));
  return { name: s.name, type: s.blob.type, parses: !doc.querySelector('parsererror') && doc.documentElement.localName === 'svg',
    alone: !all.some(e => ['script', 'a', 'image', 'use', 'style', 'foreignObject', 'img', 'iframe'].includes(e.localName))
      && !attrs.some(([n, v]) => n.startsWith('on') || n.endsWith('href') || n === 'src' || n === 'class' || n.startsWith('data-') || (n === 'style' && /url\\(|@import/.test(v))),
    dimmed: attrs.some(([n, v]) => n === 'style' && /(^|;)opacity:0\\.3(;|$)/.test(v)), styled: attrs.filter(([n]) => n === 'style').length,
    width: +doc.documentElement.getAttribute('width'), height: +doc.documentElement.getAttribute('height'), text: doc.documentElement.textContent, source: text }; })()"""


def fig(sid, n=1):
    return f"document.querySelector('figure[data-diagram=\"{sid}/{n}\"]')"


def button(scope, label):
    return f"[...{scope}.querySelectorAll('button')].find(b => b.textContent === {json.dumps(label)} || b.getAttribute('aria-label') === {json.dumps(label)})"


async def at(page, expr):
    """The middle of an element, after it is brought into view."""
    return await page.js(f"(() => {{ const e = {expr}; e.scrollIntoView({{block: 'center', inline: 'center'}}); const r = e.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; }})()")


async def pointer(page, kind, x, y, **more):
    await page.send("Input.dispatchMouseEvent", type=kind, x=x, y=y, **{"button": "left", "clickCount": 1, **more})


async def click(page, x, y):
    await pointer(page, "mousePressed", x, y, buttons=1)
    await pointer(page, "mouseReleased", x, y)
    await page.settle(0.3)


async def drag(page, x, y, dx, dy):
    await pointer(page, "mousePressed", x, y, buttons=1)
    for i in range(1, 6):
        await pointer(page, "mouseMoved", x + dx * i / 5, y + dy * i / 5, buttons=1)
    await pointer(page, "mouseReleased", x + dx, y + dy)
    await page.settle(0.3)


async def wheel(page, x, y, dy, ctrl=False):
    await page.send("Input.dispatchMouseEvent", type="mouseWheel", x=x, y=y, deltaX=0, deltaY=dy, modifiers=2 if ctrl else 0)
    await page.settle(0.4)


async def escape(page):
    await page.key("Escape", "Escape", 27)


def state(scope):
    """What is lit, said and chosen in the flow inside `scope`."""
    return (f"(() => {{ const r = {scope}; return {{ dim: r.querySelectorAll('.dg-node[data-dim]').length, lit: r.querySelectorAll('.dg-node:not([data-dim])').length, "
            "dimEdges: r.querySelectorAll('g[data-edge][data-dim]').length, said: r.querySelector('.dg-said').textContent, chosen: r.querySelectorAll('.dg-node[data-chosen]').length, "
            "scale: r.querySelector('.dg-scale').textContent }; })()")


async def drawing(env, results, t, open_chat, no_sideways):
    page = env.page
    for sid, d in (("flowtool", SESSIONS["flowtool"][0]), ("flowsystem", SESSIONS["flowsystem"][0]), ("flowdense", SESSIONS["flowdense"][0])):
        await open_chat(env, t.split()[1], sid, 1)
        f = fig(sid)
        groups = len({n["group"] for n in d["nodes"] if n.get("group")})
        results[f"{t}: {sid} draws every node, arrow and group"] = await page.js(
            f"{f}.querySelectorAll('.dg-node').length === {len(d['nodes'])} && {f}.querySelectorAll('g[data-edge]').length === {len(d['edges'])} && {f}.querySelectorAll('rect.dg-group').length === {groups}")
        results[f"{t}: {sid} opens at its natural size, or at what fits but not below 75%"] = await page.js(
            f"(() => {{ const f = {f}, s = f.querySelector('svg.dg-flow'), b = f.querySelector('.dg-scroll'), natural = s.viewBox.baseVal.width, k = s.width.baseVal.value / natural; "
            "return Math.abs(k - Math.min(1, Math.max(0.75, b.clientWidth / natural))) < 0.01; })()")
        results[f"{t}: {sid} keeps its box in 600 px and the page never scrolls sideways"] = await page.js(f"{f}.querySelector('.dg-scroll').clientHeight <= 600 && {no_sideways}")
        results[f"{t}: {sid} opens with the start of the flow in view"] = await page.js(
            f"(() => {{ const b = {f}.querySelector('.dg-scroll').getBoundingClientRect(); const n = [...{f}.querySelectorAll('.dg-node .dg-shape')].map(e => e.getBoundingClientRect()).sort((p, q) => p.top - q.top || p.left - q.left)[0]; "
            "return n.left >= b.left - 1 && n.right <= b.right + 1; })()")
        await page.js(f"{f}.scrollIntoView({{block: 'start'}})")
        await page.settle(0.3)
        await page.shot(f"{sid}-{t.replace(' ', '-')}")
    await open_chat(env, t.split()[1], "flowsystem", 1)
    results[f"{t}: a node's name says its kind and group, and the drawing is described in text"] = await page.js(
        f"(() => {{ const f = {fig('flowsystem')}, s = f.querySelector('svg.dg-flow'); return [...f.querySelectorAll('.dg-node')].some(n => n.getAttribute('aria-label') === 'Chat view, step, in Web UI') "
        f"&& s.getAttribute('aria-label') === {json.dumps(GRAPHS['5-system']['title'])} && s.querySelector('desc').textContent.includes('Chat view (step, in Web UI)'); }})()")
    await open_chat(env, t.split()[1], "flowtool", 1)
    f = fig("flowtool")
    results[f"{t}: a decision has cut corners, a failing node a cross, ok a tick, a failing arrow a cross"] = await page.js(
        f"(() => {{ const f = {f}; return !!f.querySelector('.dg-n-decision path.dg-shape') && !!f.querySelector('.dg-n-fail .dg-node-mark') && !!f.querySelector('.dg-n-ok .dg-node-mark') && !!f.querySelector('g.dg-fail .dg-mark'); }})()")
    results[f"{t}: no id and no reference by id in the drawing"] = await page.js(f"!{f}.querySelector('svg [id], svg [marker-end], svg [clip-path]')")


async def choosing(env, results, t, open_chat):
    page = env.page
    await open_chat(env, t.split()[1], "flowtool", 1)
    f = fig("flowtool")
    node = lambda i: f"{f}.querySelector('[data-node=\"{i}\"] .dg-shape')"
    laid = await page.js("performance.getEntriesByName('dg-flow-layout').length")
    await click(page, *await at(page, node("timeout")))
    s = await page.js(state(f))
    results[f"{t}: a click lights a node with what is before and after it, and says it"] = s["said"] == "Expired: 5 before it, 0 after it" and s["dim"] == 4 and s["lit"] == 6 and s["chosen"] == 1 and s["dimEdges"] > 0
    await click(page, *await at(page, node("done")))
    s = await page.js(state(f))
    results[f"{t}: a second node with no path says so and is the chosen one"] = s["said"].startswith("No path between Expired and Result to the model. Result to the model: ") and s["chosen"] == 1
    await click(page, *await at(page, node("done")))
    s = await page.js(state(f))
    results[f"{t}: the same node again clears"] = s["dim"] == 0 and s["chosen"] == 0 and s["said"].startswith("Choose a node")
    await click(page, *await at(page, node("done")))
    await click(page, *await at(page, node("ask")))
    s = await page.js(state(f))
    results[f"{t}: two nodes light the shortest path between them, in the direction there is one"] = s["said"] == "Path from Model asks for a tool to Result to the model: 4 steps" and s["lit"] == 5 and s["chosen"] == 2
    await page.js(f"{f}.scrollIntoView({{block: 'start'}})")
    await page.settle(0.4)
    await page.shot(f"path-{t.replace(' ', '-')}")
    corner = await page.js(f"(() => {{ const b = {f}.querySelector('.dg-scroll'); b.scrollIntoView({{block: 'center'}}); const r = b.getBoundingClientRect(); return [r.x + 5, Math.min(r.bottom, innerHeight) / 2 + Math.max(r.y, 0) / 2]; }})()")
    await click(page, *corner)
    results[f"{t}: a click on the background clears"] = (await page.js(state(f)))["dim"] == 0
    await click(page, *await at(page, node("card")))
    await escape(page)
    results[f"{t}: Escape clears"] = (await page.js(state(f)))["dim"] == 0
    results[f"{t}: choosing does not lay the flow out again"] = laid >= 1 and await page.js("performance.getEntriesByName('dg-flow-layout').length") == laid

    # By keyboard: one Tab stop, the arrow keys, Enter.
    results[f"{t}: the drawing has one Tab stop"] = await page.js(f"[...{f}.querySelectorAll('.dg-scroll, .dg-scroll *')].filter(e => e.getAttribute('tabindex') === '0').length === 1")
    await page.js(f"{f}.querySelector('[data-node=\"ask\"]').focus()")
    await page.key("ArrowDown", "ArrowDown", 40)
    focused = "document.activeElement.getAttribute('data-node')"
    moved = await page.js(focused)
    await page.key("Enter", "Enter", 13, text="\r")
    s = await page.js(state(f))
    results[f"{t}: the down arrow goes to the next node and Enter chooses it"] = moved == "schema" and s["chosen"] == 1 and s["said"].startswith("Arguments valid?: 1 before it")
    await page.key("End", "End", 35)
    results[f"{t}: the keys move the one Tab stop with the focus"] = await page.js(f"document.activeElement.getAttribute('tabindex') === '0' && {f}.querySelectorAll('.dg-node[tabindex=\"0\"]').length === 1")
    await escape(page)
    results[f"{t}: Escape clears what was chosen by keyboard, the focus stays"] = (await page.js(state(f)))["dim"] == 0 and await page.js("!!document.activeElement.getAttribute('data-node')")


async def zooming(env, results, t, open_chat):
    page = env.page
    await open_chat(env, t.split()[1], "flowdense", 1)
    f = fig("flowdense")
    percent = f"parseInt({f}.querySelector('.dg-scale').textContent)"
    start = await page.js(percent)
    await page.js(f"{button(f, 'Zoom in')}.click()")
    await page.settle(0.3)
    up = await page.js(percent)
    await page.js(f"{button(f, 'Zoom out')}.click(); ")
    await page.settle(0.3)
    results[f"{t}: Zoom in and Zoom out change the size"] = up > start and abs(await page.js(percent) - start) <= 1
    for _ in range(12):
        await page.js(f"{button(f, 'Zoom in')}.click()")
        await page.settle(0.05)
    top = await page.js(percent)
    for _ in range(16):
        await page.js(f"{button(f, 'Zoom out')}.click()")
        await page.settle(0.05)
    results[f"{t}: the zoom stays between 25% and 300%"] = top == 300 and await page.js(percent) == 25
    await page.js(f"{button(f, 'Fit')}.click()")
    await page.settle(0.4)
    results[f"{t}: Fit shows the whole picture in the box"] = await page.js(f"(() => {{ const b = {f}.querySelector('.dg-scroll'); return b.scrollWidth <= b.clientWidth + 1 && b.scrollHeight <= b.clientHeight + 1; }})()")

    await open_chat(env, t.split()[1], "flowdense", 1)
    x, y = await at(page, f"{f}.querySelector('.dg-scroll')")
    under = f"(() => {{ const s = {f}.querySelector('svg.dg-flow'), r = s.getBoundingClientRect(), k = r.width / s.viewBox.baseVal.width; return [({x} - r.x) / k, ({y} - r.y) / k, k]; }})()"
    before = await page.js(under)
    await wheel(page, x, y, -100, ctrl=True)
    after = await page.js(under)
    results[f"{t}: Ctrl and the wheel zoom at the pointer"] = after[2] > before[2] * 1.1 and abs(after[0] - before[0]) * after[2] < 3 and abs(after[1] - before[1]) * after[2] < 3
    results[f"{t}: and the page itself is not zoomed"] = await page.js("window.visualViewport.scale === 1")
    kept = await page.js(percent)
    await wheel(page, x, y, -100)
    results[f"{t}: without Ctrl the wheel does not zoom in an answer"] = await page.js(percent) == kept

    # A drag moves the picture and chooses nothing, from the background or from a node.
    await page.js(f"(() => {{ const b = {f}.querySelector('.dg-scroll'); b.scrollLeft = 100; b.scrollTop = 100; }})()")
    x, y = await at(page, f"{f}.querySelector('.dg-scroll')")
    scroll = f"[{f}.querySelector('.dg-scroll').scrollLeft, {f}.querySelector('.dg-scroll').scrollTop]"
    was = await page.js(scroll)
    await drag(page, x, y, -60, -40)
    now = await page.js(scroll)
    results[f"{t}: dragging moves the picture"] = now[0] > was[0] + 30 and now[1] > was[1] + 15
    first = await page.js(f"(() => {{ const b = {f}.querySelector('.dg-scroll').getBoundingClientRect(); for (const n of {f}.querySelectorAll('.dg-node .dg-shape')) {{ const r = n.getBoundingClientRect(); "
                          "if (r.x > b.x + 70 && r.right < b.right - 10 && r.y > b.y + 50 && r.bottom < b.bottom - 10) return [r.x + r.width / 2, r.y + r.height / 2]; } return null; })()")
    await drag(page, first[0], first[1], -50, -30)
    results[f"{t}: a drag that starts on a node is not a click"] = (await page.js(state(f)))["chosen"] == 0


async def full(env, results, t, open_chat, no_sideways):
    page = env.page
    await open_chat(env, t.split()[1], "flowdense", 1)
    f, d = fig("flowdense"), "document.querySelector('.dg-full')"
    opener = button(f, "Full size")
    await page.js(f"{opener}.focus(); {opener}.click()")
    await page.until(f"!!{d}", "full size")
    await page.settle(0.4)
    results[f"{t}: Full size of a flow fills the page with the drawing"] = await page.js(f"(() => {{ const b = {d}.querySelector('.dg-scroll'); return b.clientHeight > innerHeight - 160 && b.clientWidth >= innerWidth - 20 && {no_sideways}; }})()")
    x, y = await page.js(f"(() => {{ const r = {d}.querySelector('.dg-scroll').getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; }})()")
    before = await page.js(f"parseInt({d}.querySelector('.dg-scale').textContent)")
    await wheel(page, x, y, -100)
    results[f"{t}: in Full size the wheel alone zooms"] = await page.js(f"parseInt({d}.querySelector('.dg-scale').textContent)") > before
    await click(page, *await at(page, f"{d}.querySelector('.dg-node .dg-shape')"))
    chosen = (await page.js(state(d)))["chosen"]
    await page.shot(f"full-lit-flow-{t.replace(' ', '-')}")
    await escape(page)
    results[f"{t}: in Full size the first Escape clears"] = chosen == 1 and await page.js(f"!!{d} && {d}.querySelectorAll('.dg-node[data-dim], .dg-node[data-chosen]').length === 0")
    await escape(page)
    await page.until(f"!{d}", "closed")
    results[f"{t}: the next Escape closes it and the focus returns"] = await page.js(f"document.activeElement === {opener}")


async def saving(env, results, t, open_chat):
    page = env.page
    for sid, n, name in (("flowtool", 1, "How-a-tool-call-is-approved"), ("flowwide", 1, "The-widest-40-nodes-a-star"), ("small", 1, "Sign-in"), ("small", 2, "Slow-request")):
        await open_chat(env, t.split()[1], sid, 1 if sid != "small" else 2)
        f, what = fig(sid, n), f"{sid}/{n}"
        await page.js(CATCH)
        flowing = sid != "small"
        if flowing:  # something chosen and zoomed: the file is the whole drawing at its natural size, nothing dimmed
            await page.js(f"{f}.querySelector('.dg-node').dispatchEvent(new MouseEvent('click', {{bubbles: true}})); {button(f, 'Zoom in')}.click()")
            await page.settle(0.3)
            natural = await page.js(f"(() => {{ const v = {f}.querySelector('svg.dg-flow').viewBox.baseVal; return [v.width, v.height]; }})()")
        else:
            natural = await page.js(f"(() => {{ const s = [...{f}.querySelectorAll('.dg-scroll svg.dg-svg')]; return [Math.max(...s.map(e => +e.getAttribute('width'))), s.reduce((a, e) => a + +e.getAttribute('height'), 0)]; }})()")
        await page.js(f"{button(f, 'Save as SVG')}.click()")
        await page.until("window.__saved.length === 1", f"the SVG of {what}")
        svg = await page.js(SVG_FACTS)
        results[f"{t}: the SVG of {what} is named by its title"] = svg["name"] == f"{name}.svg" and svg["type"] == "image/svg+xml"
        results[f"{t}: the SVG of {what} parses, stands alone and carries its styles"] = svg["parses"] and svg["alone"] and svg["styled"] > 5
        results[f"{t}: the SVG of {what} is the whole drawing at its natural size, nothing dimmed"] = svg["width"] == natural[0] and svg["height"] == natural[1] and not svg["dimmed"]
        await page.js(f"{button(f, 'Save as PNG')}.click()")
        await page.until("window.__saved.length === 2 || !!document.querySelector('.dg-failed')", f"the PNG of {what}", 30)
        png = await page.js(PNG_SIZE)
        scale = min(2, 8192 / max(natural))
        results[f"{t}: the PNG of {what} has the expected size"] = png == [f"{name}.png", int(natural[0] * scale), int(natural[1] * scale), "image/png"]
        if t.startswith("1280"):
            await keep(page, f"saved-{sid}-{n}-{t.split()[1]}", svg["source"])


async def keep(page, name, source):
    """The saved SVG and PNG into the folder of the screenshots."""
    folder = os.environ.get("KAGENT_DIAGRAM_SAVED")
    if not folder:
        return
    open(f"{folder}/{name}.svg", "w").write(source)
    data = await page.js("(async () => { const b = await window.__saved.at(-1).blob.arrayBuffer(); let s = ''; const u = new Uint8Array(b); for (let i = 0; i < u.length; i += 32768) s += String.fromCharCode(...u.subarray(i, i + 32768)); return btoa(s); })()")
    open(f"{folder}/{name}.png", "wb").write(base64.b64decode(data))


async def hostile(env, results, t, open_chat, no_sideways):
    page = env.page
    await open_chat(env, t.split()[1], "flowhostile", 2)
    f = fig("flowhostile")
    squeezed = "".join((await page.js(f"{f}.textContent")).split())
    results[f"{t}: hostile texts of a flow show as text and run nothing"] = all("".join(h.split()) in squeezed for h in HOSTILE) and await page.js("!window.__pwned && !document.querySelector('figure[data-diagram] img, figure[data-diagram] script, figure[data-diagram] b')")
    results[f"{t}: a flow past a limit could not be drawn"] = await page.js("[...document.querySelectorAll('.dg-note')].map(n => n.textContent).join() === 'diagram could not be drawn'")
    await page.js(CATCH)
    await page.js(f"{button(f, 'Save as SVG')}.click()")
    await page.until("window.__saved.length === 1", "the SVG")
    svg = await page.js(SVG_FACTS)
    results[f"{t}: and stay text in the saved SVG"] = svg["parses"] and svg["alone"] and all("".join(h.split()) in "".join(svg["text"].split()) for h in HOSTILE)
    results[f"{t}: the page never scrolls sideways (hostile flow)"] = await page.js(no_sideways)


async def flows(env, results, t, open_chat, no_sideways):
    await drawing(env, results, t, open_chat, no_sideways)
    await choosing(env, results, t, open_chat)
    await zooming(env, results, t, open_chat)
    await full(env, results, t, open_chat, no_sideways)
    await saving(env, results, t, open_chat)
    await hostile(env, results, t, open_chat, no_sideways)
