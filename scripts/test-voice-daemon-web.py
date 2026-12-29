#!/usr/bin/env python3
"""Voice audio in the daemon (voice-audio.md sections 7 and 8) in headless Chrome against a mocked API, with a fake microphone device.

The mock and the page driver are picker_web_lib.py (run it with KAGENT_TEST_STUB=1 for the stand-in, or against a built test daemon); this
suite adds the routes of the daemon's audio. Checks: with `voice.audio` = `daemon` the page never asks for the microphone (a spy on
getUserMedia), Listen posts /api/voice/start once and shows what the daemon says (status, transcript, timing, the echo note) from
`voiceFrame` events, Stop posts /api/voice/stop, a session of the tray with the window open shows too; with `page` nothing changes (the
microphone is opened, nothing is posted); the card "Audio" of Settings -> Voice saves its four keys and lists the devices; the orb takes
its colours from the skin in every state (orb_colour_web.py). Screenshots go
to the temporary folder. Run from the repo root after a fresh `pnpm build` in web/ (KAGENT_DIST=<dir> names a build elsewhere)."""
import tempfile
import asyncio, json, sys
import picker_web_lib as lib
from picker_web_lib import Env, FAKE_LIVE, calls, report
from orb_colour_web import orb_colours

SHOTS = tempfile.gettempdir() + "/kagent-voice-daemon-shots"
STATE = {"running": False, "starts": 0, "levels": None, "seq": 0}
SENTENCE = "Echo cancellation is on."


def route(method, path, body):
    """The daemon's audio: start, stop, mute, state, devices and the levels hub (`GET /api/voice/levels`)."""
    if path == "/api/ui/ready" and method == "POST":
        return 200, {"ok": True}
    if path == "/api/voice/start" and method == "POST":
        STATE["starts"] += 1
        STATE["running"] = True
        lib.CALLS.append(f"POST {path} {json.dumps(body)}")
        return 200, {"session": "sd1", "audio": "daemon", "echo": "cancel", "detail": SENTENCE}
    if path == "/api/voice/stop" and method == "POST":
        STATE["running"] = False
        lib.CALLS.append(f"POST {path}")
        return 200, {}
    if path == "/api/voice/mute" and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body)}")
        return 200, {}
    if path == "/api/voice/state" and method == "GET":
        return 200, {"running": STATE["running"], "session": "sd1" if STATE["running"] else None, "muted": False, "echo": "cancel", "detail": SENTENCE}
    if path == "/api/voice/devices" and method == "GET":
        return 200, {"mics": [{"name": "alsa_input.usb-Mic.analog-stereo"}, {"name": "bluez_input.AA_BB.0"}], "speakers": [{"name": "alsa_output.pci.analog-stereo"}]}
    if path == "/api/voice/levels" and method == "GET":
        # STATE["levels"] is the fake microphone ("user") or answer ("assistant") the daemon hears.
        STATE["seq"] += 1
        frames = [{"seq": STATE["seq"], "who": STATE["levels"], "bands": [0.8] * 16}] if STATE["levels"] else []
        return 200, {"seq": STATE["seq"], "state": "idle", "detail": "", "bands": 16, "frames": frames}
    return None


lib.ROUTES.append(route)
MIC_COUNT = "window.__mic = 0; if (navigator.mediaDevices) (() => { const real = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices); navigator.mediaDevices.getUserMedia = (c) => { window.__mic++; return real(c); }; })();"
ROW = lambda label: f"[...document.querySelectorAll('.ui-row')].find(r => r.querySelector('.ui-row-label').textContent === {json.dumps(label)})"
TALK = "document.querySelector('button.big')"


def set_voice(**kw):
    lib.daemon("PUT", "/api/settings", {"voice": kw})


def saved():
    return (json.loads(lib.daemon("GET", "/api/state")[1])["settings"].get("voice") or {})


def emit(frame, session="sd1"):
    return f"window.__emit({json.dumps({'type': 'voiceFrame', 'sessionId': session, 'frame': frame})})"


async def daemon_mode(env, results):
    page = env.page
    await env.size(1200, 820)
    set_voice(audio="daemon", engine="pipeline")
    STATE.update(running=False, starts=0)
    await env.open("dark", hash="&view=voice", ready=".voice-stage", init=FAKE_LIVE + MIC_COUNT, sessions={"sd1": {}})
    await page.until(f"!!{TALK}", "the Talk button")
    await page.js(f"{TALK}.click()")
    await page.until("document.body.textContent.includes('The microphone and the speaker are KAgent')", "the daemon's session shown")
    results["daemon mode: Listen posts /api/voice/start once, with the conversation if one is open"] = len([c for c in calls() if c.startswith("POST /api/voice/start")]) == 1
    results["daemon mode: the page never asks for the microphone"] = await page.js("window.__mic === 0")
    results["daemon mode: the echo note of the daemon is on the page"] = await page.js(f"document.body.textContent.includes({json.dumps(SENTENCE)})")
    await page.js(emit({"type": "status", "status": "live", "detail": ""}))
    await page.until("document.querySelector('.voice-status') && document.querySelector('.voice-status').textContent.includes('Listening')", "status live from a voiceFrame")
    await page.js(emit({"type": "transcript", "who": "user", "text": "hello from the daemon"}))
    await page.until("document.body.textContent.includes('hello from the daemon')", "the transcript of a voiceFrame")
    await page.js(emit({"type": "timing", "sttMs": 120, "brainMs": 900, "ttsMs": 300, "totalMs": 1320}))
    await page.js(emit({"type": "engine", "engine": "pipeline", "stt": "x / y", "tts": "p / q"}))
    await page.until("document.body.textContent.includes('1.3 s to the first sound') || !!document.querySelector('.voice-details')", "timing shown")
    await page.shot("daemon-live")
    results["daemon mode: the Stop button is shown while it runs"] = await page.js(f"{TALK}.textContent.includes('Stop talking')")
    await page.js(f"{TALK}.click()")
    for _ in range(50):
        if any(c.startswith("POST /api/voice/stop") for c in calls()):
            break
        await asyncio.sleep(0.1)
    results["daemon mode: Stop posts /api/voice/stop"] = any(c.startswith("POST /api/voice/stop") for c in calls())
    await page.js(emit({"type": "status", "status": "idle", "detail": ""}))
    await page.until(f"{TALK}.textContent.includes('Talk') && !{TALK}.textContent.includes('Stop')", "idle again")
    results["daemon mode: still no microphone after a whole session"] = await page.js("window.__mic === 0")
    # A session the tray started with no page: the page learns it from the state it reads at load.
    STATE["running"] = True
    await env.open("dark", hash="&view=voice", ready=".voice-stage", init=FAKE_LIVE + MIC_COUNT, sessions={"sd1": {}})
    await page.until("document.body.textContent.includes('The microphone and the speaker are KAgent')", "a session of the tray shows at load")
    results["daemon mode: a session started elsewhere shows at load, and the page still opens no microphone"] = await page.js("window.__mic === 0")
    await page.shot("daemon-from-tray")
    STATE["running"] = False


async def page_mode(env, results):
    page = env.page
    set_voice(audio="page", engine="live", )
    STATE.update(running=False, starts=0)
    lib.CALLS.clear()
    await env.open("dark", hash="&view=voice", ready=".voice-stage", init=FAKE_LIVE + MIC_COUNT, sessions={"sd1": {}})
    await page.until(f"!!{TALK}", "the Talk button")
    # The live engine needs a live model to be allowed; the stand-in has none, so the button is disabled unless one is set.
    lib.daemon("PUT", "/api/settings", {"liveModel": "gemini::models/gemini-3.8-live"})
    await env.open("dark", hash="&view=voice", ready=".voice-stage", init=FAKE_LIVE + MIC_COUNT, sessions={"sd1": {}})
    await page.until(f"!!{TALK} && !{TALK}.disabled", "Talk enabled")
    await page.js(f"{TALK}.click()")
    for _ in range(50):
        if await page.js("window.__mic >= 1"):
            break
        await asyncio.sleep(0.1)
    results["page mode: the page opens the microphone as before"] = await page.js("window.__mic >= 1")
    results["page mode: nothing is posted to /api/voice/start"] = not any(c.startswith("POST /api/voice/start") for c in calls())


async def card(env, results, w, h):
    page = env.page
    t = f"{w}x{h}"
    await env.size(w, h)
    set_voice(audio="page", micDevice="", speakerDevice="", echoCancel=True)
    await env.open("dark", ready=".ui-section-scroll", hash="&view=settings&section=voice-audio")
    await page.until("[...document.querySelectorAll('[aria-label=Audio] button')].length === 2", "the card Audio")
    radios = "[...document.querySelectorAll('[aria-label=Audio] button')]"
    results[f"{t}: the card has the two places and the window is the default"] = await page.js(f"{radios}[0].getAttribute('aria-checked') === 'true' && {radios}[1].getAttribute('aria-checked') === 'false' && {radios}[1].textContent.includes('not yet verified')")
    results[f"{t}: no device is offered while the audio is the window's"] = await page.js(f"!{ROW('Microphone')} && !{ROW('Echo cancellation')}")
    await page.js(f"{radios}[1].click()")
    await page.until(f"!!{ROW('Microphone')}", "the devices after switching to KAgent")
    results[f"{t}: switching to KAgent is saved as voice.audio = daemon"] = saved().get("audio") == "daemon"
    trigger = lambda label: f"{ROW(label)}.querySelector('.dd-trigger')"
    options = "[...document.querySelectorAll('[role=option]')].map(o => o.textContent.trim())"
    await page.js(f"{trigger('Speaker')}.dispatchEvent(new MouseEvent('click', {{bubbles: true, detail: 1}}))")
    await page.until(f"{options}.length > 1", "the speakers")  # the row shows before the devices are read
    results[f"{t}: the speakers of the daemon are listed"] = await page.js(f"JSON.stringify({options}) === JSON.stringify(['(default)', 'alsa_output.pci.analog-stereo'])")
    await page.js("document.querySelector('[role=option]').click()")
    await page.js(f"{trigger('Microphone')}.dispatchEvent(new MouseEvent('click', {{bubbles: true, detail: 1}}))")
    await page.until(f"{options}.length > 1", "the microphones")
    results[f"{t}: the microphones of the daemon are listed"] = await page.js(f"JSON.stringify({options}) === JSON.stringify(['(default)', 'alsa_input.usb-Mic.analog-stereo', 'bluez_input.AA_BB.0'])")
    await page.shot(f"card-{w}")
    await page.js("[...document.querySelectorAll('[role=option]')].find(o => o.textContent.trim() === 'bluez_input.AA_BB.0').click()")
    for _ in range(50):
        if saved().get("micDevice") == "bluez_input.AA_BB.0":
            break
        await asyncio.sleep(0.1)
    results[f"{t}: the microphone picked is saved"] = saved().get("micDevice") == "bluez_input.AA_BB.0"
    await page.js(f"{ROW('Echo cancellation')}.querySelector('input[type=checkbox]').click()")
    for _ in range(50):
        if saved().get("echoCancel") is False:
            break
        await asyncio.sleep(0.1)
    results[f"{t}: echo cancellation off is saved"] = saved().get("echoCancel") is False
    await page.js(f"{radios}[0].click()")
    for _ in range(50):
        if saved().get("audio") == "page":
            break
        await asyncio.sleep(0.1)
    await page.until(f"!{ROW('Microphone')}", "the devices go away")
    results[f"{t}: back to the window is saved and the devices go away"] = saved().get("audio") == "page" and await page.js(f"!{ROW('Microphone')}")


async def main():
    results = {}
    async with Env("kagent-voice-daemon", SHOTS) as env:
        await daemon_mode(env, results)
        await page_mode(env, results)
        await card(env, results, 1200, 820)
        await card(env, results, 700, 500)
        await orb_colours(env, results, STATE, set_voice, FAKE_LIVE + MIC_COUNT)
        results["no console errors"] = not env.page.errors
        if env.page.errors:
            print("ERRORS", env.page.errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
