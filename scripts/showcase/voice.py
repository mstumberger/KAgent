"""Showcase scenes of the area Voice: a spoken conversation and the speech services of Settings -> Voice."""
import json
import picker_web_lib as lib
from showcase import borrow, scene

speech, SPEECH_ROUTES = borrow("test-speech-web.py")
AT = "2026-12-22T09:{:02d}:00Z"

TALK = [
    {"role": "user", "content": "How full is the disk?", "via": "voice"},
    {"role": "assistant", "content": "The root disk is 93 percent full. Docker images take most of it, 41 gigabytes."},
    {"role": "user", "content": "Show me what a prune would remove.", "via": "voice"},
    {"role": "assistant", "content": "Eleven unused images, about 18 gigabytes. Nothing is removed until you say yes."},
    {"role": "user", "content": "And turn the volume down a little.", "via": "voice"},
    {"role": "assistant", "content": "Done, the volume is at 40 percent."},
]
SESSIONS = {"s1": {"title": "Free the disk", "updatedAt": AT.format(5)}, "s2": {"title": "Why is the fan loud", "updatedAt": AT.format(1)}}
SPEECH = {"voice": {"engine": "pipeline", "sttProvider": "groq", "sttModel": "whisper-large-v3-turbo", "ttsProvider": "openai", "ttsModel": "tts-1", "ttsVoice": "alloy"}}


def keys():
    speech.STATE.update(keys={"groq", "openai"}, fail=None, local={}, gets=0)


async def to_speech(page):
    await page.until(f"!!{speech.BLOCK('stt')} && {speech.BLOCK('stt')}.textContent.includes('speech-to-text is set: Groq')", "the Speech card, set")
    await page.js(f"{speech.BLOCK('stt')}.scrollIntoView({{block: 'start'}})")
    await page.js(f"[...{speech.BLOCK('stt')}.querySelectorAll('button')].find(b => b.textContent.startsWith('Test')).click()")
    await page.until(f"{speech.BLOCK('stt')}.textContent.includes('Heard')", "the Test heard the microphone", seconds=15)
    await page.js(f"[...{speech.BLOCK('stt')}.querySelectorAll('*')].filter(e => e.children.length === 0 && e.textContent.includes('Heard')).pop()?.scrollIntoView({{block: 'start'}})")
    await page.js("document.querySelector('.ui-section-scroll').scrollBy(0, -260)")


SCENES = [
    scene("voice-talk-1", "Nothing is removed until you say yes", hash="&view=voice", ready=".voice-stage", sessions=SESSIONS, messages={"s1": TALK}),
    scene("voice-speech-services-1", "Heard", hash="&view=settings&section=voice", ready=".ui-section-scroll", before=keys, after=to_speech,
          handlers=SPEECH_ROUTES, settings=SPEECH),
]
