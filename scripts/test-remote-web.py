#!/usr/bin/env python3
# gate-needs: websockets 14
"""Settings -> Remote access (ui-settings.md section 28, remote.md sections 3 to 7) in headless Chrome against a REAL throwaway daemon: the
page talks to the daemon's own routes and event stream. No Gateway is started: this suite plays its side of the control connection, and a
phone's side of one exchange with keys it computes itself (test keys, private numbers 1 and 2: they guard nothing).

The state sentences, a refusal under its field, mode public and its acknowledgement, the Gateway key issued and revoked, the QR code module
for module against the daemon's matrix with its countdown, how a code ends (stopped, 5 wrong codes, used, expired, the page left or reloaded, the Gateway gone), the
device list from the device file, dark and light, and the form filled in before the first save from suggested addresses (the daemon's list
is replaced by a made-up one, so the machine that runs the suite does not matter). Screenshots go to <temp>/kagent-remote-web-shots/. Run from the repo root after
`cargo build -p kagentd` and `pnpm build` in web/; KAGENT_TEST_PORT and KAGENT_TEST_CDP choose the ports."""
import asyncio, base64, hashlib, hmac, json, os, shutil, subprocess, sys, tempfile, time, traceback, urllib.error, urllib.request

import websockets

import daemon_lib
import picker_web_lib as lib
from picker_web_lib import Page, report

PORT = int(os.environ.get("KAGENT_TEST_PORT") or daemon_lib.free_port())
CDP = int(os.environ.get("KAGENT_TEST_CDP") or daemon_lib.free_port())
SHOTS = tempfile.gettempdir() + "/kagent-remote-web-shots"
BASE = f"http://127.0.0.1:{PORT}"
ACK = "I understand that anyone on the internet can reach this Gateway"
FINGERPRINT = "Zm9yLXRoZS10ZXN0LW9ubHktbm90LWEtcmVhbC1rZXk"
# Keeps the answer that made a code, so the picture can be compared with the daemon's matrix; `__ends` counts the page's requests that end
# a code; `__down` makes the view unreadable; `__candidates` replaces the daemon's suggested addresses; `__revoked` lists the revokes the page
# sends, `__refuse` answers them with an error instead, and `__hold` keeps them back until it is resolved.
SPY = """(() => { const real = window.fetch; window.fetch = async (url, init) => {
  if (window.__down && String(url).endsWith('/api/remote')) return new Response(JSON.stringify({error: {code: 'internal', message: 'the daemon is busy'}}), {status: 500});
  if (String(url).endsWith('/api/remote/pairing-code') && init && init.method === 'DELETE') window.__ends = (window.__ends || 0) + 1;
  if (String(url).includes('/api/remote/devices/') && init && init.method === 'DELETE') {
    (window.__revoked = window.__revoked || []).push(String(url).slice(String(url).indexOf('/api/')));
    if (window.__hold) await window.__hold;
    if (window.__refuse) return new Response(JSON.stringify({error: {code: 'internal', message: window.__refuse}}), {status: 500});
  }
  const answer = await real(url, init);
  if (window.__candidates && String(url).endsWith('/api/remote') && answer.ok) return new Response(JSON.stringify({...(await answer.json()), candidates: window.__candidates}), {status: 200, headers: {'Content-Type': 'application/json'}});
  if (String(url).endsWith('/api/remote/pairing-code') && init && init.method === 'POST' && answer.ok) window.__made = await answer.clone().json();
  return answer; }; })()"""

q = json.dumps
BUTTON = lambda label: f"[...document.querySelectorAll('.settings-detail button, .ui-section button, [role=alertdialog] button')].find(b => b.textContent.trim() === {q(label)})"
TEXT = lambda sel: f"(document.querySelector({q(sel)})?.textContent.trim() ?? null)"
PAGE_TEXT = "document.querySelector('.ui-section').innerText"
SVG = "document.querySelector('svg.remote-qr')"


# ---- suggested addresses, made up: one card, one VPN
def candidate(address, interface, kind, preferred, modes=("lan", "vpn", "public")):
    return {"address": address, "interface": interface, "kind": kind, "preferred": preferred, "modes": list(modes)}


LAN = candidate("192.168.0.45", "enp5s0", "lan", True)
WIFI = candidate("192.168.1.20", "wlp6s0", "lan", False)
WG = candidate("10.8.0.2", "wg0", "vpn", True)
TAIL = candidate("100.101.102.103", "tailscale0", "vpn", False, ("vpn", "public"))
FIELD = "document.querySelector('input[name=address]').value"
CHOICES = "[...document.querySelectorAll('.remote-choices button')].map(b => b.textContent.trim())"
PRESSED = "[...document.querySelectorAll('.remote-choices button[aria-pressed=true]')].map(b => b.textContent.trim())"


# ---- the daemon
def send(method, path, token, body=None, window=True):
    """`window`: with the Origin of KAgent's window; the Gateway sends none."""
    req = urllib.request.Request(BASE + path, method=method, data=None if body is None else json.dumps(body).encode(),
                                 headers={"Authorization": f"Bearer {token}", "Content-Type": "application/json", **({"Origin": BASE} if window else {})})
    try:
        with urllib.request.urlopen(req, timeout=15) as r:
            raw = r.read()
            return r.status, json.loads(raw) if raw else None
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b"null")


async def call(method, path, token, body=None, window=True, expect=200):
    """A request while the fake Gateway runs: in a thread of its own, because the daemon may wait for the Gateway's answer (the pairing
    listener) before it answers this, and that answer comes from this event loop. Another status than `expect` ends the suite there."""
    status, answer = await asyncio.to_thread(send, method, path, token, body, window)
    if status != expect:
        raise RuntimeError(f"{method} {path}: {status}, not {expect}: {answer}")
    return answer


def stored(home):
    try:
        with open(f"{home}/config/settings.json") as f:
            return json.load(f).get("remote", {})
    except FileNotFoundError:
        return {}


def gateway_key(home):
    with open(f"{home}/config/gateway/gateway-key.secret") as f:
        return f.read().strip()


# ---- the Gateway's side of the control connection
class FakeGateway:
    def __init__(self, home, address):
        self.home, self.address, self.ws, self.task = home, address, None, None

    async def connect(self):
        self.ws = await websockets.connect(f"ws://127.0.0.1:{PORT}/api/gateway/control", additional_headers={"Authorization": f"Bearer {gateway_key(self.home)}"})
        await self.ws.send(json.dumps({"type": "hello", "version": "test", "mode": "lan", "address": self.address, "port": 7443, "advertise": self.address, "fingerprint": FINGERPRINT, "pid": os.getpid()}))
        self.task = asyncio.create_task(self.answer())

    async def answer(self):
        try:
            async for raw in self.ws:
                m = json.loads(raw)
                if m["type"] == "pairing":
                    await self.ws.send(json.dumps({"type": "pairingState", "open": m["open"]}))
        except websockets.ConnectionClosed:
            pass

    async def close(self):
        if self.ws:
            await self.ws.close()
            await self.task
            self.ws = None


# ---- a phone: P-256 with fixed test numbers
P = 2**256 - 2**224 + 2**192 + 2**96 - 1
N = 0xFFFFFFFF00000000FFFFFFFFFFFFFFFFBCE6FAADA7179E84F3B9CAC2FC632551
G = (0x6B17D1F2E12C4247F8BCE6E563A440F277037D812DEB33A0F4A13945D898C296, 0x4FE342E2FE1A7F9B8EE7EB4A7C0F9E162BCE33576B315ECECBB6406837BF51F5)


def add(a, b):
    if a is None:
        return b
    if a[0] == b[0] and (a[1] + b[1]) % P == 0:
        return None
    slope = (3 * a[0] * a[0] - 3) * pow(2 * a[1], -1, P) if a == b else (b[1] - a[1]) * pow(b[0] - a[0], -1, P)
    x = (slope * slope - a[0] - b[0]) % P
    return x, (slope * (a[0] - x) - a[1]) % P


def times(k, point=G):
    out = None
    while k:
        if k & 1:
            out = add(out, point)
        point, k = add(point, point), k >> 1
    return out


b64 = lambda raw: base64.urlsafe_b64encode(raw).decode().rstrip("=")


def public(d):
    x, y = times(d)
    return b64(bytes.fromhex("3059301306072a8648ce3d020106082a8648ce3d030107034200") + b"\x04" + x.to_bytes(32, "big") + y.to_bytes(32, "big"))


def sign(d, text):
    e = int.from_bytes(hashlib.sha256(text).digest(), "big")
    k = 7
    r = times(k)[0] % N
    s = pow(k, -1, N) * (e + r * d) % N

    def der(n):
        raw = n.to_bytes(32, "big").lstrip(b"\0")
        raw = b"\0" + raw if raw[0] & 0x80 else raw
        return b"\x02" + bytes([len(raw)]) + raw

    body = der(r) + der(s)
    return b64(b"\x30" + bytes([len(body)]) + body)


def pair_request(payload, name, code=None):
    """The phone's request for the code of `payload`; `code`: another text than the right one."""
    fields = json.loads(payload)
    keys = public(1), public(2)
    text = f"KAgent pairing v1\nmachine: {fields['m']}\nfingerprint: {fields['f']}\nname: {name}\ndeviceKey: {keys[0]}\nstepUpKey: {keys[1]}\n".encode()
    return {"v": 1, "name": name, "deviceKey": keys[0], "stepUpKey": keys[1], "proof": b64(hmac.new((code or fields["c"]).encode(), text, "sha256").digest()),
            "deviceSig": sign(1, text), "stepUpSig": sign(2, text)}


# ---- the page
async def set_field(page, name, value):
    await page.js(f"""(() => {{ const e = document.querySelector('input[name={name}]');
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(e, {q(value)}); e.dispatchEvent(new Event('input', {{bubbles: true}})); }})()""")
    await asyncio.sleep(0.05)


async def set_mode(page, mode):
    # The list opens on a pointer's click only (`detail` 0 is the click of a key).
    await page.js("document.querySelector('button[aria-label=Mode]').dispatchEvent(new MouseEvent('click', {bubbles: true, detail: 1}))")
    await page.click_text_when("", "[role=option]", mode, f"the option {mode}")
    await page.until(f"{TEXT('button[aria-label=Mode]')} === {q(mode)}", f"mode {mode}")


async def enter(page, name):
    """Enter in a field saves the form; the focus stays where it is."""
    await page.js(f"document.querySelector('input[name={name}]').focus()")
    await page.key("Enter", "Enter", 13, text="\r")
    await asyncio.sleep(0.5)


async def press(page, label):
    await page.until(f"!!{BUTTON(label)}", f"the button {label}")
    await page.js(f"(() => {{ const b = {BUTTON(label)}; b.focus(); b.click(); }})()")
    await asyncio.sleep(0.4)


async def size(page, w, h):
    await page.send("Emulation.setDeviceMetricsOverride", width=w, height=h, deviceScaleFactor=1, mobile=False)


async def load(page, token, theme, candidates=None):
    await page.send("Page.navigate", url="about:blank")
    fake = "" if candidates is None else f"window.__candidates = {q(candidates)};"
    init = f"try {{ localStorage.setItem('kagent.token', {q(token)}); localStorage.setItem('kagent.theme', {q(theme)}); }} catch (e) {{}} {fake} {SPY}"
    added = await page.send("Page.addScriptToEvaluateOnNewDocument", source=init)
    await page.send("Page.navigate", url=f"{BASE}/#view=settings&section=remote-access")
    await page.until("!!document.querySelector('.remote-state')", f"the page ({theme})", 20)
    await asyncio.sleep(0.5)
    await page.send("Page.removeScriptToEvaluateOnNewDocument", identifier=added["identifier"])


async def show(page, section):
    """Open the other page of Remote access inside the loaded window, as a click in the menu does."""
    ready = f"!!{BUTTON('Pair a phone')}" if section == "remote-devices" else "!!document.querySelector('.remote-state')"
    await page.js(f"history.pushState(null, '', '/settings/{section}'); window.dispatchEvent(new PopStateEvent('popstate'))")
    await page.until(f"document.querySelector('.settings')?.dataset.section === '{section}' && {ready}", f"the page {section}")
    await asyncio.sleep(0.4)


async def drawn(page):
    """The picture against the matrix of the answer: every dark module and no other, on white, with a quiet zone of four."""
    return await page.js(f"""(() => {{ const svg = {SVG}, qr = window.__made.qr; if (!svg) return false;
        const want = []; qr.rows.forEach((r, y) => [...r].forEach((c, x) => {{ if (c === '1') want.push(`${{x + 4}},${{y + 4}}`); }}));
        const got = [...svg.querySelector('path').getAttribute('d').matchAll(/M(\\d+) (\\d+)h1v1h-1z/g)].map(m => `${{m[1]}},${{m[2]}}`);
        return svg.dataset.modules === String(qr.size) && svg.getAttribute('viewBox') === `0 0 ${{qr.size + 8}} ${{qr.size + 8}}`
            && qr.rows.length === qr.size && got.join(';') === want.join(';') && svg.querySelector('rect').getAttribute('fill') === '#fff' && svg.querySelector('path').getAttribute('fill') === '#000'; }})()""")


async def new_code(page):
    await page.js("window.__made = null")
    await press(page, "Pair a phone")
    await page.until(f"!!{SVG} && !!window.__made", "the QR code")
    return await page.js("window.__made.payload")


async def checks(page, home, token, results):
    await size(page, 1200, 820)
    await load(page, token, "dark")
    text = await page.js(PAGE_TEXT)
    said = await page.js(TEXT(".remote-state")) == "Remote access is off." and "There is no Gateway key yet." in text and "Paired phones: 1." in text
    menu = await page.js(
        "[...document.querySelectorAll('.settings-nav-group')].find(g => g.textContent.startsWith('Connections')).querySelector('[aria-current=page]')?.textContent.trim()")
    unnamed = "[...document.querySelectorAll('.ui-section button, .ui-section input')].filter(c => !(c.textContent.trim() || c.getAttribute('aria-label') || c.labels?.length)).length"
    named = await page.js(unnamed)
    await show(page, "remote-devices")
    text = await page.js(PAGE_TEXT)
    results["off: the page says so, that there is no Gateway key, and lists the device of the device file with its times"] = (
        said and "Remote access is off. There is no Gateway key yet." in text
        and await page.js("[...document.querySelectorAll('[data-device]')].map(l => l.dataset.device)") == ["d_1a2b3c4d"]
        and "Old tablet" in text and "not connected" in text and "Paired " in text and "Last seen " in text and "1 of at most 10." in text)
    results["the menu has the page under Connections, marked as the open one"] = menu == "Remote access"
    results["every control of both pages has a name"] = named == 0 and await page.js(unnamed) == 0

    await press(page, "Pair a phone")
    results["off: Pair a phone shows the daemon's sentence and draws nothing"] = await page.js(TEXT("[data-error=pairing]")) == "turn remote access on first" and await page.js(f"!{SVG}")
    await show(page, "remote-access")

    await set_mode(page, "lan")
    await set_field(page, "address", "999.1.1.1")
    await enter(page, "address")
    results["a bad address: the daemon's sentence stands under the address, nothing is saved and no key is issued"] = (
        await page.js(TEXT("[data-error=address]")) == 'refused: "999.1.1.1" is not an IP address.' and stored(home) == {}
        and not os.path.exists(f"{home}/config/gateway/gateway-key.secret") and await page.js("document.querySelector('input[name=address]').getAttribute('aria-invalid')") == "true")
    results["the focus stays in the field after a save, and the typed value stays"] = await page.js("document.activeElement.name + '=' + document.activeElement.value") == "address=999.1.1.1"

    await set_field(page, "address", "127.0.0.1")
    await set_field(page, "port", str(PORT))
    await enter(page, "port")
    results["the daemon's own port: the sentence stands under the port"] = await page.js(TEXT("[data-error=port]")) == f"refused: port {PORT} is already used by the daemon in the settings." and stored(home) == {}
    await set_field(page, "port", "7443")

    await set_mode(page, "public")
    warning = await page.js(TEXT(".remote-warning"))
    results["choosing public shows the warning of section 4.5 with the address, and the acknowledgement is empty"] = (
        warning.startswith("WARNING: remote access is PUBLIC. Anyone on the internet can reach this Gateway at 127.0.0.1:7443. A single bug")
        and warning.endswith("Use mode vpn unless you have no other way.") and await page.js("document.querySelector('input[name=publicAcknowledgement]').value") == "")
    refused = "refused: mode public needs the acknowledgement: publicAcknowledgement is missing or not the exact sentence."
    await enter(page, "address")
    empty = await page.js(TEXT("[data-error=publicAcknowledgement]"))
    await set_field(page, "publicAcknowledgement", ACK.lower())
    await enter(page, "publicAcknowledgement")
    results["public is not saved without the exact sentence: empty and in other letters are refused under the field"] = empty == refused and await page.js(TEXT("[data-error=publicAcknowledgement]")) == refused and stored(home) == {}
    await set_field(page, "publicAcknowledgement", ACK)
    await enter(page, "publicAcknowledgement")
    await page.until("!!document.querySelector('.ui-card .remote-warning') && !document.querySelector('[data-error=publicAcknowledgement]')", "public saved")
    await show(page, "remote-devices")
    warned = await page.js(TEXT(".remote-warning")) or ""
    results["in mode public the warning stands on the page of the paired devices too, word for word"] = warned.startswith("WARNING: remote access is PUBLIC.") and warned.endswith("Use mode vpn unless you have no other way.")
    await show(page, "remote-access")
    results["the exact sentence saves public, the same click issues the key, and the warning stays with the field empty again"] = (
        stored(home).get("mode") == "public" and stored(home).get("publicAcknowledgement") == ACK and os.path.exists(f"{home}/config/gateway/gateway-key.secret")
        and await page.js("document.querySelectorAll('.remote-warning').length") == 1 and await page.js("document.querySelector('input[name=publicAcknowledgement]').value") == "")
    await size(page, 1200, 1900)
    await page.shot("public")
    await size(page, 1200, 820)

    await set_mode(page, "lan")
    await press(page, "Save")
    await page.until("!document.querySelector('.remote-warning')", "lan saved")
    cleared = stored(home).get("mode") == "lan" and stored(home).get("publicAcknowledgement") == ""
    await set_mode(page, "public")
    await enter(page, "address")
    results["leaving public clears the acknowledgement: going back needs it typed again"] = cleared and await page.js(TEXT("[data-error=publicAcknowledgement]")) == refused and stored(home).get("mode") == "lan"
    await set_mode(page, "lan")

    await show(page, "remote-devices")
    await press(page, "Pair a phone")
    was = await page.js("!!document.querySelector('[data-error=pairing]')")
    await call("PUT", "/api/remote/settings", token, {"mode": "off"})
    await page.until("!document.querySelector('[data-error=pairing]')", "the sentence gone with the state")
    results["a sentence about pairing goes away when the state it was said in does"] = was
    await call("PUT", "/api/remote/settings", token, {"mode": "lan"})
    await show(page, "remote-access")

    key = gateway_key(home)
    results["the key is nowhere on the page, and its issue time is"] = key not in await page.js("document.documentElement.outerHTML") and "Issued " in await page.js(PAGE_TEXT)
    await press(page, "Revoke the Gateway key")
    asked = await page.js(TEXT("[role=alertdialog] p"))
    await press(page, "Cancel")
    kept = os.path.exists(f"{home}/config/gateway/gateway-key.secret")
    results["Revoke asks first and says every phone loses access at once; Cancel keeps the key"] = asked.startswith("Every phone loses access at once.") and kept
    await press(page, "Revoke the Gateway key")
    await page.js("document.querySelector('[role=alertdialog] button.danger').click()")
    await page.until(f"!!{BUTTON('Issue a Gateway key')}", "revoked")
    results["revoke ends the key; the focus is on the button that issues one"] = not os.path.exists(f"{home}/config/gateway/gateway-key.secret") and await page.js("document.activeElement.textContent.trim()") == "Issue a Gateway key"
    await press(page, "Issue a Gateway key")
    await page.until(f"!!{BUTTON('Revoke the Gateway key')}", "issued")
    results["Issue a Gateway key makes a new one"] = gateway_key(home) != key

    await show(page, "remote-devices")
    await press(page, "Pair a phone")
    results["no Gateway: Pair a phone says it is not running"] = (await page.js(TEXT("[data-error=pairing]")) or "").startswith("the Gateway is not running: ")

    await show(page, "remote-access")
    gateway = FakeGateway(home, "127.0.0.1")
    await gateway.connect()
    await page.until(f"{TEXT('.remote-state')} === 'Remote access is on in mode lan at 127.0.0.1:7443.'", "the Gateway connected")
    results["a connected Gateway: on in mode lan at address:port (read on remoteChanged)"] = True
    await show(page, "remote-devices")

    payload = await new_code(page)
    code = json.loads(payload)["c"]
    results["the QR code is the daemon's matrix, module for module, dark on white with a quiet zone"] = await drawn(page)
    html = await page.js("document.documentElement.outerHTML")
    results["neither the payload nor the pairing code is text on the page"] = code not in html and '"kagent-pair"' not in html and "kagent-pair" not in await page.js("document.body.innerText")
    first = int((await page.js(TEXT(".remote-left"))).split()[0])
    await asyncio.sleep(2.2)
    second = int((await page.js(TEXT(".remote-left"))).split()[0])
    results["the time left counts down from two minutes"] = 100 <= first <= 120 and second < first
    results["the fingerprint stands in groups of four"] = (await page.js(TEXT(".remote-fingerprint"))).split(" ") == [FINGERPRINT[i:i + 4] for i in range(0, len(FINGERPRINT), 4)]
    await size(page, 1200, 2000)
    await page.shot("qr-dark")
    await size(page, 1200, 820)

    await press(page, "Stop")
    results["Stop removes the QR code at once, says so and leaves the focus on Pair a phone"] = (
        await page.js(f"!{SVG}") and await page.js(TEXT(".remote-over")) == "You stopped pairing. The code no longer works."
        and await page.js("document.activeElement.textContent.trim()") == "Pair a phone" and (await call("GET", "/api/remote", token))["pairing"] is None)

    payload = await new_code(page)
    wrong = pair_request(payload, "Stranger", code="A" * 32)
    codes = [(await call("POST", "/api/gateway/pair", gateway_key(home), wrong, window=False, expect=403))["error"]["code"] for _ in range(5)]
    await page.until(f"!{SVG}", "locked")
    results["5 wrong codes: the QR code is gone and the page says pairing stopped"] = codes == ["wrong_code"] * 4 + ["locked"] and await page.js(TEXT(".remote-over")) == "Pairing was stopped after 5 wrong codes. Make a new code."

    payload = await new_code(page)
    paired = await call("POST", "/api/gateway/pair", gateway_key(home), pair_request(payload, "New phone"), window=False)
    await page.until(f"!{SVG} && document.querySelectorAll('[data-device]').length === 2", "paired")
    results["a used code: the QR code is gone, the page names the phone and lists it"] = paired["name"] == "New phone" and await page.js(TEXT(".remote-over")) == "The code was used: New phone was paired." and "New phone" in await page.js(PAGE_TEXT)

    await new_code(page)
    await page.js("window.__now = Date.now; Date.now = () => window.__now() + 200000")
    await page.until(f"!{SVG}", "expired")
    results["an expired code is not drawn, and the page says so"] = await page.js(TEXT(".remote-over")) == "The code expired. Make a new one."
    await page.js("Date.now = window.__now")

    async def pairing():
        return (await call("GET", "/api/remote", token))["pairing"]

    async def ended():
        for _ in range(50):
            if await pairing() is None:
                return True
            await asyncio.sleep(0.1)
        return False

    section = lambda name: f"[...document.querySelectorAll('.settings-nav-item')].find(b => b.textContent.trim() === {q(name)}).click()"

    async def back():
        # The button is there once the view was read.
        await show(page, "remote-devices")

    ends = lambda: page.js("window.__ends || 0")

    await new_code(page)
    # The stops of the checks above are counted too: only what is sent from here on matters.
    sent = await ends()
    await page.js("window.dispatchEvent(new Event('blur')); document.dispatchEvent(new Event('visibilitychange'))")
    results["a window that only loses the focus ends nothing: the code stays and is drawn"] = await ends() == sent and await pairing() is not None and await page.js(f"!!{SVG}")

    await page.js(section("Appearance"))
    gone = await ended()
    await back()
    results["another settings section: the code is ended on the daemon, and on return nothing is drawn and there is nothing to stop"] = (
        gone and await page.js(f"!{SVG} && !{BUTTON('Stop')}") and "A pairing code is in force." not in await page.js(PAGE_TEXT))

    await new_code(page)
    await page.js("[...document.querySelectorAll('.ui-link-row a')].find(a => a.textContent === 'Remote access').click()")
    await page.until("!!document.querySelector('.remote-state')", "the first page")
    gone = await ended()
    told = "A pairing code is in force." in await page.js(PAGE_TEXT)
    await back()
    results["the first page of Remote access: the code is ended too, and on return nothing is drawn"] = gone and not told and await page.js(f"!{SVG} && !{BUTTON('Stop')}")

    await new_code(page)
    await page.js("document.querySelector('.settings-back, .sb-back') ? document.querySelector('.settings-back, .sb-back').click() : [...document.querySelectorAll('button')].find(b => b.textContent.trim() === 'Back').click()")
    left = await page.until("!document.querySelector('.settings')", "another view") is None
    results["another view: the code is ended on the daemon"] = left and await ended()
    await load(page, token, "dark")
    await back()

    await new_code(page)
    before = await pairing()
    await page.send("Page.reload")
    results["a reload of the window ends the code (the request goes out as the page unloads)"] = before is not None and await ended()
    await load(page, token, "dark")
    await back()

    sent = await ends()
    await page.js("window.__made = null")
    await page.js(f"(() => {{ {BUTTON('Pair a phone')}.click(); {section('Appearance')}; }})()")
    await page.until(f"!!window.__made && (window.__ends || 0) === {sent + 1}", "the answer of a code whose page was left")
    results["left while the code is being made: it ends when it arrives"] = await ended()
    await back()

    await call("POST", "/api/remote/pairing-code", token)
    await page.until(f"!!{BUTTON('Stop')}", "a code made elsewhere")
    told = "A pairing code is in force." in await page.js(PAGE_TEXT) and await page.js(f"!{SVG}")
    sent = await ends()
    await page.js(section("Appearance"))
    await page.until("document.querySelector('.settings').dataset.section === 'appearance'", "the section left")
    kept = await ends() == sent and await pairing() is not None
    await back()
    await press(page, "Stop")
    results["a code made elsewhere is named and not drawn, leaving does not end it, and Stop does"] = told and kept and await ended()

    await new_code(page)
    await gateway.close()
    await page.until(f"!{SVG}", "the Gateway gone")
    results["the Gateway gone: the QR code goes with it and the page says why"] = await page.js(TEXT(".remote-over")) == "The code ended before it was used: the Gateway is not connected. Make a new one."

    await show(page, "remote-access")
    await page.js("window.__down = true")
    await set_field(page, "advertise", "tower.local")
    await enter(page, "advertise")
    await page.until("!!document.querySelector('[data-error=view]')", "the daemon's error")
    results["a view that cannot be read shows the daemon's sentence"] = await page.js(TEXT("[data-error=view]")) == "Remote access could not be read: the daemon is busy"
    await page.js("window.__down = false")
    await press(page, "Try again")
    await page.until("!document.querySelector('[data-error=view]')", "read again")

    for theme in ("dark", "light"):
        for w, h in ((1200, 820), (700, 500)):
            await size(page, w, h)
            await load(page, token, theme)
            fits = await page.js("document.documentElement.scrollWidth <= innerWidth && document.querySelector('.ui-section-scroll').scrollWidth <= document.querySelector('.ui-section-scroll').clientWidth")
            results[f"{w}x{h} {theme}: the page fits"] = fits
    await call("PUT", "/api/remote/settings", token, {"advertise": ""})
    await size(page, 340, 700)
    await load(page, token, "light")
    await gateway.close()
    await gateway.connect()
    await page.until(f"{TEXT('.remote-state')}.startsWith('Remote access is on')", "connected again")
    await show(page, "remote-devices")
    results["340x700 light: the page of the paired devices fits"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    await new_code(page)
    await page.js(f"{SVG}.scrollIntoView({{block: 'center'}})")
    results["340x700 light: the QR code fits the width, square and dark on white"] = await drawn(page) and await page.js(
        f"(() => {{ const r = {SVG}.getBoundingClientRect(); return r.right <= innerWidth && Math.abs(r.width - r.height) < 1 && document.documentElement.scrollWidth <= innerWidth; }})()")
    await page.shot("qr-light-narrow")
    await gateway.close()


async def suggestions(page, home, token, results):
    """The form before the first save (remote.md section 6.5)."""
    real = (await call("GET", "/api/remote", token))["candidates"]
    results["the daemon's view holds a list of addresses, each with its interface, kind and modes"] = isinstance(real, list) and all(
        set(c) == {"address", "interface", "kind", "preferred", "modes"} and c["modes"] for c in real)

    async def fresh(candidates):
        await call("PUT", "/api/remote/settings", token, {"mode": "off", "address": ""})
        await load(page, token, "dark", candidates)

    await load(page, token, "dark", [LAN, WIFI])
    results["a saved address is not replaced by a suggestion, and the others are there to choose"] = (
        stored(home).get("address") == "127.0.0.1" and await page.js(FIELD) == "127.0.0.1" and await page.js(CHOICES) == ["192.168.0.45 (enp5s0)", "192.168.1.20 (wlp6s0)"] and await page.js(PRESSED) == [])

    await fresh([LAN, WIFI, WG])
    before = stored(home)
    values = "[...document.querySelectorAll('.ui-form input')].map(i => [i.name, i.value])"
    await set_mode(page, "lan")
    filled = dict(await page.js(values))
    results["first open, mode lan: the address and both ports are filled and the rest is empty"] = filled == {
        "address": "192.168.0.45", "port": "7443", "advertise": "", "pairingAddress": "", "pairingPort": "7444", "certFile": "", "keyFile": ""}
    results["each address stands with its interface, the filled one marked"] = (
        await page.js(CHOICES) == ["192.168.0.45 (enp5s0)", "192.168.1.20 (wlp6s0)", "10.8.0.2 (wg0)"] and await page.js(PRESSED) == ["192.168.0.45 (enp5s0)"])
    results["opening the page and choosing a mode stores nothing"] = stored(home) == before and before["address"] == ""
    await size(page, 1200, 1400)
    await page.shot("suggested")
    await size(page, 1200, 820)
    await press(page, "Save")
    await page.until(f"{TEXT('.remote-state')}.includes('192.168.0.45:7443')", "the suggestion saved")
    results["one Save sends the filled address"] = stored(home).get("mode") == "lan" and stored(home).get("address") == "192.168.0.45" and await page.js(FIELD) == "192.168.0.45"

    await fresh([LAN, WIFI, WG])
    await set_mode(page, "vpn")
    results["mode vpn with one VPN interface: its address is filled"] = await page.js(FIELD) == "10.8.0.2" and await page.js(PRESSED) == ["10.8.0.2 (wg0)"]
    await set_mode(page, "public")
    results["mode public: no address and no acknowledgement is filled in, the addresses are only offered"] = (
        await page.js(FIELD) == "" and await page.js("document.querySelector('input[name=publicAcknowledgement]').value") == "" and len(await page.js(CHOICES)) == 3 and await page.js(PRESSED) == [])
    await set_mode(page, "lan")
    await page.js("[...document.querySelectorAll('.remote-choices button')].find(b => b.textContent.includes('wlp6s0')).click()")
    await asyncio.sleep(0.2)
    await set_mode(page, "vpn")
    results["a chosen address stays when the mode changes"] = await page.js(FIELD) == "192.168.1.20"
    await set_field(page, "address", "")
    results["a field the owner cleared is not filled again"] = await page.js(FIELD) == ""

    await fresh([dict(WG, preferred=False), TAIL, LAN])
    await set_mode(page, "vpn")
    results["mode vpn with two VPN interfaces: the field is empty with a list to choose from"] = await page.js(FIELD) == "" and len(await page.js(CHOICES)) == 3
    await set_mode(page, "lan")
    results["an address that lan does not take is not offered in lan"] = await page.js(CHOICES) == ["10.8.0.2 (wg0)", "192.168.0.45 (enp5s0)"]

    await fresh([])
    await set_mode(page, "lan")
    results["no address found: the field is empty and there is no list"] = await page.js(FIELD) == "" and not await page.js("!!document.querySelector('.remote-choices')")


async def revoke(page, token, results):
    """Revoke a Paired device from the window (ui-settings.md section 28): the two devices the checks above left."""
    await load(page, token, "dark")
    await show(page, "remote-devices")
    devices = (await call("GET", "/api/remote", token))["devices"]
    ids = [d["id"] for d in devices]
    old, new = "d_1a2b3c4d", next(i for i in ids if i != "d_1a2b3c4d")
    row = lambda i: f"document.querySelector('[data-device={i}] button')"
    rows = "[...document.querySelectorAll('[data-device]')].map(l => l.dataset.device)"
    dialog = "document.querySelector('[role=alertdialog]')"
    revokes = lambda: page.js("window.__revoked || []")
    confirm = lambda: page.js(f"{dialog}.querySelector('button.danger').click()")

    async def ask(i):
        await page.js(f"(() => {{ const b = {row(i)}; b.focus(); b.click(); }})()")
        await page.until(f"!!{dialog}", "the question")

    results["each device has its Revoke in the danger style, named with the device"] = len(ids) == 2 and await page.js(
        "[...document.querySelectorAll('[data-device] button')].map(b => [b.textContent.trim(), b.className, b.getAttribute('aria-label')])") == [["Revoke", "danger", f"Revoke {d['name']}"] for d in devices]
    await ask(old)
    words = await page.js(f"{dialog}.innerText")
    results["Revoke asks first, names the device, says its sessions end and it is paired again, and opens on Cancel"] = (
        "Revoke Old tablet?" in words and "sessions of Old tablet end at once" in words and "paired again" in words
        and await page.js("document.activeElement.textContent.trim()") == "Cancel")
    await press(page, "Cancel")
    results["Cancel sends nothing, keeps the row and gives the focus back to its button"] = (
        await revokes() == [] and await page.js(rows) == ids and await page.js(f"!{dialog} && document.activeElement === {row(old)}"))

    refused = "the list of phones could not be written"
    await page.js(f"window.__refuse = {q(refused)}")
    await ask(old)
    await confirm()
    await page.until("!!document.querySelector('[data-error=revoke]')", "the refusal")
    await asyncio.sleep(0.5)
    results["a refused revoke keeps the row, shows the daemon's sentence and leaves the button usable and focused"] = (
        await page.js(TEXT("[data-error=revoke]")) == refused and await page.js(rows) == ids and await page.js(f"!{row(old)}.disabled && document.activeElement === {row(old)}"))

    await page.js("window.__refuse = null; window.__revoked = []; window.__hold = new Promise(done => { window.__go = done; }); window.__loaded = true")
    await ask(old)
    await confirm()
    await page.until(f"{row(old)}.disabled", "the revoke running")
    await page.js(f"{row(old)}.click()")
    results["while a revoke runs its button is disabled, the other one is not, and no second question opens"] = await page.js(f"!{dialog} && !{row(new)}.disabled && !document.querySelector('[data-error=revoke]')")
    await page.js("window.__go(); window.__hold = null")
    await page.until("document.querySelectorAll('[data-device]').length === 1", "the row gone")
    left = (await call("GET", "/api/remote", token))["devices"]
    results["confirm calls the device's route once, and the row goes without a reload"] = (
        await revokes() == [f"/api/remote/devices/{old}"] and await page.js(rows) == [new] and [d["id"] for d in left] == [new] and await page.js("window.__loaded === true"))
    results["the page says who was revoked, and the focus is on the next device's button"] = (
        "Revoked Old tablet" in await page.js(PAGE_TEXT + " + document.querySelector('.ui-section-head').innerText") and await page.js(f"document.activeElement === {row(new)}"))

    await ask(new)
    await call("DELETE", f"/api/remote/devices/{new}", token)
    await page.until(f"!{dialog} && !document.querySelector('[data-device]')", "revoked elsewhere")
    results["a device revoked elsewhere takes its question with it, and the empty list says no phone is paired"] = (
        "No phone is paired." in await page.js(PAGE_TEXT) and await revokes() == [f"/api/remote/devices/{old}"])


async def main():
    shutil.rmtree(SHOTS, ignore_errors=True)
    os.makedirs(SHOTS)
    lib.SHOTS = SHOTS
    home = tempfile.mkdtemp(prefix="kagent-remote-web-")
    profile = tempfile.mkdtemp(prefix="kagent-remote-chrome-")
    os.makedirs(f"{home}/config", exist_ok=True)
    device = {"id": "d_1a2b3c4d", "name": "Old tablet", "tlsKey": "t", "stepUpKey": "s", "pairedAt": "2026-12-20T09:00:00Z", "lastSeen": "2026-12-26T18:30:00Z"}
    with open(f"{home}/config/remote-devices.json", "w") as f:
        json.dump({"schemaVersion": 1, "machine": "m_0123456789abcdef", "devices": [device], "revoked": []}, f)
    daemon = chrome = reader = ws = None
    results = {}
    try:
        daemon = subprocess.Popen([f"{lib.ROOT}/target/debug/kagentd", "serve"], env=daemon_lib.test_env(home, PORT), stdout=subprocess.DEVNULL, stderr=open(f"{home}/daemon.log", "wb"))
        token = None
        for _ in range(150):
            try:
                with open(f"{home}/config/token") as f:
                    token = f.read().strip()
                if send("GET", "/api/state", token)[0] == 200:
                    break
            except (OSError, urllib.error.URLError):
                pass
            time.sleep(0.2)
        chrome = subprocess.Popen(["google-chrome", "--headless=new", "--mute-audio", f"--remote-debugging-port={CDP}", f"--user-data-dir={profile}", "--no-first-run", "--disable-gpu",
                                   "--hide-scrollbars", "--window-size=1200,820", "about:blank"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        tab = None
        for _ in range(100):
            try:
                tab = next((t for t in json.loads(urllib.request.urlopen(f"http://127.0.0.1:{CDP}/json").read()) if t["type"] == "page"), None)
            except urllib.error.URLError:
                pass
            if tab:
                break
            time.sleep(0.2)
        ws = await websockets.connect(tab["webSocketDebuggerUrl"], max_size=2**26)
        page = Page(ws)
        reader = asyncio.create_task(page.reader())
        for domain in ("Page", "Runtime", "Log"):
            await page.send(f"{domain}.enable")
        try:
            await checks(page, home, token, results)
            await suggestions(page, home, token, results)
            await revoke(page, token, results)
            # The refusals asked for above are answers with an error status; the browser logs each.
            errors = [e for e in page.errors if not any(f"status of {s}" in e for s in (400, 409))]
            results["no console errors"] = not errors
            if errors:
                print("ERRORS", errors[:5])
        except Exception as e:
            # The tally below still shows which checks ran; this one fails the suite.
            traceback.print_exc()
            results[f"the suite ran to its end (it stopped: {type(e).__name__})"] = False
    finally:
        if reader:
            reader.cancel()
        if ws:
            await ws.close()
        for p in (chrome, daemon):
            if p:
                p.terminate()
                try:
                    p.wait(10)
                except subprocess.TimeoutExpired:
                    p.kill()
                    p.wait()
        shutil.rmtree(profile, ignore_errors=True)
        shutil.rmtree(home, ignore_errors=True)
    return report(results)


sys.exit(asyncio.run(main()))
