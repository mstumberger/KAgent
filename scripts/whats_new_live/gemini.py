"""The fake Gemini Live of the walk: the voice model behind the page's Talk. It reuses the messages of the voice suite
(scripts/live_gemini.py); the walk says what the model hears, says and calls, and reads what the daemon sends it."""
import asyncio, json

import websockets

from live_gemini import call, done, hear, is_say, send, speak
from whats_new_live.harness import GEMINI_PORT, Failed


class FakeLive:
    def __init__(self):
        self.got, self.ws, self.responses, self.setups = [], None, {}, []

    async def __aenter__(self):
        self.server = await websockets.serve(self._serve, "127.0.0.1", GEMINI_PORT)
        return self

    async def __aexit__(self, *exc):
        self.server.close()
        await self.server.wait_closed()

    async def _serve(self, ws):
        self.setups.append(json.loads(await ws.recv()))
        await send(ws, {"setupComplete": {}})
        self.ws = ws
        try:
            async for raw in ws:
                m = json.loads(raw)
                self.got.append(m)
                for r in m.get("toolResponse", {}).get("functionResponses", []):
                    self.responses[r["id"]] = r["response"]["result"]
        except websockets.ConnectionClosed:
            pass
        finally:
            if self.ws is ws:
                self.ws = None

    async def wait(self, pred, what, seconds=20):
        for _ in range(int(seconds * 10)):
            v = pred()
            if v:
                return v
            await asyncio.sleep(0.1)
        raise Failed(f"timeout: {what}")

    async def connected(self):
        await self.wait(lambda: self.ws, "the daemon to connect to the live model")

    async def hear(self, text):
        await hear(self.ws, text)

    async def speak(self, text):
        await speak(self.ws, text)

    async def done(self):
        await done(self.ws)

    async def call(self, call_id, name, args):
        """A function call of the live model; gives the daemon's answer."""
        await call(self.ws, call_id, name, args)
        await self.wait(lambda: call_id in self.responses, f"the answer of {name}")
        return self.responses[call_id]

    def audio_frames(self):
        return sum(1 for m in self.got if "audio" in m.get("realtimeInput", {}) or "mediaChunks" in m.get("realtimeInput", {}))

    def results(self):
        """The text turns the daemon sent with the outcome of work (factory.md section 6)."""
        return [p["text"] for m in self.got for t in m.get("clientContent", {}).get("turns", []) for p in t.get("parts", []) if p.get("text", "").startswith("[result of ")]

    def said(self):
        """The [SAY] texts the daemon asked the model to say."""
        return [p["text"] for m in self.got if is_say(m) for t in m["clientContent"]["turns"] for p in t["parts"]]
