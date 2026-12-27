"""Voice: the orb and the panel widget (Plasma, not walkable), talk, the spoken yes, speech services, work by voice."""
import asyncio, glob, json, os

from whats_new_live.gemini import FakeLive
from whats_new_live.harness import ROOT, NotLive, check

PLASMOID = f"{ROOT}/plasmoid/org.kde.kagent.voice/contents"


def _qml(name):
    return open(f"{PLASMOID}/{name}").read()


async def plasma_orb(s):
    check('value: "orb"' in _qml("ui/configGeneral.qml") and 'value: "waveform"' in _qml("ui/configGeneral.qml"), "the widget settings offer Orb or Waveform")
    levels = s.api("GET", "/api/voice/levels?since=0")
    check("frames" in levels, "the widget's level feed answers")
    await s.open("/voice", ready=".voice-view, main")
    raise NotLive("needs a running Plasma shell with the widget", "the widget settings offer Orb or Waveform and /api/voice/levels answers; the orb's own rules run in the node test of the gate")


async def plasma_widget(s):
    full, main = _qml("ui/FullView.qml"), _qml("ui/main.qml")
    for word in ('i18n("Listen")', 'i18n("Mute")', 'i18n("Open KAgent")', 'i18n("Stop everything")'):
        check(word in full, f"the popup has {word}")
    check('i18n("KAgent is not running")' in main, "the widget says when KAgent is not running")
    state = s.api("GET", "/api/voice/state")
    check(state.get("running") is False, f"the widget's state route: {state}")
    s.api("POST", "/api/stop-all", {})
    await s.open("/voice", ready=".voice-view, main")
    raise NotLive("needs a running Plasma shell with the widget", "the popup's buttons in its QML, and its state and stop-all routes on the real daemon")


async def talk_page(s, live):
    """The Voice view with Talk pressed and the live model connected."""
    s.api("POST", "/api/stop-all", {})
    await s.open("/voice", ready=".voice-view, main")
    await s.click("Talk", "button", seconds=20)
    await live.connected()
    await s.wait(lambda: live.audio_frames() > 1, "the microphone to reach the model")


async def voice_talk(s):
    s.use_live_model()
    await s.settings("voice")
    await s.sees("live model", "gemini-3.8-live", "puck")
    async with FakeLive() as live:
        await talk_page(s, live)
        voice = json.dumps(live.setups[0])
        check('"Puck"' in voice and "gemini-3.8-live" in voice, "the session is set up with the chosen model and voice")
        check(any("greet" in t.lower() or "hello" in t.lower() or "[SAY]" in t for t in live.said()) or live.said() == [], "what KAgent says first")
        await live.speak("Hello Ana, I am listening.")
        await s.sees("hello ana, i am listening")
        await live.hear("turn the volume down")
        r = await live.call("v1", "settings", {"action": "set", "changes": {"voice.volume": 60}})
        if r.get("status") == "needs_confirmation":
            await live.hear("yes")
            await asyncio.sleep(0.5)
            r = await live.call("v2", "settings", {"action": "set", "changes": {"voice.volume": 60}})
        check(r.get("status") == "ok", f"the volume change was accepted: {r}")
        await live.speak("Done, I am quieter now.")
        await s.sees("turn the volume down", "done, i am quieter now")
        check(s.api("GET", "/api/state")["settings"].get("voice", {}).get("volume") == 60, "the volume setting is 60")
        await s.shot("voice-talk")
        await s.click("Stop talking", "button")
        await s.sees("talk")
    return "Talk opens a session with the chosen voice, the words are on the right, the volume changes by voice, Stop talking ends it"


async def voice_confirm(s):
    s.use_live_model()
    s.api("PUT", "/api/settings", {"toolOverrides": {"system_info": "ask"}})
    try:
        async with FakeLive() as live:
            await talk_page(s, live)
            await live.hear("show me the system information")
            asked = await live.call("c1", "system_info", {})
            check(asked.get("status") == "needs_confirmation" and "say yes" in asked.get("say", "").lower(), f"asked out loud first: {asked}")
            check(not s.api("GET", "/api/state")["pendingApprovals"], "no card for the question said aloud")
            await live.speak(asked["say"])
            await live.hear("yes")
            await asyncio.sleep(0.5)
            ran = await live.call("c2", "system_info", {})
            check(ran.get("status") == "ok", f"after the spoken yes it runs: {ran}")
            await s.sees("say yes")
            await s.click("Stop talking", "button")
    finally:
        s.api("PUT", "/api/settings", {"toolOverrides": {}})
    return "a change asks out loud with no card, and runs after the spoken yes"


async def voice_speech_services(s):
    before = s.api("GET", "/api/state")["settings"].get("voice", {})
    try:
        return await _speech(s)
    finally:
        # Later walks talk through the live model again.
        s.api("PUT", "/api/settings", {"voice": {"engine": before.get("engine", "live"), "sttProvider": "", "ttsProvider": ""}})


async def _speech(s):
    await s.settings("voice")
    await s.click("Pipeline voice", "button")
    await s.sees("pipeline voice")
    await s.click("Groq", "button")
    field = 'input[aria-label="Groq API key"]'
    secret = "gsk_" + "fake" + "0123456789abcdef"
    await s.fill(field, secret)
    await s.page.js(f"(() => {{ const i = document.querySelector({json.dumps(field)}); const box = i.closest('.sp-form'); [...box.querySelectorAll('button')].find(b => /save/i.test(b.textContent)).click(); }})()")
    await s.sees("never shown again")
    await asyncio.sleep(0.8)
    check(secret not in await s.text() and secret not in json.dumps(s.api("GET", "/api/voice/providers")), "the key is not shown again")
    check(secret not in await s.page.js("[...document.querySelectorAll('input')].map(i => i.value).join(' ')"), "the key is not in a field")
    # The local server is the one that can be tested without the outside: it is pointed at the fake.
    for kind, label in (("stt", "Speech to text"), ("tts", "Text to speech")):
        await s.page.js(f"""[...document.querySelector('section[aria-label="{label}"]').querySelectorAll('button')].find(b => b.textContent.includes('A local server')).click()""")
        await s.page.until(f"""!!document.querySelector('input[aria-label="{label} address"]')""", "the address field")
        await s.fill(f'input[aria-label="{label} address"]', s.model.base)
        await s.page.key("Enter", "Enter", 13, text="\r")
        await s.wait(lambda: s.model.base in json.dumps(s.api("GET", "/api/state")["settings"].get("voice", {})), f"the {kind} address to be saved")
    await s.click("Test: record 3 seconds", "button")
    await s.sees("the fake heard you", seconds=25)
    return "pipeline voice, a key stored and never shown, and Test records and shows the words the server heard"


async def voice_ticket(s):
    s.use_live_model()
    repo = s.project()
    async with FakeLive() as live:
        await talk_page(s, live)
        await live.hear("Add this to the to-do list: clean the cache of the demo project.")
        first = await live.call("h1", "hand_off", {"words": "add this to the to-do list clean the cache of the demo project"})
        await live.speak(first.get("say") or "How will we know it worked?")
        await asyncio.sleep(0.3)
        await live.hear("It is under one gigabyte.")
        second = await live.call("h2", "hand_off", {"words": "it is under one gigabyte"})
        await live.speak(second.get("say") or "Added.")
        tickets = await s.wait(lambda: s.api("GET", "/api/tickets").get("tickets"), "a ticket made by voice")
        key = tickets[0]["key"]
        open(s.claude + ".gate", "w").close()
        await s.wait(lambda: any("wrote plan" in t for t in live.results()), "the plan to be told at a pause", 40)
        await s.open(f"/tickets/{key}", ready="main")
        await s.sees("plan", "go")
    check(not s.api("GET", "/api/runs").get("runs"), "no workers started by voice")
    return f"a spoken wish became ticket {key}, the plan was told at a pause and nothing was built"


WALKS = {"plasma-orb": plasma_orb, "plasma-widget": plasma_widget, "voice-talk": voice_talk, "voice-confirm": voice_confirm,
         "voice-speech-services": voice_speech_services, "voice-ticket": voice_ticket}
