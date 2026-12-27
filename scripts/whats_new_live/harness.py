"""The throwaway daemon, the browser and what a walk does with them (docs/specs/whats-new.md section 10). The daemon is a debug build
of this tree on a temporary KAGENT_HOME and a port of its own; the page driver is picker_web_lib.Page."""
import asyncio, base64, json, os, shutil, subprocess, tempfile, time, urllib.error, urllib.request

import daemon_lib
import live_return
import picker_web_lib as lib
from whats_new_live.fake_model import FakeModel

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
DAEMON_PORT = int(os.environ.get("KAGENT_TEST_PORT") or 7931)
MODEL_PORT, GEMINI_PORT, CDP = DAEMON_PORT + 1, DAEMON_PORT + 2, int(os.environ.get("KAGENT_TEST_CDP") or DAEMON_PORT + 3)
BASE = f"http://127.0.0.1:{DAEMON_PORT}"
CHAT_MODEL = "custom::fake-chat"


class NotLive(Exception):
    """The feature cannot be walked without the real outside thing: `why`, and the nearest thing that was checked."""

    def __init__(self, why, checked):
        super().__init__(why)
        self.why, self.checked = why, checked


class Failed(AssertionError):
    pass


def check(cond, what):
    if not cond:
        raise Failed(what)


class Stack:
    def __init__(self, shots):
        self.shots = shots
        self.home = self.daemon = self.chrome = self.page = self.model = None
        self.token = ""
        self.env_extra = {}

    async def __aenter__(self):
        self.home = tempfile.mkdtemp(prefix="kagent-wnl-")
        self.fakebin = os.path.join(self.home, "fakebin")
        self.work = os.path.join(self.home, "work")
        os.makedirs(self.fakebin)
        os.makedirs(self.work)
        os.makedirs(self.shots, exist_ok=True)
        lib.SHOTS = self.shots
        self.model = FakeModel(MODEL_PORT)
        # Programs of this machine that would speak to the outside: fakes stand first on PATH. acli lists nothing; the rest fail.
        self.script(os.path.join(self.fakebin, "acli"), "echo '[]'")
        for name in ("gh", "ssh", "codex", "opencode", "agy", "claude", "ollama", "docker", "podman", "snap", "flatpak"):
            self.script(os.path.join(self.fakebin, name), "exit 1")
        self.claude = live_return.fake_claude(self.home)
        self.env_extra = {"KAGENT_FAKE_CODER_BIN": self.claude}
        self.start_daemon()
        self.profile = tempfile.mkdtemp(prefix="kagent-wnl-chrome-")
        self.chrome = lib.launch_chrome(CDP, self.profile)
        self.ws, self.page, self.reader = await lib.open_page(CDP)
        await self.page.send("Page.addScriptToEvaluateOnNewDocument", source=f"try {{ localStorage.setItem('kagent.token', {json.dumps(self.token)}); }} catch (e) {{}}")
        self.setup_model()
        return self

    async def __aexit__(self, *exc):
        if self.page:
            self.reader.cancel()
            await self.ws.close()
        if self.chrome:
            self.chrome.terminate()
            try:
                self.chrome.wait(timeout=10)
            except subprocess.TimeoutExpired:
                self.chrome.kill()
                self.chrome.wait(timeout=5)
            lib.remove_profile(self.profile)
        self.stop_daemon()
        if self.model:
            self.model.close()
        if self.home:
            shutil.rmtree(self.home, ignore_errors=True)

    # ---- the daemon
    def environment(self):
        dead = daemon_lib.closed_base()
        extra = dict(
            # Only the fakes and the system's own folders: never the owner's llama-server, ollama or claude.
            PATH=f"{self.fakebin}:/usr/bin:/bin",
            KAGENT_GPU="none", KAGENT_GEMINI_WS=f"ws://127.0.0.1:{GEMINI_PORT}/ws",
            # Nothing leaves the machine: every address that is not loopback goes to a closed port.
            HTTP_PROXY=dead, HTTPS_PROXY=dead, http_proxy=dead, https_proxy=dead, NO_PROXY="127.0.0.1,localhost,::1", no_proxy="127.0.0.1,localhost,::1",
            # No session bus: nothing of the desktop is touched (media is not paused, no notification). XDG_RUNTIME_DIR stays, because a
            # coding agent (here a fake) runs in a transient systemd user scope.
            DBUS_SESSION_BUS_ADDRESS="unix:path=/nonexistent/bus",
            XDG_CONFIG_HOME=os.path.join(self.home, "home/.config"), XDG_DATA_HOME=os.path.join(self.home, "home/.local/share"), XDG_CACHE_HOME=os.path.join(self.home, "home/.cache"),
        )
        extra.update(self.env_extra)
        env = daemon_lib.test_env(self.home, DAEMON_PORT, **extra)
        for name in ("DISPLAY", "WAYLAND_DISPLAY", "SSH_AUTH_SOCK", "KAGENT_TOKEN", "KAGENT_AGENT_TOKEN", "KAGENT_KEYRING"):
            env.pop(name, None)
        return env

    def start_daemon(self):
        if lib.port_busy(DAEMON_PORT):
            raise daemon_lib.Refused(f"port {DAEMON_PORT} is taken: set KAGENT_TEST_PORT")
        with open(os.path.join(self.home, "daemon.log"), "ab") as log:
            self.daemon = subprocess.Popen([os.path.join(ROOT, "target/debug/kagentd"), "serve"], env=self.environment(), stdout=log, stderr=log, cwd=self.work)
        end = time.time() + 30
        while time.time() < end:
            if self.daemon.poll() is not None:
                raise RuntimeError("the daemon ended at start:\n" + self.log_tail())
            try:
                self.token = open(os.path.join(self.home, "config/token")).read().strip()
                self.api("GET", "/api/state")
                return
            except Exception:
                time.sleep(0.2)
        raise RuntimeError("the daemon did not answer:\n" + self.log_tail())

    def stop_daemon(self):
        if self.daemon:
            self.daemon.terminate()
            try:
                self.daemon.wait(timeout=8)
            except subprocess.TimeoutExpired:
                self.daemon.kill()
                self.daemon.wait(timeout=5)
            self.daemon = None

    async def restart(self, **env_extra):
        # The page leaves first: an open page would log its requests to the stopped daemon as errors.
        await self.page.send("Page.navigate", url="about:blank")
        self.stop_daemon()
        self.env_extra.update(env_extra)
        for k in [k for k, v in self.env_extra.items() if v is None]:
            del self.env_extra[k]
        self.start_daemon()

    def log_tail(self, n=30):
        try:
            return "\n".join(open(os.path.join(self.home, "daemon.log"), errors="replace").read().splitlines()[-n:])
        except OSError:
            return ""

    def api(self, method, path, body=None, raw=None, ctype="application/json"):
        data = raw if raw is not None else (json.dumps(body).encode() if body is not None else None)
        req = urllib.request.Request(BASE + path, method=method, data=data, headers={"Authorization": f"Bearer {self.token}", "Content-Type": ctype})
        try:
            with urllib.request.urlopen(req, timeout=30) as r:
                out = r.read()
        except urllib.error.HTTPError as e:
            raise Failed(f"{method} {path} -> {e.code} {e.read().decode(errors='replace')[:300]}") from None
        try:
            return json.loads(out) if out else None
        except ValueError:
            return out

    def setup_model(self):
        """One custom provider (the scripted model) with its three models, the first the chat model."""
        self.api("POST", "/api/providers", {"templateId": "custom", "name": "Fake", "baseUrl": self.model.base, "apiKey": "fake-" + "key-000000"})
        self.api("POST", "/api/providers/custom/fetch-models")
        self.api("PUT", "/api/providers/custom", {"models": [{"id": m, "enabled": True} for m in ("fake-chat", "fake-second", "fake-third")]})
        self.api("PUT", "/api/settings", {"chatModel": CHAT_MODEL})

    def project(self):
        """A git project of the walk (made once, added to Settings -> Projects)."""
        if not getattr(self, "_project", None):
            self._project = live_return.git_project(self.work)
            self.api("POST", "/api/projects", {"path": self._project})
        return self._project

    async def fake_ocr(self, text, tesseract=None):
        """Restart the daemon with fake OCR programs (the seam KAGENT_FAKE_OCR): `lit` says `text` for every page, `tesseract` (when
        given) says it too. Undo with `restart(KAGENT_FAKE_OCR=None)`."""
        folder = os.path.join(self.work, "ocr")
        os.makedirs(folder, exist_ok=True)
        item = {"text": text, "x": 72.0, "y": 72.0, "width": 300.0, "height": 20.0, "font_name": "OCR", "font_size": 18.0, "confidence": 0.99}
        out = {"total_pages": 1, "pages": [{"page": 1, "width": 612.0, "height": 792.0, "text": text, "text_items": [item]}]}
        with open(os.path.join(folder, "out.json"), "w") as f:
            json.dump(out, f)
        self.script(os.path.join(folder, "lit"), f"cat {folder}/out.json")
        if tesseract is not None:
            rows = ["level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext"]
            rows += [f"5\t1\t1\t1\t1\t{i}\t{i * 40}\t10\t30\t12\t96\t{w}" for i, w in enumerate(tesseract.split(), 1)]
            self.script(os.path.join(folder, "tesseract"), "cat <<'T'\n" + "\n".join(rows) + "\nT")
            os.makedirs(os.path.join(folder, "tessdata"), exist_ok=True)
            open(os.path.join(folder, "tessdata", "slv.traineddata"), "w").close()
        await self.restart(KAGENT_FAKE_OCR=folder)

    def script(self, path, body):
        """A fake program: a shell script."""
        with open(path, "w") as f:
            f.write("#!/bin/sh\n" + body + "\n")
        os.chmod(path, 0o755)
        return path

    def session(self, title="walk", **extra):
        return self.api("POST", "/api/sessions", {"title": title, **extra})["id"]

    async def wait(self, pred, what, seconds=20):
        """Wait until `pred()` is truthy and give its value (for API state and the fakes' records)."""
        end = time.time() + seconds
        while True:
            v = pred()
            if v:
                return v
            if time.time() > end:
                raise Failed(f"timeout: {what}")
            await asyncio.sleep(0.2)

    def use_live_model(self):
        """A Gemini provider whose text models are the scripted model and whose live model is the fake websocket (voice.brain live)."""
        if not any(p["id"] == "gemini" for p in self.api("GET", "/api/providers")["providers"]):
            self.api("POST", "/api/providers", {"templateId": "gemini", "apiKey": "fake-gemini-" + "key-000000", "baseUrl": self.model.base})
        self.api("PUT", "/api/settings", {"liveModel": "gemini::gemini-3.8-live", "liveVoice": "Puck", "voice": {"brain": "live"}})

    # ---- the page
    async def open(self, path="/", ready="#sidebar-toggle", size=(1280, 900)):
        await self.page.send("Emulation.setDeviceMetricsOverride", width=size[0], height=size[1], deviceScaleFactor=1, mobile=False)
        await self.page.send("Page.navigate", url="about:blank")
        await self.page.send("Page.navigate", url=BASE + path)
        await self.page.until(f"!!document.querySelector({json.dumps(ready)}) && !document.body.innerText.includes('No token')", f"the page {path}", 20)
        await asyncio.sleep(0.4)

    async def fresh_page(self):
        if (await self.page.js("location.origin")) == BASE:
            await self.page.js("localStorage.clear()")
        await self.page.send("Page.navigate", url="about:blank")
        self.errors()

    async def settings(self, section):
        await self.open(f"/settings/{section}", ready=".ui-section-head, .settings, main h1, main h2")
        await asyncio.sleep(0.4)

    async def text(self):
        return await self.page.js("document.body.innerText")

    async def sees(self, *words, seconds=12, what=None):
        """Wait until the page's text holds every one of `words` (case matters not)."""
        cond = " && ".join(f"t.includes({json.dumps(w.lower())})" for w in words)
        await self.page.until(f"(() => {{ const t = document.body.innerText.toLowerCase(); return {cond}; }})()", what or f"the page says {words}", seconds)

    FIND = ("(() => {{ const want = {want}.toLowerCase(); const all = [...document.querySelectorAll({sel})].filter(e => e.getClientRects().length); "
            "const name = e => (e.getAttribute('aria-label') || e.textContent || '').trim().toLowerCase(); "
            "return all.find(e => name(e) === want) || all.find(e => name(e).includes(want)); }})()")

    async def click(self, text, sel="button, [role=tab], [role=menuitem], [role=option], a, summary", seconds=12):
        """Click the first drawn element named `text` (its aria-label or text; exact before part)."""
        find = self.FIND.format(want=json.dumps(text), sel=json.dumps(sel))
        await self.page.until(f"(() => {{ const e = {find}; return !!e && !e.disabled; }})()", f"the control {text!r}", seconds)
        await self.page.js(f"(() => {{ const e = {find}; e.scrollIntoView({{block: 'center'}}); e.click(); }})()")
        await asyncio.sleep(0.25)

    async def fill(self, selector, value):
        """Type `value` into the field of `selector` as React sees it."""
        q = json.dumps(selector)
        await self.page.until(f"!!document.querySelector({q})", f"the field {selector}")
        await self.page.js(f"""(() => {{ const e = document.querySelector({q}); e.focus();
          const proto = e.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
          Object.getOwnPropertyDescriptor(proto, 'value').set.call(e, {json.dumps(value)});
          e.dispatchEvent(new Event('input', {{bubbles: true}})); }})()""")
        await asyncio.sleep(0.15)

    async def label_field(self, label):
        """A selector for the input or textarea whose label, aria-label or placeholder holds `label`."""
        got = await self.page.js(f"""(() => {{ const want = {json.dumps(label.lower())};
          const fields = [...document.querySelectorAll('input, textarea')].filter(e => e.getClientRects().length);
          const names = e => [e.getAttribute('aria-label'), e.placeholder, ...[...(e.labels || [])].map(l => l.textContent)].filter(Boolean).join(' ').toLowerCase();
          const e = fields.find(f => names(f).includes(want)); if (!e) return null; e.dataset.wnl = String(Math.random()).slice(2); return `[data-wnl="${{e.dataset.wnl}}"]`; }})()""")
        check(got, f"no field labelled {label!r}")
        return got

    async def send(self, text):
        """Type a message into the composer of the open conversation and press Enter."""
        await self.fill("textarea", text)
        await self.page.js("document.querySelector('textarea').focus()")
        await self.page.key("Enter", "Enter", 13, text="\r")

    async def shot(self, name):
        r = await self.page.send("Page.captureScreenshot", format="png")
        open(os.path.join(self.shots, f"{name}.png"), "wb").write(base64.b64decode(r["data"]))

    def errors(self):
        out, self.page.errors[:] = list(self.page.errors), []
        return out
