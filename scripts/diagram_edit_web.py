"""Edit a diagram from an answer (docs/specs/diagrams.md section 13). scripts/test-diagram-web.py imports this: `run` is the checks without a browser
(scripts/diagram_edit_unit.mjs), `edit` the page against the mock: the route of the daemon is stood in for (its own checks are the daemon's
tests), it records what the page sends and answers with the message the daemon would store."""
import json, subprocess
import picker_web_lib as lib
from diagram_flow_page_web import at, button, click, fig, flow

CHAIN = dict(flow("Audio chain", [{"id": "a", "label": "Input", "kind": "start"}, {"id": "b", "label": "Filter"}, {"id": "c", "label": "Output", "kind": "ok"}],
                  [{"from": "a", "to": "b"}, {"from": "b", "to": "c"}], "from_source"), source=[{"file": "src/chain.rs", "symbol": "build"}, {"workflow": "ship"}])
SESSIONS = {"editflow": [CHAIN]}
REMOVED, ADDED = 'removed wire "Filter" -> "Output"', 'added wire "Input" -> "Output"'
SENT = []
# The next sends are refused with this sentence.
REFUSE = []
REFUSAL = "not sent: no chat model selected - pick one in Settings -> Models -> Model settings"


def run(results, root):
    said = subprocess.run(["node", f"{root}/scripts/diagram_edit_unit.mjs"], capture_output=True, text=True, timeout=300)
    checks = 0
    for line in said.stdout.splitlines():
        if line.startswith(("PASS ", "FAIL ")):
            checks += 1
            results[line[5:]] = line.startswith("PASS ")
            if line.startswith("FAIL "):
                print(line)
    results["edit unit: the checks ran to the end"] = said.returncode == 0 and checks > 15
    if said.returncode:
        print(said.stderr[-3000:])


def messages(sid):
    """The conversation that made the diagrams of `sid`: the tool's result, then the answer."""
    call = {"id": "d1", "name": "diagram_show", "input": {}}
    return [{"role": "user", "content": "draw it"}, {"role": "assistant", "content": "", "toolCalls": [call]},
            {"role": "tool", "toolCallId": "d1", "toolName": "diagram_show", "content": f'::diagram{{id="{sid}/1"}}\nPut this line on its own line in your answer.'},
            {"role": "assistant", "content": f'Here:\n\n::diagram{{id="{sid}/1"}}'}]


def route(method, path, body):
    """The daemon's edit route, stood in for: the message is kept with the conversation, as the daemon would."""
    if method != "POST" or not path.startswith("/api/sessions/editflow/diagrams/"):
        return None
    SENT.append((path, body))
    if REFUSE:
        return (409, {"error": {"code": "refused", "message": REFUSE.pop()}})
    d = body["diagram"]
    message = {"role": "user", "content": "the daemon's text", "diagramEdit": {"of": "editflow/1", "changes": [{"text": REMOVED}, {"text": ADDED}],
               "diagram": dict(d, version=1)}}
    lib.CFG["messages"]["editflow"].append(message)
    return (200, {"status": "started", "turnId": "t1"})


def nodes_of():
    return "[...document.querySelectorAll('.dg-edit .react-flow__node')]"


def node(label):
    return f"{nodes_of()}.find(n => n.getAttribute('aria-label').startsWith({json.dumps(label + ',')}))"


def tool(name):
    return f"document.querySelector('.dg-edit [data-tool=\"{name}\"]')"


def edit_button(name):
    return f"document.querySelector('.dg-edit [data-edit=\"{name}\"]')"


async def press(page, expr):
    await page.js(f"{expr}.click()")
    await page.settle(0.4)


async def type_in(page, expr, text):
    """`text` in the field `expr` in place of what it holds, then Enter (a React field hears the native setter's input event)."""
    await page.js(f"(() => {{ const e = {expr}; e.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(e, {json.dumps(text)}); e.dispatchEvent(new Event('input', {{bubbles: true}})); }})()")
    await page.settle(0.2)
    await page.key("Enter", "Enter", 13, text="\r")
    await page.settle(0.4)


async def open_editor(env, theme, cfg):
    page = env.page
    await env.open(theme, path="chat/editflow", ready="figure[data-diagram]", **json.loads(json.dumps(cfg)))
    await page.until(f"!!{fig('editflow')}.querySelector('[data-edit=open]')", "the Edit button")


async def edit(env, results, theme, t, cfg, no_sideways):
    page = env.page
    SENT.clear()
    lib.ROUTES.append(route)
    try:
        await open_editor(env, theme, cfg)
        f = fig("editflow")
        results[f"{t}: a diagram says what it was drawn from"] = await page.js(f"{f}.querySelector('.dg-from').textContent === 'from: src/chain.rs (build), workflow ship'")
        results[f"{t}: Edit stands beside Full size, and the canvas is not loaded before it"] = await page.js(
            f"[...{f}.querySelectorAll('.dg-actions button')].map(b => b.textContent).slice(0, 2).join('|') === 'Edit|Full size' && !performance.getEntriesByType('resource').some(r => r.name.includes('EditDiagram'))")
        await press(page, f"{f}.querySelector('[data-edit=open]')")
        await page.until(f"{nodes_of()}.length === 3", "the editor")
        await page.settle(0.6)
        await press(page, edit_button("done"))
        results[f"{t}: Done without a change says so and asks nothing"] = await page.js("document.querySelector('.dg-edit .fl-note').textContent === 'Nothing changed.' && !document.querySelector('.dg-confirm')")
        # A box moved by the keyboard is not a change.
        await page.js(f"{node('Filter')}.focus()")
        await page.key("Enter", "Enter", 13, text="\r")
        await page.key("ArrowRight", "ArrowRight", 39)
        await page.settle(0.4)
        await press(page, edit_button("done"))
        results[f"{t}: moving a box is not a change, and nothing is sent"] = await page.js("document.querySelector('.dg-edit .fl-note').textContent === 'Nothing changed.'") and not SENT
        # The wire Filter -> Output goes: the second edge.
        edge = "document.querySelectorAll('.dg-edit .react-flow__edge')[1]"
        await page.js(f"{edge}.focus()")
        await page.key("Enter", "Enter", 13, text="\r")
        await page.settle(0.3)
        await press(page, tool("delete"))
        results[f"{t}: a selected wire is deleted"] = await page.js("document.querySelectorAll('.dg-edit .react-flow__edge').length === 1")
        # A wire Input -> Output by the keyboard's list.
        await page.js(f"{node('Input')}.focus()")
        await page.key("Enter", "Enter", 13, text="\r")
        await page.settle(0.3)
        await press(page, tool("wire"))
        await press(page, "document.querySelector('.dg-edit [data-target=c]')")
        results[f"{t}: a wire is added"] = await page.js("document.querySelectorAll('.dg-edit .react-flow__edge').length === 2")
        await press(page, edit_button("done"))
        said = await page.js("[...document.querySelectorAll('.dg-confirm .dg-changes > li')].map(li => li.textContent)")
        results[f"{t}: Done lists the removed and the added wire, and nothing of the move"] = said == [REMOVED, ADDED]
        await page.shot(f"edit-confirm-{t.replace(' ', '-')}")
        results[f"{t}: nothing is sent before it is confirmed"] = not SENT
        await press(page, edit_button("keep"))
        results[f"{t}: Keep editing goes back with the changes"] = await page.js("!document.querySelector('.dg-confirm') && document.querySelectorAll('.dg-edit .react-flow__edge').length === 2")
        await page.shot(f"edit-canvas-{t.replace(' ', '-')}")
        # Undo and redo are the canvas's own.
        await press(page, tool("undo"))
        results[f"{t}: Undo takes the last wire back"] = await page.js("document.querySelectorAll('.dg-edit .react-flow__edge').length === 1")
        await press(page, tool("redo"))
        # A box from the palette, then renamed in the panel: one refused name, one taken.
        await press(page, "document.querySelector('.dg-edit [data-add=node]')")
        await page.js(f"{node('New box')}.focus()")
        await page.key("Enter", "Enter", 13, text="\r")
        await page.settle(0.4)
        label = "document.querySelector('.dg-panel input[name=label]')"
        await type_in(page, label, "x" * 61)
        results[f"{t}: a name the schema refuses is not taken, with the reason"] = await page.js("document.querySelector('.dg-panel .dg-refused').textContent === 'Label: 61 characters, at most 60.'") and await page.js(f"!!{node('New box')}")
        await type_in(page, label, "Meter")
        # The trigger opens on a key (a scripted click has no pointer).
        await page.js("document.querySelector('.dg-panel .dd-trigger').focus()")
        await page.key("Enter", "Enter", 13, text="\r")
        await page.settle(0.4)
        await press(page, "document.querySelector('.dg-panel [role=option][data-value=decision]')")
        results[f"{t}: a kind is picked from the themed list, which then closes"] = await page.js("document.querySelector('.dg-panel .dd-trigger').value === 'decision' && !document.querySelector('.dg-panel [role=listbox]')")
        await press(page, edit_button("done"))
        said = await page.js("[...document.querySelectorAll('.dg-confirm .dg-changes > li')].map(li => li.textContent)")
        results[f"{t}: a box added and named is listed"] = said == ['added node "Meter" (kind decision)', REMOVED, ADDED]
        await press(page, edit_button("keep"))
        await press(page, tool("undo"))
        await press(page, tool("undo"))
        await press(page, tool("undo"))
        await press(page, edit_button("done"))
        REFUSE.append(REFUSAL)
        await press(page, edit_button("send"))
        results[f"{t}: a refused Done keeps the editor open with the changes and says why next to Done"] = await page.js(
            f"!document.querySelector('.dg-confirm') && document.querySelector('.dg-head [role=alert]').textContent === {json.dumps(REFUSAL)} && document.querySelectorAll('.dg-edit .react-flow__edge').length === 2") and len(SENT) == 1
        await page.shot(f"edit-refused-{t.replace(' ', '-')}")
        SENT.clear()
        await press(page, edit_button("done"))
        # Two clicks in one go: the button is off after the first.
        off = await page.js(f"(async () => {{ const b = {edit_button('send')}; b.click(); await Promise.resolve(); const off = b.disabled; b.click(); return off; }})()")
        await page.until("!document.querySelector('.dg-edit')", "the editor closed")
        await page.settle(0.4)
        results[f"{t}: while it is sent the button is off, and a second click sends nothing"] = off and len(SENT) == 1
        path, body = SENT[0] if SENT else ("", {})
        d = body.get("diagram", {})
        results[f"{t}: one request goes, with the edited diagram and nothing else"] = (
            len(SENT) == 1 and path == "/api/sessions/editflow/diagrams/editflow.1/edit" and list(body) == ["diagram"]
            and sorted(d) == ["edges", "evidence", "nodes", "source", "title", "type"]
            and [(e["from"], e["to"]) for e in d["edges"]] == [("a", "b"), ("a", "c")])
        # The daemon's message arrives as any other does.
        await page.js(f"window.__emit({json.dumps({'type': 'messageAppended', 'sessionId': 'editflow', 'message': lib.CFG['messages']['editflow'][-1]})})")
        await page.until("!!document.querySelector('.bubble.dg-edited figure[data-diagram], .bubble.dg-edited figure.dg')", "the owner's message")
        shown = ("(() => { const b = document.querySelector('.bubble.dg-edited'); return b.querySelector('.via').textContent === 'edited by you' && "
                 "[...b.querySelectorAll('.dg-changes > li')].length === 2 && !!b.querySelector('figure.dg svg') && !b.querySelector('[data-edit=open]') && !b.innerText.includes(\"daemon's text\"); })()")
        results[f"{t}: the message shows the edited drawing and the changes, not the text for the model"] = await page.js(shown)
        results[f"{t}: the old diagram stays as it was"] = await page.js(f"{fig('editflow')}.querySelectorAll('.dg-flow path.dg-line').length === 2")
        results[f"{t}: the page never scrolls sideways (edited)"] = await page.js(no_sideways)
        await page.js("document.querySelector('.bubble.dg-edited').scrollIntoView({block: 'start'})")
        await page.settle(0.4)
        await page.shot(f"edit-message-{t.replace(' ', '-')}")
        # A reload: the conversation as the daemon holds it now.
        after = dict(cfg, messages=dict(cfg["messages"], editflow=lib.CFG["messages"]["editflow"]))
        await env.open(theme, path="chat/editflow", ready="figure[data-diagram]", **json.loads(json.dumps(after)))
        await page.until("!!document.querySelector('.bubble.dg-edited figure.dg svg')", "the message after a reload")
        results[f"{t}: after a reload the message reads the same"] = await page.js(shown)
        # A sequence of the same conversation list has no Edit; a narrow window has none at all.
        made = [{"role": "tool", "toolCallId": f"s{n}", "toolName": "diagram_show", "content": f'::diagram{{id="small/{n}"}}'} for n in (1, 2)]
        asked, answered = cfg["messages"]["small"]
        small = dict(cfg, messages=dict(cfg["messages"], small=[asked, *made, answered]))
        await env.open(theme, path="chat/small", ready="figure[data-diagram]", **json.loads(json.dumps(small)))
        await page.until("document.querySelectorAll('figure[data-diagram]').length === 2", "the sequence")
        results[f"{t}: a sequence and a waterfall have no Edit, also when this conversation made them"] = await page.js("!document.querySelector('[data-edit=open]')")
        # No model to answer: the editor says so at once and still edits.
        none = json.loads(json.dumps(dict(cfg, default="", valid=False)))
        await env.open(theme, path="chat/editflow", ready="figure[data-diagram]", **none)
        await press(page, f"{fig('editflow')}.querySelector('[data-edit=open]')")
        await page.until(f"{nodes_of()}.length === 3", "the editor")
        results[f"{t}: without a chat model the editor says so before any change"] = await page.js("document.querySelector('.dg-head-note').textContent.startsWith('No chat model is selected') && !document.querySelector('.dg-edit [data-edit=done]').disabled")
        await press(page, edit_button("cancel"))
        await env.size(700, 500)
        await env.open(theme, path="chat/editflow", ready="figure[data-diagram]", **json.loads(json.dumps(cfg)))
        await page.settle(0.5)
        results[f"{t}: below 761 px Edit is not offered"] = await page.js("!document.querySelector('[data-edit=open]')")
        await env.size(1280, 800)
    finally:
        lib.ROUTES.remove(route)
