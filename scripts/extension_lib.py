"""The parts of scripts/test-extension.py that are not checks: the fixture server, the stand-in daemon, the browser with the extension loaded."""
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
SHOTS = tempfile.gettempdir() + "/kagent-v003-extension-shots"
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


class StandIn(BaseHTTPRequestHandler):
    """The daemon, as far as the extension can tell: pairing with the code 123456, the key, the origin check, the three capture routes. It can be
    taken down and brought up again on the same port (the queue test). `LOG` holds every request it saw."""
    KEY = "kc_" + "ab" * 32
    LOG = []
    BRAIN = {"providerId": "ollama", "provider": "Ollama", "model": "m", "local": True}
    server_obj = None

    def log_message(self, *a):
        pass

    def reply(self, status, body):
        data = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def body(self):
        n = int(self.headers.get("Content-Length") or 0)
        raw = self.rfile.read(n) if n else b""
        try:
            return json.loads(raw) if raw else None
        except ValueError:
            return None

    def handle_any(self, method):
        body = self.body()
        origin, auth = self.headers.get("Origin"), self.headers.get("Authorization")
        StandIn.LOG.append({"method": method, "path": self.path, "origin": origin, "auth": auth, "body": body})
        want = f"chrome-extension://{EXT_ID}"
        if self.path == "/api/capture/pair" and method == "POST":
            if origin != want or not body or body.get("extensionId") != EXT_ID:
                return self.reply(403, {"error": {"code": "origin_refused", "message": "wrong origin"}})
            if body.get("code") != "123456":
                return self.reply(403, {"error": {"code": "wrong_code", "message": "the code is wrong or has expired"}})
            return self.reply(200, {"key": StandIn.KEY, "id": "k_1", "name": "Browser extension", "extensionId": EXT_ID})
        if auth != f"Bearer {StandIn.KEY}":
            return self.reply(401, {"error": {"code": "unauthorized", "message": "missing or wrong capture key"}})
        # As the daemon does: the Origin when there is one; Chrome sends none with an extension's GET, which carries its id in a header instead.
        right = origin == want if origin is not None else (method == "GET" and self.headers.get("X-KAgent-Extension") == EXT_ID)
        if not right:
            return self.reply(403, {"error": {"code": "origin_refused", "message": "this key is for another origin"}})
        if self.path == "/api/capture/projects" and method == "GET":
            return self.reply(200, {"projects": ["kagent", "web-ui"], "inbox": "Inbox", "brain": StandIn.BRAIN})
        if self.path == "/api/capture" and method == "POST":
            n = len([r for r in StandIn.LOG if r["path"] == "/api/capture" and r["method"] == "POST"])
            ticket = {"key": f"KA-{30 + n}", "url": f"http://127.0.0.1:7878/tickets/KA-{30 + n}"}
            action = (body or {}).get("action", "ticket")
            return self.reply(201, {"id": f"c_{n}", "action": action, "ticket": ticket if action in ("ticket", "ticket_and_start") else None,
                                   "conversation": {"id": f"s{n}", "url": f"http://127.0.0.1:7878/chat/s{n}"} if action in ("ask", "ticket_and_start") else None, "memory": None})
        return self.reply(404, {"error": {"code": "not_found", "message": "no such route"}})

    def do_GET(self):
        self.handle_any("GET")

    def do_POST(self):
        self.handle_any("POST")


def standin_up():
    StandIn.server_obj = serve(DAEMON_PORT, StandIn)


def standin_down():
    if StandIn.server_obj:
        StandIn.server_obj.shutdown()
        StandIn.server_obj.server_close()
        StandIn.server_obj = None


def captures():
    return [r for r in StandIn.LOG if r["path"] == "/api/capture" and r["method"] == "POST"]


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

    def close(self, target):
        try:
            urllib.request.urlopen(f"http://127.0.0.1:{CDP}/json/close/{target['id']}").read()
        except Exception:
            pass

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
