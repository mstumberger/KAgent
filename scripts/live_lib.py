"""The ports, the shared record and the fake chat server of the live voice suite (moved from scripts/test-live.py)."""
import asyncio, base64, json, os, struct, threading, urllib.request
from http.server import BaseHTTPRequestHandler

import daemon_lib

# The daemon never runs on the owner's 7878 (daemon_lib.guard): KAGENT_TEST_PORT names its port, the fake Gemini and the fake chat
# server follow it (+100, +101); without it all three are free ports.
_PORT = os.environ.get("KAGENT_TEST_PORT")
DAEMON_PORT = int(_PORT) if _PORT else daemon_lib.free_port()
FAKE_PORT = DAEMON_PORT + 100 if _PORT else daemon_lib.free_port()
CHAT_PORT = DAEMON_PORT + 101 if _PORT else daemon_lib.free_port()
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FIXED = "**Your CPU** is at `42` degrees."  # what the chat model always answers
SPOKEN = "Your CPU is at 42 degrees."  # the same, as speakable makes it
REPORT = "Good morning, Ana. Today, a test of the morning report."  # waits in <data>/calendar-state.json

state = {
    "connections": 0, "setups": [], "recv": [], "tool_responses": {}, "audio_in": 0,
    "script": "legacy", "chat_requests": [], "gate": threading.Event(), "tool_response": None, "response_ids": [],
    "base": "", "token": "", "cmds": None, "agent_token": "", "fake_error": None, "script_done": False, "active": 0,
}


def make_png(path, w=1600, h=900):
    """A picture the size of a monitor: the test never takes a screenshot of the owner's screen."""
    import zlib
    rows = b"".join(b"\x00" + bytes(v for x in range(w) for v in ((x * 7) % 256, (y * 5) % 256, (x + y) % 256)) for y in range(h))
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


def pcm_b64(n=1600, amp=8000):
    return base64.b64encode(b"".join(struct.pack("<h", amp if i % 20 < 10 else -amp) for i in range(n))).decode()


def chunk(delta, finish=None):
    return "data: " + json.dumps({"id": "chatcmpl-fake", "object": "chat.completion.chunk", "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]}) + "\n\n"


def sse(answer):
    """The OpenAI-compatible stream of one answer: `("text", text)` or `("tool", name)`."""
    kind, value = answer
    if kind == "tool":
        call = {"index": 0, "id": "chatcall1", "type": "function", "function": {"name": value, "arguments": "{}"}}
        body = chunk({"role": "assistant", "content": None, "tool_calls": [call]}) + chunk({}, "tool_calls")
    else:
        body = chunk({"role": "assistant", "content": value}) + chunk({}, "stop")
    return body + 'data: {"choices": [], "usage": {"prompt_tokens": 120, "completion_tokens": 9}}\n\ndata: [DONE]\n\n'


def unmerge(messages):
    """The daemon merges neighbouring user messages into one (an owner's message and its notes: local-models.md 13E.5); the fakes read the
    paragraphs as the separate messages they were."""
    out = []
    for m in messages:
        if m.get("role") == "user" and isinstance(m.get("content"), str):
            out += [{**m, "content": p} for p in m["content"].split("\n\n") if p]
        else:
            out.append(m)
    return out


class Chat(BaseHTTPRequestHandler):
    """POST /v1/chat/completions: a fixed answer, a tool call, or an answer that waits."""

    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        messages = unmerge(body.get("messages") or [])
        # The daemon's notes (a user message headed "[note from the daemon"; agent-loop.md H.2a stores one after the owner's message when
        # the owner stopped the work before) are not what the owner said: the answer goes by the last message that is not a note.
        is_note = lambda m: str(m.get("content", "")).startswith("[note from the daemon")
        last = ([m for m in messages if not is_note(m)] or [{}])[-1]
        text = last.get("content") if isinstance(last.get("content"), str) else ""
        notes = [m["content"] for m in messages if is_note(m)]
        state["chat_requests"].append({"role": last.get("role"), "text": text, "notes": notes})
        if last.get("role") == "user" and "slow" in text:
            state["gate"].wait(20)  # released when "stop" was said; a cancelled turn drops the answer
            answer = ("text", "Slow answer.")
        elif last.get("role") == "user" and "card" in text:
            answer = ("tool", "system_info")  # asks for a card (toolOverrides in the test settings)
        else:
            answer = ("text", FIXED)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Connection", "close")
        self.end_headers()
        try:
            self.wfile.write(sse(answer).encode())
            self.wfile.flush()
        except OSError:
            pass  # the turn was cancelled and the daemon hung up
        self.close_connection = True


def api(method, path, body=None):
    req = urllib.request.Request(state["base"] + path, method=method, data=json.dumps(body).encode() if body is not None else None,
                                 headers={"Authorization": f"Bearer {state['token']}", "Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=10) as r:
        raw = r.read()
        return json.loads(raw) if raw else None


async def until(pred, what, seconds=10):
    """Wait for `pred` in the page's events; a wait that ends without it fails, never a silent timeout."""
    try:
        async with asyncio.timeout(seconds):
            while not pred():
                await asyncio.sleep(0.05)
    except TimeoutError:
        raise TimeoutError(f"not ready: {what}") from None


async def wait_api(pred, what, seconds=10):
    """Wait until `GET /api/state` satisfies `pred`."""
    state["step"] = what
    try:
        async with asyncio.timeout(seconds):
            while not pred(await asyncio.to_thread(api, "GET", "/api/state")):
                await asyncio.sleep(0.05)
    except TimeoutError:
        raise TimeoutError(f"not ready: {what}") from None


async def wait_state(pred, what, seconds=10):
    """Wait until the fake's own records satisfy `pred`."""
    state["step"] = what
    try:
        async with asyncio.timeout(seconds):
            while not pred():
                await asyncio.sleep(0.05)
    except TimeoutError:
        raise TimeoutError(f"not ready: {what}") from None
