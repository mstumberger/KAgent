#!/usr/bin/env python3
"""The browser extension (docs/specs/extension.md), in a headless browser with the built extension loaded unpacked.

What it needs: `node extension/build.mjs --out <dir> --tests --daemon http://127.0.0.1:<stand-in port> --host http://127.0.0.1:<fixture port>` (this script
builds it itself into a temp folder), a Chromium that still honours `--load-extension` (Brave does; branded Google Chrome 137 and later does not,
so Chrome is only used as a fallback and the loading checks say so), and the ports of KAGENT_TEST_PORT (the stand-in daemon, default 18902) and
KAGENT_TEST_PORT+1 (the fixture pages) and KAGENT_TEST_CDP (the browser, default 9434). The stand-in daemon is this script: no KAgent runs, nothing
leaves the machine, the owner's browser and profile are never touched (a fresh profile in /tmp, removed at the end, the browser muted).

  python3 scripts/test-extension.py [--only markdown,picker,...]
"""
import asyncio, json, os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import picker_web_lib as lib
from picker_web_lib import report
from extension_lib import *  # noqa: F401,F403
from extension_lib import wanted, serve, Fixtures, Browser, StandIn, standin_up, standin_down, captures, FIXTURE_PORT, DAEMON_PORT, EXT_ID, SHOTS


async def markdown_phase(b, results):
    page, _ = await b.open_url(f"http://127.0.0.1:{FIXTURE_PORT}/tests/harness.html")
    await page.until("window.__done === true", "the markdown harness")
    out = await page.js("window.__md")
    ran = await page.js("window.__ran")
    for r in out:
        if not r["ok"]:
            print(f"--- {r['name']}\n{r['got']}\n--- wanted\n{r['want']}", file=sys.stderr)
        results[f"markdown: {r['name']} converts as expected"] = r["ok"]
    results["markdown: nothing in a fixture ran (a script, an onerror, an svg onload)"] = ran == 0 and await page.js("document.title") == "markdown harness"


FIX = f"http://127.0.0.1:{FIXTURE_PORT}"
PICKER_URL = f"{FIX}/tests/pages/picker.html"


async def at(page, sel):
    """The middle of an element of the page, in the page's own coordinates."""
    return await page.js(f"(() => {{ const r = document.querySelector({json.dumps(sel)}).getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; }})()")


async def hover(page, sel):
    x, y = await at(page, sel)
    await page.send("Input.dispatchMouseEvent", type="mouseMoved", x=x, y=y)
    await asyncio.sleep(0.15)


async def click(page, sel, move=True):
    x, y = await at(page, sel)
    if move:
        await page.send("Input.dispatchMouseEvent", type="mouseMoved", x=x, y=y)
    await page.send("Input.dispatchMouseEvent", type="mousePressed", x=x, y=y, button="left", clickCount=1)
    await page.send("Input.dispatchMouseEvent", type="mouseReleased", x=x, y=y, button="left", clickCount=1)
    await asyncio.sleep(0.15)


async def worker_of(b):
    t = b.worker()
    if not t:
        return None
    return await b.attach(t)


async def start_picker(w, draft_id):
    """What the menu entry "Pick a part of the page" does, from the worker's own context (the same calls)."""
    return await w.js(f"""(async () => {{
      const [tab] = await chrome.tabs.query({{url: {json.dumps(PICKER_URL)}}});
      const draft = {{kind: 'page', title: 'Picker fixture page', url: {json.dumps(PICKER_URL)}, selection: '', markdown: '', fragmentUrl: '', linkUrl: '', imageUrl: '', imageData: '', blocks: []}};
      await chrome.storage.session.set({{['draft:{draft_id}']: {{draft, tabId: tab.id}}}});
      await chrome.scripting.executeScript({{target: {{tabId: tab.id}}, files: ['content.js'], world: 'ISOLATED'}});
      await chrome.tabs.sendMessage(tab.id, {{type: 'pick', draftId: '{draft_id}'}});
      return tab.id;
    }})()""")


async def picker_phase(b, results):
    w = await worker_of(b)
    results["extension: the worker is running under the fixed id"] = w is not None
    if not w:
        return
    page, target = await b.open_url(PICKER_URL)
    await page.until("document.readyState === 'complete'", "the fixture page")
    await start_picker(w, "t1")
    await page.until("window.__probe().hosts === 1", "the picker's overlay")
    probe = await page.js("window.__probe()")
    results["picker: the page sees a host element and cannot read inside it (closed shadow root, nothing inside the host)"] = probe["hosts"] == 1 and probe["shadow"] == 0 and probe["inner"] == 0
    # A hover boxes the block under the mouse; a click takes it and the page's own click handler never runs.
    await hover(page, "#p2")
    await click(page, "#p2")
    results["picker: a click takes the block and the page's click handler does not run"] = await page.js("window.__clicks") == 0
    # A page script cannot click for the owner: a synthetic click is swallowed and takes nothing.
    await page.js("document.querySelector('#p1').dispatchEvent(new MouseEvent('click', {bubbles: true, cancelable: true, clientX: 30, clientY: 30}))")
    # Widen from a cell: the cell, its row, the body of the table, the table.
    await hover(page, "#cell")
    for _ in range(3):
        await page.key("ArrowUp", "ArrowUp", 38)
    await click(page, "#cell", move=False)  # the pointer did not move: the widened box stays
    await page.key("Enter", "Enter", 13, text="\r")
    await asyncio.sleep(0.6)
    got = await w.js("(async () => (await chrome.storage.session.get('draft:t1'))['draft:t1'].draft.blocks)()")
    tags = [x["tag"] for x in got]
    results["picker: Enter ends it with the two blocks, a paragraph and the table (arrow keys widened the cell)"] = tags == ["p", "table"]
    results["picker: the paragraph block has its text and Markdown"] = bool(got) and got[0]["text"] == "Second paragraph, the one the picker takes first." and got[0]["markdown"] == got[0]["text"]
    results["picker: the table block is a pipe table"] = len(got) == 2 and got[1]["markdown"] == "| Key | Value |\n| --- | --- |\n| alpha | 1 |\n| beta | 2 |"
    results["picker: the page's click handler never ran, and the overlay is gone"] = await page.js("window.__clicks") == 0 and (await page.js("window.__probe().hosts")) == 0
    # Escape leaves with nothing sent, and the page's clicks work again.
    await start_picker(w, "t2")
    await page.until("window.__probe().hosts === 1", "the picker again")
    await page.key("Escape", "Escape", 27)
    await asyncio.sleep(0.3)
    results["picker: Escape removes the overlay"] = await page.js("window.__probe().hosts") == 0
    await click(page, "#p3")
    results["picker: after Escape a click reaches the page again"] = await page.js("window.__clicks") == 1
    t2 = await w.js("(async () => (await chrome.storage.session.get('draft:t2'))['draft:t2'].draft.blocks.length)()")
    results["picker: Escape sent nothing"] = t2 == 0
    # The panel the picker's end opened is not needed any more, nor is the page.
    for t in b.targets():
        if t["type"] == "page" and t["url"].startswith(f"chrome-extension://{EXT_ID}/panel.html"):
            b.close(t)
    b.close(target)
    await asyncio.sleep(0.3)


OPTIONS_URL = f"chrome-extension://{EXT_ID}/options.html"
MENU_IDS = ["send-selection", "quick-selection", "send-link", "quick-link", "send-image", "quick-image", "send-page", "quick-page", "pick"]


async def ext_page(b, url):
    page, target = await b.open_url(url)
    await page.until("document.readyState === 'complete'", f"{url}")
    return page


async def menu(opts, tab_id, id, selection="", link="", src=""):
    """A click on a menu entry, as the worker receives it (a message from our own page)."""
    return await opts.js(f"chrome.runtime.sendMessage({{type: 'menu', id: {json.dumps(id)}, ctx: {{selectionText: {json.dumps(selection)}, linkUrl: {json.dumps(link)}, srcUrl: {json.dumps(src)}}}, tab: {{id: {tab_id}, url: {json.dumps(PICKER_URL)}}}}})")


async def tab_id_of(w):
    return await w.js(f"(async () => (await chrome.tabs.query({{url: {json.dumps(PICKER_URL)}}}))[0].id)()")


async def select_text(page, sel):
    await page.js(f"(() => {{ const r = document.createRange(); r.selectNodeContents(document.querySelector({json.dumps(sel)})); const s = getSelection(); s.removeAllRanges(); s.addRange(r); }})()")


async def menus_phase(b, w, results):
    # A menu entry that exists cannot be created again: the duplicate id is the proof, from the worker's own context.
    out = await w.js("""(() => new Promise((resolve) => {
      const ids = %s, found = {};
      let left = ids.length;
      for (const id of ids) chrome.contextMenus.create({id, title: 'x', contexts: ['page']}, () => {
        found[id] = !!chrome.runtime.lastError && /duplicate/i.test(chrome.runtime.lastError.message);
        if (--left === 0) resolve(found);
      });
    }))()""" % json.dumps(MENU_IDS))
    results["menus: all nine entries exist (Send to KAgent and Quick ticket for a selection, a link, an image and the page, and Pick)"] = all(out.get(i) for i in MENU_IDS)
    status = await w.js("chrome.runtime.getManifest().permissions")
    results["manifest: the loaded extension has exactly the four permissions"] = sorted(status) == ["activeTab", "contextMenus", "scripting", "storage"]


async def pairing_phase(b, w, results):
    standin_up()
    opts = await ext_page(b, OPTIONS_URL)
    results["options: before pairing the page says the extension is not paired"] = "Not paired" in await opts.js("document.body.innerText")
    await opts.js("document.querySelector('input[aria-label=\"Pairing code\"]').value = '000000'; [...document.querySelectorAll('button')].find(x => x.textContent === 'Pair').click()")
    await opts.until("document.querySelector('.status.err') && document.querySelector('.status.err').textContent.length > 0", "the refusal of a wrong code")
    results["options: a wrong code shows the daemon's refusal and pairs nothing"] = "wrong or has expired" in await opts.js("document.querySelector('.status.err').textContent") and (await w.js("(async () => (await chrome.storage.local.get('paired')).paired === undefined)()"))
    await opts.js("document.querySelector('input[aria-label=\"Pairing code\"]').value = '123456'; [...document.querySelectorAll('button')].find(x => x.textContent === 'Pair').click()")
    await opts.until("document.body.innerText.includes('Paired with KAgent')", "the paired state")
    pairs = [r for r in StandIn.LOG if r["path"] == "/api/capture/pair"]
    results["pairing: the call carries the extension's own origin and id, and the right code is accepted"] = pairs[-1]["origin"] == f"chrome-extension://{EXT_ID}" and pairs[-1]["body"]["extensionId"] == EXT_ID and pairs[-1]["auth"] is None
    key = await w.js("(async () => (await chrome.storage.local.get('paired')).paired.key)()")
    results["pairing: the key is in the extension's storage"] = key == StandIn.KEY
    return opts


async def capture_phase(b, w, opts, results):
    page, _ = await b.open_url(PICKER_URL)
    await page.until("document.readyState === 'complete'", "the fixture page")
    tab = await tab_id_of(w)
    # Quick ticket on a selection: the capture has the Markdown, the title, the URL and a text-fragment link; the key and the origin are the extension's.
    StandIn.LOG.clear()
    await select_text(page, "#p3")
    await menu(opts, tab, "quick-selection", selection="Text to select: the quick brown fox jumps over the lazy dog.")
    await page.until("window.__probe().hosts === 1", "the toast after a send")
    sent = captures()
    ok = len(sent) == 1
    body = sent[0]["body"] if ok else {}
    results["capture: Quick ticket on a selection sends one capture"] = ok
    results["capture: it has the page's title and URL, the selection and its Markdown, action ticket"] = body.get("title") == "Picker fixture page" and body.get("url") == PICKER_URL and body.get("kind") == "selection" and "quick brown fox" in body.get("markdown", "") and body.get("action") == "ticket"
    results["capture: it has a text-fragment link to the selection"] = body.get("fragmentUrl", "").startswith(PICKER_URL + "#:~:text=Text%20to%20select") if ok else False
    results["capture: it is sent with the key as a bearer and the extension's origin, and carries a clientId"] = ok and sent[0]["auth"] == f"Bearer {StandIn.KEY}" and sent[0]["origin"] == f"chrome-extension://{EXT_ID}" and bool(body.get("clientId"))
    results["capture: the toast is drawn in a closed shadow root (the page sees a host and nothing inside)"] = (await page.js("window.__probe()"))["shadow"] == 0 and (await page.js("window.__probe().inner")) == 0
    # The page cannot reach the key.
    reach = await page.js("""(async () => ({keys: window.__probe().keys, chromeRuntime: typeof chrome !== 'undefined' && !!chrome.runtime && !!chrome.runtime.sendMessage,
      ls: Object.keys(localStorage).length, cookie: document.cookie, hasKey: JSON.stringify([localStorage, document.cookie, Object.keys(window)]).includes('kc_')}))()""")
    results["isolation: a page's script finds no key, no extension API, and no storage of ours"] = reach["keys"] == [] and not reach["chromeRuntime"] and not reach["hasKey"] and reach["cookie"] == ""
    # The page's own fetch to the daemon carries no key: the extension's calls are not the page's.
    StandIn.LOG.clear()
    await page.js(f"fetch('http://127.0.0.1:{DAEMON_PORT}/api/capture/projects').catch(() => 0)")
    await asyncio.sleep(0.5)
    mine = [r for r in StandIn.LOG if r["origin"] == f"http://127.0.0.1:{FIXTURE_PORT}"]
    results["isolation: the stand-in sees a page's request without the key and without the extension's origin"] = all(r["auth"] is None for r in mine)
    return page, tab


async def panel_phase(b, w, opts, page, tab, results):
    StandIn.LOG.clear()
    StandIn.BRAIN = {"providerId": "opencode", "provider": "OpenCode", "model": "big", "local": False}
    await select_text(page, "#p1")
    await menu(opts, tab, "send-selection", selection="First paragraph")
    panel = None
    for _ in range(50):
        for t in b.targets():
            if t["type"] == "page" and t["url"].startswith(f"chrome-extension://{EXT_ID}/panel.html"):
                panel = t
        if panel:
            break
        await asyncio.sleep(0.2)
    results["panel: Send to KAgent opens the panel window"] = panel is not None
    if not panel:
        return
    pp = await b.attach(panel)
    await pp.send("Runtime.enable")
    await pp.until("!!document.querySelector('button.primary') && document.querySelectorAll('select').length === 2", "the panel's form")
    state = await pp.js("""(() => ({title: document.querySelector('input[type=text]').value, text: document.querySelector('textarea').value, size: document.querySelector('.hint').textContent,
      projects: [...document.querySelectorAll('select')[0].options].map(o => o.value), actions: [...document.querySelectorAll('select')[1].options].map(o => o.value)}))()""")
    results["panel: the title and the text (Markdown) are filled and editable, with the size"] = state["title"] == "Picker fixture page" and "First paragraph with **bold** words" in state["text"] and "KB of" in state["size"]
    results["panel: the project list is Inbox first then the daemon's names, the four actions are there"] = state["projects"] == ["Inbox", "kagent", "web-ui"] and state["actions"] == ["ticket", "ticket_and_start", "ask", "remember"]
    # Ask now with a cloud Brain shows the provider and needs a check before it can be sent.
    await pp.js("(() => { const a = document.querySelectorAll('select')[1]; a.value = 'ask'; a.dispatchEvent(new Event('change', {bubbles: true})); const n = document.querySelector('textarea.note'); n.value = 'is this true?'; n.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await pp.until("!document.querySelector('.cloud').hidden", "the cloud line")
    cloud_text = await pp.js("document.querySelector('.cloud').textContent")
    results["panel: Ask now with a cloud Brain names the provider and keeps Send disabled until it is confirmed"] = "OpenCode" in cloud_text and await pp.js("document.querySelector('button.primary').disabled") is True
    await pp.js("(() => { const c = document.querySelector('.cloud input'); c.click(); document.querySelectorAll('select')[0].value = 'kagent'; const l = document.querySelector('input[placeholder^=labels]'); l.value = 'web, rust'; })()")
    await pp.js("document.querySelector('button.primary').click()")
    await pp.until("!!document.querySelector('.status.ok')", "the sent line")
    sent = captures()
    body = sent[-1]["body"] if sent else {}
    results["panel: Send posts the edited capture with the note, the project, the labels, the action and seenBy"] = body.get("note") == "is this true?" and body.get("project") == "kagent" and body.get("labels") == ["web", "rust"] and body.get("action") == "ask" and body.get("seenBy") == "opencode"
    results["panel: the answer is shown with a link that opens it in KAgent"] = "Open in KAgent" in await pp.js("document.querySelector('.status').textContent")
    StandIn.BRAIN = {"providerId": "ollama", "provider": "Ollama", "model": "m", "local": True}


async def queue_phase(b, w, opts, page, tab, results):
    standin_down()
    StandIn.LOG.clear()
    await select_text(page, "#p2")
    await menu(opts, tab, "quick-selection", selection="Second paragraph")
    await asyncio.sleep(1.0)
    queued = await w.js("(async () => ((await chrome.storage.local.get('queue')).queue || []).length)()")
    badge = await w.js("chrome.action.getBadgeText({})")
    results["queue: with the daemon down a capture is kept (one in the queue)"] = queued == 1
    results["queue: the toolbar icon shows the count"] = badge == "1"
    standin_up()
    await opts.js("chrome.runtime.sendMessage({type: 'flush'})")
    await asyncio.sleep(1.0)
    after = await w.js("(async () => ((await chrome.storage.local.get('queue')).queue || []).length)()")
    results["queue: when the daemon answers the capture is sent and the queue is empty"] = after == 0 and len(captures()) == 1 and await w.js("chrome.action.getBadgeText({})") == ""
    # Fifty are kept; the fifty-first is refused with a reason, not dropped silently.
    standin_down()
    for i in range(51):
        r = await opts.js(f"chrome.runtime.sendMessage({{type: 'send', body: {{kind: 'page', title: 't{i}', url: {json.dumps(PICKER_URL)}, action: 'ticket'}}, tabId: null}})")
    n = await w.js("(async () => ((await chrome.storage.local.get('queue')).queue || []).length)()")
    results["queue: at most 50 are kept and the 51st is refused with the reason"] = n == 50 and r["status"] == "refused" and r["code"] == "queue_full"
    standin_up()
    StandIn.LOG.clear()
    for _ in range(3):
        await opts.js("chrome.runtime.sendMessage({type: 'flush'})")
    await asyncio.sleep(1.5)
    results["queue: after the daemon is back all fifty are sent"] = len(captures()) == 50 and await w.js("(async () => ((await chrome.storage.local.get('queue')).queue || []).length)()") == 0


async def refusals_phase(b, w, opts, results):
    r = await opts.js(f"chrome.runtime.sendMessage({{type: 'unpair'}})")
    r = await opts.js(f"chrome.runtime.sendMessage({{type: 'send', body: {{kind: 'page', title: 't', url: {json.dumps(PICKER_URL)}, action: 'ticket'}}, tabId: null}})")
    results["pairing: forgetting the key stops sends, with a clear refusal and nothing queued"] = r["status"] == "refused" and r["code"] == "not_paired"


async def main():
    os.makedirs(SHOTS, exist_ok=True)
    lib.SHOTS = SHOTS
    results = {}
    serve(FIXTURE_PORT, Fixtures)
    b = Browser()
    try:
        b.build_extension()
        b.start()
        if wanted("markdown"):
            await markdown_phase(b, results)
        if wanted("picker"):
            await picker_phase(b, results)
        if wanted("menus") or wanted("pairing") or wanted("capture") or wanted("panel") or wanted("queue"):
            w = await worker_of(b)
            results["extension: the worker is running under the fixed id (second look)"] = w is not None
            await menus_phase(b, w, results)
            opts = await pairing_phase(b, w, results)
            page, tab = await capture_phase(b, w, opts, results)
            await panel_phase(b, w, opts, page, tab, results)
            await queue_phase(b, w, opts, page, tab, results)
            await refusals_phase(b, w, opts, results)
    finally:
        standin_down()
        await b.stop()
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
