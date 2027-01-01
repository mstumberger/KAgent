"""The part of test-seccheck-web.py for security-checks.md section 21: the deep audit of a repository. The model is a small server of
this suite on 127.0.0.1 with fixed answers (never a real model): it names two lines, the second look keeps one, and later it waits so
that Stop can be pressed. It also keeps every request, to see that a secret of the repository is in none."""
import json
import threading
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

DIALOG = "document.querySelector('[role=alertdialog]')"
CLAIM = "The order is <b>read</b> without asking whose it is."


class Reviewer(BaseHTTPRequestHandler):
    """POST /v1/chat/completions as a stream, and the list with its one model."""
    asked = []
    free = threading.Event()

    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path != "/v1/models":
            return self.send_error(404)
        body = json.dumps({"object": "list", "data": [{"id": "reviewer", "object": "model"}]}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0))).decode()
        Reviewer.asked.append(body)
        Reviewer.free.wait(60)
        finding = lambda line, claim: {"file": "readme.txt", "from": line, "to": line, "class": "missing-owner-check", "claim": claim}
        if "prove them wrong" in body:
            answer = {"verdict": "keep", "reason": "no check above"}
        elif "The area: exposed surface" in body:
            answer = {"findings": [finding(1, CLAIM), finding(99, "not there")]}
        else:
            answer = {"findings": []}
        chunk = {"id": "x", "object": "chat.completion.chunk", "choices": [{"index": 0, "delta": {"role": "assistant", "content": json.dumps(answer)}, "finish_reason": "stop"}]}
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Connection", "close")
        self.end_headers()
        try:
            self.wfile.write(f"data: {json.dumps(chunk)}\n\ndata: [DONE]\n\n".encode())
        except OSError:
            pass  # Stop: the daemon hung up


def call(base, token, method, path, body):
    req = urllib.request.Request(base + path, method=method, data=json.dumps(body).encode(), headers={"Authorization": f"Bearer {token}", "Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=10) as r:
        return json.loads(r.read() or b"null")


async def run(page, results, press, mine, base, token, secret):
    box = f"({mine}).querySelector('.sc-audit')"
    switch = f"({box}).querySelector('input[type=checkbox]')"
    says = lambda text: f"({box}).innerText.includes({json.dumps(text)})"
    server = ThreadingHTTPServer(("127.0.0.1", 0), Reviewer)
    server.daemon_threads = True
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        await page.until(f"!!({box})", "the audit box")
        results["the audit box says what it does and its limits"] = await page.js(says("at most 200 model requests and 30 minutes"))
        results["a cloud model is off for a repository"] = not await page.js(f"{switch}.checked")
        await page.js(f"{switch}.click()")
        await page.until(f"!!{DIALOG}", "the question")
        results["sending code to a cloud model asks first and names what goes"] = await page.js(f"{DIALOG}.innerText.includes('provider') && {DIALOG}.innerText.includes('The code of this repository') && {DIALOG}.innerText.includes('No model you have chosen could read it now.')")
        await press(page, DIALOG, "Cancel")
        results["Cancel leaves it off"] = not await page.js(f"{switch}.checked")
        # A model of this suite, on this machine.
        made = call(base, token, "POST", "/api/providers", {"templateId": "custom", "name": "Suite", "baseUrl": f"http://127.0.0.1:{server.server_port}/v1", "apiKey": "none"})
        call(base, token, "POST", f"/api/providers/{made['id']}/fetch-models", {})
        call(base, token, "PUT", f"/api/providers/{made['id']}", {"models": [{"id": "reviewer", "enabled": True}]})
        call(base, token, "PUT", "/api/settings", {"chatModel": f"{made['id']}::reviewer"})
        await page.send("Page.reload")
        await page.until(f"!!({mine}) && !!({box})", "the box again")
        await page.until(says("reviewer (Suite), on this computer or your network."), "the model", 20)
        results["the box names the model and that it is local"] = True
        # The first request waits: the box shows how far it is, and Stop ends it.
        await press(page, box, "Start a deep audit")
        await page.until(says("Reading, area 1 of 5. Model requests used: 1 of 200."), "the progress", 30)
        results["the box shows the area and the requests used"] = True
        results["one Stop while it runs, and no other run can be started"] = await page.js(f"[...({mine}).querySelectorAll('button')].filter(b => b.textContent.startsWith('Stop')).length === 1 && [...({mine}).querySelectorAll('button')].filter(b => b.textContent.startsWith('Run: ')).every(b => b.disabled)")
        await press(page, box, "Stop the audit")
        await page.until(says("Why: stopped"), "stopped", 30)
        Reviewer.free.set()
        await press(page, box, "Start a deep audit")
        found = "[...document.querySelectorAll('.sc-finding')].find(a => a.querySelector('code').textContent === 'readme.txt:1-1')"
        await page.until(f"!!({found})", "the review finding", 60)
        await page.until(says("Ran to the end"), "the end of it")
        results["the note says what was read and dropped"] = await page.js(says("5 of 5 areas read, 6 of at most 200 model requests used")) and await page.js(says("1 kept, 1 dropped"))
        results["the note names the model that read it"] = await page.js(says("read by reviewer (Suite)"))
        results["a review finding has a fixed title and says it was not tested"] = await page.js(f"({found}).querySelector('h4').textContent === 'A record may be reached by someone who does not own it' && ({found}).innerText.includes('Found by review, not tested.')")
        results["the claim is marked as a model's words and is plain text"] = await page.js(f"({found}).querySelector('.sc-claim').textContent === 'Written by a model, not checked: The order is b read /b without asking whose it is.' && !({found}).querySelector('.sc-claim b')")
        results["the secret of the repository is in no request"] = len(Reviewer.asked) == 7 and not any(secret in b for b in Reviewer.asked)
        # The owner allows it, and takes it back.
        await page.js(f"{switch}.click()")
        await page.until(f"!!{DIALOG}", "the question")
        results["the question names the model of the settings and that it can change"] = await page.js(f"{DIALOG}.innerText.includes('The model you have chosen now is reviewer (Suite), on this computer') && {DIALOG}.innerText.includes('the next audit uses the new model')")
        await press(page, DIALOG, "Allow for this repository")
        await page.until(f"{switch}.checked", "allowed")
        await page.send("Page.reload")
        await page.until(f"!!({mine}) && !!({box}) && {switch}.checked", "still allowed")
        results["the switch is kept for this repository"] = True
        await page.until(f"!{switch}.disabled", "free")
        await page.js(f"{switch}.click()")
        await page.until(f"!{switch}.checked && !{DIALOG}", "off again")
        results["switching it off asks nothing"] = True
    finally:
        Reviewer.free.set()
        server.shutdown()
