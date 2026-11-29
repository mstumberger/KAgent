#!/usr/bin/env python3
"""The browser extension (docs/specs/extension.md), in a headless browser with the built extension loaded unpacked.

What it needs: `node extension/build.mjs --out <dir> --tests --daemon http://127.0.0.1:<stand-in port> --host http://127.0.0.1:<fixture port>` (this script
builds it itself into a temp folder), a Chromium that still honours `--load-extension` (Brave does; branded Google Chrome 137 and later does not,
so Chrome is only used as a fallback and the loading checks say so), and the ports of KAGENT_TEST_PORT (the stand-in daemon, default 18902) and
KAGENT_TEST_PORT+1 (the fixture pages) and KAGENT_TEST_CDP (the browser, default 9434). The stand-in daemon is this script: no KAgent runs, nothing
leaves the machine, the owner's browser and profile are never touched (a fresh profile in /tmp, removed at the end, the browser muted).

  python3 scripts/test-extension.py [--only markdown,picker,...]
"""
import asyncio, base64, json, os, shutil, signal, subprocess, sys, tempfile, threading, time, urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import websockets

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import picker_web_lib as lib
from picker_web_lib import Page, report

ROOT = os.getcwd()
BASE = int(os.environ.get("KAGENT_TEST_PORT", "18902"))
DAEMON_PORT, FIXTURE_PORT, CDP = BASE, BASE + 1, int(os.environ.get("KAGENT_TEST_CDP", "9434"))
EXT_ID = "fgpnachakbdlgiicefchelmchkodhplg"
SHOTS = "/tmp/kagent-v003-extension-shots"
ONLY = set(sys.argv[sys.argv.index("--only") + 1].split(",")) if "--only" in sys.argv else None
FIXTURES = os.path.join(ROOT, "extension")


def wanted(phase):
    return ONLY is None or phase in ONLY


class Quiet(ThreadingHTTPServer):
    def handle_error(self, request, client_address):
        pass


class Fixtures(BaseHTTPRequestHandler):
    """The pages the extension is used on: extension/tests/pages/*.html and the test files, on http://127.0.0.1:<port>."""

    def log_message(self, *a):
        pass

    def do_GET(self):
        path = self.path.split("?")[0]
        full = os.path.normpath(os.path.join(FIXTURES, path.lstrip("/")))
        if not full.startswith(FIXTURES) or not os.path.isfile(full):
            self.send_response(404)
            self.end_headers()
            return
        ctype = {"html": "text/html", "js": "text/javascript", "md": "text/plain", "css": "text/css"}.get(full.rsplit(".", 1)[-1], "application/octet-stream")
        data = open(full, "rb").read()
        self.send_response(200)
        self.send_header("Content-Type", ctype + "; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def serve(port, handler):
    server = Quiet(("127.0.0.1", port), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def browser_exe():
    for name in ("brave-browser", "chromium", "chromium-browser", "google-chrome"):
        path = shutil.which(name)
        if path:
            return name, path
    raise SystemExit("no Chromium based browser found")


class Browser:
    def __init__(self):
        self.name, self.exe = browser_exe()
        self.profile = tempfile.mkdtemp(prefix="kagent-ext-prof-")
        self.build = tempfile.mkdtemp(prefix="kagent-ext-build-")
        self.proc, self.pages = None, []

    def build_extension(self):
        r = subprocess.run(["node", f"{ROOT}/extension/build.mjs", "--out", self.build, "--tests", "--daemon", f"http://127.0.0.1:{DAEMON_PORT}", "--host", f"http://127.0.0.1:{FIXTURE_PORT}"], capture_output=True, text=True)
        if r.returncode != 0:
            raise SystemExit(f"build failed:\n{r.stdout}\n{r.stderr}")

    def start(self):
        self.proc = subprocess.Popen([self.exe, "--headless=new", "--mute-audio", f"--remote-debugging-port={CDP}", f"--user-data-dir={self.profile}", "--no-first-run", "--disable-gpu",
                                      "--disable-background-networking", "--disable-component-update", "--disable-sync", "--no-pings", "--disable-default-apps", "--window-size=1100,800",
                                      f"--load-extension={self.build}", f"--disable-extensions-except={self.build}", "about:blank"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
        for _ in range(100):
            try:
                if any(t["type"] == "page" for t in self.targets()):
                    return
            except Exception:
                pass
            time.sleep(0.2)
        raise SystemExit("the browser did not start")

    def targets(self):
        return json.loads(urllib.request.urlopen(f"http://127.0.0.1:{CDP}/json").read())

    def worker(self):
        for _ in range(50):
            for t in self.targets():
                if t["type"] == "service_worker" and t["url"].startswith(f"chrome-extension://{EXT_ID}/"):
                    return t
            time.sleep(0.2)
        return None

    async def attach(self, target):
        ws = await websockets.connect(target["webSocketDebuggerUrl"], max_size=2**26)
        page = Page(ws)
        page.task = asyncio.create_task(page.reader())
        self.pages.append(page)
        return page

    async def open_url(self, url):
        """A new tab at `url`, attached."""
        req = urllib.request.Request(f"http://127.0.0.1:{CDP}/json/new?{url}", method="PUT")
        target = json.loads(urllib.request.urlopen(req).read())
        page = await self.attach(target)
        await page.send("Page.enable")
        await page.send("Runtime.enable")
        return page, target

    async def stop(self):
        for p in self.pages:
            p.task.cancel()
            try:
                await p.ws.close()
            except Exception:
                pass
        if self.proc:
            # The browser and its helpers are one process group: end them all, not only the first.
            for sig in (signal.SIGTERM, signal.SIGKILL):
                try:
                    os.killpg(self.proc.pid, sig)
                except ProcessLookupError:
                    break
                try:
                    self.proc.wait(timeout=8)
                    break
                except subprocess.TimeoutExpired:
                    continue
        lib.remove_profile(self.profile)
        shutil.rmtree(self.build, ignore_errors=True)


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
    page, _ = await b.open_url(PICKER_URL)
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
    finally:
        await b.stop()
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
