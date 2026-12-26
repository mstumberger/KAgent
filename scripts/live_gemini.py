"""The fake Gemini of the live voice suite: what the server says and receives, and its scripts (moved from scripts/test-live.py)."""
import asyncio, json

import websockets

from live_lib import SPOKEN, state, api, until, wait_api, wait_state, pcm_b64
from live_page import client_content


# ---- the fake Gemini: what the server says and receives

async def send(ws, obj):
    await ws.send(json.dumps(obj).encode())


def received(m):
    """Keep what the fake was sent: every tool response by id."""
    for r in m.get("toolResponse", {}).get("functionResponses", []):
        state["tool_responses"][r["id"]] = r["response"]["result"]
        state["response_ids"].append(r["id"])
    return m


async def next_message(ws, got):
    m = received(json.loads(await ws.recv()))
    got.append(m)
    return m


async def until_message(ws, got, pred, what, seconds=10):
    """Receive until a message satisfies `pred`."""
    state["step"] = what
    try:
        async with asyncio.timeout(seconds):
            while not pred(await next_message(ws, got)):
                pass
    except TimeoutError:
        raise TimeoutError(f"not ready: {what}") from None


async def audio_then(ws, got):
    """Wait for two frames of mic audio."""
    while state["audio_in"] < 2:
        if "realtimeInput" in await next_message(ws, got):
            state["audio_in"] += 1


async def hear(ws, text):
    await send(ws, {"serverContent": {"inputTranscription": {"text": text}}})


async def call(ws, call_id, name, args):
    await send(ws, {"toolCall": {"functionCalls": [{"id": call_id, "name": name, "args": args}]}})


async def speak(ws, text):
    await send(ws, {"serverContent": {"modelTurn": {"parts": [{"inlineData": {"mimeType": "audio/pcm;rate=24000", "data": pcm_b64()}}]},
                                      "outputTranscription": {"text": text}, "turnComplete": True}})


async def done(ws):
    await send(ws, {"serverContent": {"turnComplete": True}})


def response(call_id):
    return lambda m: any(r["id"] == call_id for r in m.get("toolResponse", {}).get("functionResponses", []))


def is_say(m):
    turns = m.get("clientContent", {}).get("turns", [])
    return any(p.get("text", "").startswith("[SAY] ") for t in turns for p in t.get("parts", []))


async def legacy(ws, conn, got):
    """live mode: a tool call by the live model, a roll, typed input."""
    if conn == 1:
        await audio_then(ws, got)
        await hear(ws, "what system am I running")
        await call(ws, "t1", "system_info", {})  # group system: one of the default voice groups
        state["tool_response"] = await until_message(ws, got, lambda m: "toolResponse" in m, "the tool response of system_info")
        await speak(ws, "You are running Linux.")
        await send(ws, {"sessionResumptionUpdate": {"newHandle": "H1", "resumable": True}})
        await asyncio.sleep(0.2)
        await send(ws, {"goAway": {"timeLeft": "1s"}})
        await asyncio.sleep(0.5)
        await ws.close()
    else:
        async for raw in ws:
            m = received(json.loads(raw))
            got.append(m)
            if m.get("clientContent", {}).get("turnComplete"):  # the context frame does not complete a turn
                await send(ws, {"serverContent": {"outputTranscription": {"text": "Typed answer."}, "turnComplete": True}})


async def routed(ws, conn, got):
    """routed mode: think, stop, a card answered by voice, barge-in."""
    await audio_then(ws, got)
    # 1. A question: the brain answers and the live model reads it.
    await hear(ws, "what is my CPU temperature")
    await call(ws, "k1", "think", {"text": "what is my cpu temperature"})
    await until_message(ws, got, response("k1"), "the answer of think k1")
    await speak(ws, SPOKEN)
    # 2. A question that takes a while, then "stop" while the brain thinks.
    state["gate"].clear()
    await hear(ws, "tell me a slow story")
    await call(ws, "k2", "think", {"text": "tell me a slow story"})
    await wait_state(lambda: any("slow" in r["text"] for r in state["chat_requests"]), "the slow chat request")
    await call(ws, "k3", "think", {"text": "stop"})
    await until_message(ws, got, response("k3"), "the answer of the stop call")
    state["gate"].set()
    await until_message(ws, got, response("k2"), "the answer of the cancelled call")
    await done(ws)
    # 3. A pending card, answered through the think call.
    await call(ws, "k4", "think", {"text": "show me a card"})
    await wait_state(lambda: any("card" in r["text"] for r in state["chat_requests"]), "the chat request that calls the tool")
    await wait_api(lambda s: s["pendingApprovals"], "the approval card of system_info")
    await call(ws, "k5", "think", {"text": "no"})
    await until_message(ws, got, response("k5"), "the answer of think k5")
    await until_message(ws, got, response("k4"), "the answer of think k4")
    await done(ws)
    # 3b. A pending card, answered from the transcript: the think call for the same words is not a request.
    await call(ws, "k7", "think", {"text": "show me a card again"})
    await wait_state(lambda: sum("card" in r["text"] for r in state["chat_requests"]) >= 2, "the second chat request that calls the tool")
    await wait_api(lambda s: s["pendingApprovals"], "the second approval card")
    await hear(ws, "no")
    await asyncio.sleep(0.2)
    await call(ws, "k8", "think", {"text": "no"})
    # Either answer may come first.
    await until_message(ws, got, lambda m: "k7" in state["tool_responses"] and "k8" in state["tool_responses"], "the answers of think k7 and k8")
    await done(ws)
    # 4. Barge-in: the server cancels the call; the brain turn goes on and its reply comes as text.
    await call(ws, "k6", "think", {"text": "what is my GPU temperature"})
    await send(ws, {"toolCallCancellation": {"ids": ["k6"]}})
    await until_message(ws, got, is_say, "the [SAY] text turn")


async def confirm_by_voice(ws, conn, got):
    """live mode (voice.md section 12): a call that needs approval is asked out loud first,
    raises no card, and runs after the owner's spoken yes, its card answered by voice."""
    await call(ws, "c4", "system_info", {})
    await until_message(ws, got, response("c4"), "the needs_confirmation answer of c4")
    state["cards_after_c4"] = len(api("GET", "/api/state")["pendingApprovals"])
    await hear(ws, "yes")
    await asyncio.sleep(0.3)
    await call(ws, "c5", "system_info", {})
    await until_message(ws, got, response("c5"), "the result of c5")
    await asyncio.sleep(0.3)


async def noise(ws, conn, got):
    """live mode (voice.md section 13): a changing call after only a noise fragment is asked out loud; after speech it runs."""
    await hear(ws, "Ya es tarde.")
    await call(ws, "n1", "tasks", {"action": "delete", "id": "none"})
    await until_message(ws, got, response("n1"), "the question of n1")
    state["cards_after_n1"] = len(api("GET", "/api/state")["pendingApprovals"])
    await done(ws)  # the turn is over: the next words are a new turn
    await hear(ws, "Delete that task please.")
    await call(ws, "n2", "tasks", {"action": "delete", "id": "none"})
    await until_message(ws, got, response("n2"), "the answer of n2")


async def handoff(ws, conn, got):
    """live mode (factory.md section 4): the live model's agent_run is refused naming hand_off; hand_off asks what is missing
    and makes one ready ticket from the owner's own words."""
    await hear(ws, "Add this to the to-do list: clean the cache on this computer.")
    await call(ws, "h1", "agent_run", {"task": "clean the cache", "profile": "local"})
    await until_message(ws, got, response("h1"), "the refusal of agent_run")
    await call(ws, "h2", "hand_off", {"words": "add this to the to-do list clean the cache on this computer"})
    await until_message(ws, got, response("h2"), "the question of hand_off")
    await speak(ws, "How will we know it worked?")  # the turn ends: the wish is stored
    await asyncio.sleep(0.3)
    await hear(ws, "It is under one gigabyte.")
    await call(ws, "h3", "hand_off", {"words": "it is under one gigabyte"})
    await until_message(ws, got, response("h3"), "the ticket of hand_off")
    await speak(ws, "Added.")


async def look(ws, conn, got):
    """live mode (vision.md section 3): the first look is asked out loud, the yes covers the later ones."""
    # 1. The model calls `screen`: nothing is captured, the owner is asked.
    await call(ws, "l1", "screen", {})
    await until_message(ws, got, response("l1"), "the question of l1")
    state["frames_after_l1"] = sum(1 for m in got if "video" in m.get("realtimeInput", {}))
    # 2. The owner says yes; the model calls again with the same arguments: one frame, then the answer.
    await hear(ws, "yes")
    await asyncio.sleep(0.3)
    await call(ws, "l2", "screen", {})
    await until_message(ws, got, response("l2"), "the answer of l2")
    # 3. Another look of the session (the monitor): no question.
    await call(ws, "l3", "screen", {"target": "monitor"})
    await until_message(ws, got, response("l3"), "the answer of l3")
    # 4. A locked screen: refused, no frame.
    state["lock"]()
    await call(ws, "l4", "screen", {})
    await until_message(ws, got, response("l4"), "the answer of l4")
    state["frames_total"] = sum(1 for m in got if "video" in m.get("realtimeInput", {}))


async def quiet(ws, conn, got):
    """Nothing is said: the test reads the setup and stops."""


async def voiceroll(ws, conn, got):
    """voice-control.md section 2: the voice is changed in settings; at the next turnComplete the connection rolls."""
    if conn == 1:
        await audio_then(ws, got)
        await send(ws, {"sessionResumptionUpdate": {"newHandle": "H2", "resumable": True}})
        await until(lambda: state.get("voice_put"), "the test to change the voice")
        await speak(ws, "The voice changes after this sentence.")
        await asyncio.sleep(2)  # the daemon closes this connection to roll it
    else:
        async for raw in ws:
            got.append(received(json.loads(raw)))


async def model_audio(ws, _text=None):
    """Audio of the model with no turnComplete: a turn that goes on."""
    await send(ws, {"serverContent": {"modelTurn": {"parts": [{"inlineData": {"mimeType": "audio/pcm;rate=24000", "data": pcm_b64()}}]}}})


async def announce(ws, conn, got):
    """live mode (voice.md section 12, 2026-11-29): the browser side drives; this side relays what it is told to say and records what it is
    sent. A [SAY] turn is read back as the real model does (audio, then turnComplete) unless `say_back` is off."""
    async def reader():
        async for raw in ws:
            m = received(json.loads(raw))
            got.append(m)
            if is_say(m) and m["clientContent"].get("turnComplete") and state.get("say_back", True):
                await speak(ws, client_content([m])[0][len("[SAY] "):])

    rt = asyncio.create_task(reader())
    try:
        while True:
            kind, text = await state["cmds"].get()
            if kind == "end":
                break
            if kind == "set":
                state[text[0]] = text[1]
                continue
            await {"hear": hear, "speak": speak, "audio": model_audio, "done": lambda w, _t: done(w),
                   "interrupted": lambda w, _t: send(w, {"serverContent": {"interrupted": True}})}[kind](ws, text)
    finally:
        rt.cancel()
        await asyncio.gather(rt, return_exceptions=True)  # the loop that follows reads the socket: no two readers


SCRIPTS = {"announce": announce, "handoff": handoff, "look": look, "voiceroll": voiceroll, "legacy": legacy, "routed": routed, "confirm": confirm_by_voice, "noise": noise, "auto": quiet, "nochat": quiet}


async def fake_gemini(ws):
    state["connections"] += 1
    conn = state["connections"]
    state["active"] += 1
    state["setups"].append(json.loads(await ws.recv()))  # Gemini sends binary frames
    await send(ws, {"setupComplete": {}})
    try:
        await SCRIPTS[state["script"]](ws, conn, state["recv"])
        state["script_done"] = True
        async for _ in ws:  # the script is over: the connection stays until the daemon closes it (the browser stopped)
            pass
    except websockets.ConnectionClosed:
        pass  # the test closed the browser socket: the daemon closed this one
    except Exception as e:  # reported by the scenario: a script that stops early must not pass silently
        state["fake_error"] = f"{state['script']}: {type(e).__name__}: {e}"
    finally:
        state["active"] -= 1
