"""The scripted model of the live walk: an OpenAI-compatible provider on loopback. A walk registers what the model says to a message
that holds a key word, as text or as one tool call followed by a text; everything else gets a fixed answer. Every request is kept."""
import base64, json, struct, threading, zlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from live_lib import chunk

DEFAULT = "The fake model answers."


def _wav(seconds=0.3, rate=24000):
    """A short silent WAV: what the fake speech server says."""
    n = int(seconds * rate)
    head = b"RIFF" + struct.pack("<I", 36 + 2 * n) + b"WAVEfmt " + struct.pack("<IHHIIHH", 16, 1, 1, rate, rate * 2, 2, 16) + b"data" + struct.pack("<I", 2 * n)
    return head + bytes(2 * n)


WAV = _wav()


def _png(w=64, h=64):
    row = b"".join(b"\x00" + bytes(v for x in range(w) for v in (x * 4 % 256, y * 4 % 256, 128)) for y in range(h))
    part = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    return base64.b64encode(b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + part(b"IDAT", zlib.compress(row)) + part(b"IEND", b"")).decode()


PNG = _png()


def _text(content):
    if isinstance(content, str):
        return content
    return " ".join(p.get("text", "") for p in content or [] if isinstance(p, dict))


class FakeModel:
    def __init__(self, port):
        self.port, self.base = port, f"http://127.0.0.1:{port}/v1"
        self.rules, self.requests, self.hooks = [], [], []
        self.images, self.out_of_quota = [], set()
        self.props = {"default_generation_settings": {"n_ctx": 65536}, "chat_template_caps": {"reasoning_effort_levels": ["low", "high", "xhigh"]}}
        self.server = ThreadingHTTPServer(("127.0.0.1", port), _handler(self))
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def close(self):
        self.server.shutdown()
        self.server.server_close()

    def say(self, key, text):
        """A message that holds `key` is answered with `text`."""
        self.rules.insert(0, (key, [("text", text)]))

    def tool(self, key, name, args, then="Done."):
        """A message that holds `key` calls the tool `name` with `args`; after its result the answer is `then`."""
        self.rules.insert(0, (key, [("tool", name, args), ("text", then)]))

    def tools(self, key, calls, then="Done."):
        self.rules.insert(0, (key, [("tool", n, a) for n, a in calls] + [("text", then)]))

    def answer(self, body):
        for hook in self.hooks:
            got = hook(body)
            if got:
                return got
        messages = body.get("messages") or []
        # The last message of the owner that is not a note of the daemon, and how many tool results came after it.
        results, said = 0, ""
        for m in reversed(messages):
            if m.get("role") == "tool":
                results += 1
            elif m.get("role") == "user":
                t = _text(m.get("content"))
                if t.startswith("[note from the daemon"):
                    continue
                said = t
                break
        for key, steps in self.rules:
            if key in said:
                return steps[min(results, len(steps) - 1)]
        return ("text", DEFAULT)

    def seen(self, key):
        """The requests whose messages hold `key` anywhere."""
        return [r for r in self.requests if key in json.dumps(r, ensure_ascii=False)]


def _sse(answer, n):
    if answer[0] == "tool":
        call = {"index": 0, "id": f"call{n}", "type": "function", "function": {"name": answer[1], "arguments": json.dumps(answer[2])}}
        body = chunk({"role": "assistant", "content": None, "tool_calls": [call]}) + chunk({}, "tool_calls")
    else:
        body = chunk({"role": "assistant", "content": answer[1]}) + chunk({}, "stop")
    return body + 'data: {"choices": [], "usage": {"prompt_tokens": 1200, "completion_tokens": 30}}\n\ndata: [DONE]\n\n'


def _handler(fake):
    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, *a):
            pass

        def reply(self, status, ctype, data):
            self.send_response(status)
            self.send_header("Content-Type", ctype)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            if self.path.split("?")[0].endswith("/props"):
                return self.reply(200, "application/json", json.dumps(fake.props).encode())
            if self.path.rstrip("/").endswith("/models"):
                data = {"object": "list", "data": [{"id": m, "object": "model", "owned_by": "fake"} for m in ("fake-chat", "fake-second", "fake-third")]}
                return self.reply(200, "application/json", json.dumps(data).encode())
            self.reply(404, "application/json", b"{}")

        def do_POST(self):
            raw = self.rfile.read(int(self.headers.get("Content-Length", 0)))
            if self.path.endswith("/audio/transcriptions"):
                return self.reply(200, "application/json", json.dumps({"text": "the fake heard you", "language": "en"}).encode())
            if self.path.endswith("/audio/speech"):
                return self.reply(200, "audio/wav", WAV)
            body = json.loads(raw or b"{}")
            if self.path.endswith("/images/generations"):
                fake.images.append(body)
                return self.reply(200, "application/json", json.dumps({"data": [{"b64_json": PNG}] * int(body.get("n") or 1)}).encode())
            if not self.path.rstrip("/").endswith("/chat/completions"):
                return self.reply(404, "application/json", b"{}")
            fake.requests.append(body)
            if body.get("model") in fake.out_of_quota:
                return self.reply(429, "application/json", json.dumps({"error": {"message": "quota exceeded", "type": "insufficient_quota", "code": "insufficient_quota"}}).encode())
            answer = fake.answer(body)
            stream = _sse(answer, len(fake.requests))
            try:
                if body.get("stream"):
                    return self.reply(200, "text/event-stream", stream.encode())
                message = {"role": "assistant", "content": answer[1] if answer[0] == "text" else None}
                if answer[0] == "tool":
                    message["tool_calls"] = [{"id": "c0", "type": "function", "function": {"name": answer[1], "arguments": json.dumps(answer[2])}}]
                data = {"id": "x", "object": "chat.completion", "choices": [{"index": 0, "message": message, "finish_reason": "stop"}], "usage": {"prompt_tokens": 1200, "completion_tokens": 30}}
                self.reply(200, "application/json", json.dumps(data).encode())
            except OSError:
                pass

    return Handler
