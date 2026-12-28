#!/usr/bin/env python3
"""End-to-end test of pipeline voice (voice.md section 15), without a microphone, a speaker, a speech provider or a chat model of anyone's.

Starts a fake OpenAI-compatible speech server (speech to text and text to speech, on loopback) and a fake OpenAI-compatible chat model, runs
kagentd against both under a temporary KAGENT_HOME with `voice.engine` `pipeline`, and drives /live like the page does: the fake microphone
is 16 kHz PCM16 frames (a loud square wave for speech, zeros for silence), the fake speaker is whatever the daemon sends back.

Checks: the missing parts are named; an utterance becomes a Brain turn and a spoken answer (audio, its timing, turnComplete); the first
sentence is spoken while the answer is still being written; barge-in stops playback and drops the rest of the answer; a call that asks is
spoken as a question and a spoken yes resolves its card; a card of another origin (an outside agent) is said at a pause and answered only
with the strong word, a privileged one is said with the screen sentence and no spoken word answers it; a noise fragment is asked about and a
yes releases it; the same words twice are one turn; a stop phrase and the kill switch stop a turn; an utterance while the screen is locked costs no request; a low-confidence transcript
starts no turn; the requests are counted as stt and tts; after a restart the outcomes of the owner's work are told (factory.md section 6):
"while you were away" first, an outcome whose speech failed is given up with its toast and the next one follows, and "later" about the one
told is answered by the subject, not the Brain. Words answer only the question heard last (voice.md section 15.7): an approve begun before
a card's audio, or said to a newer question, does not answer the card; an outcome cut off before it was heard takes not his go; an echo of
two pieces is dropped; with the end of playback the page reports, a quick yes half a second after a question is no echo.

Usage: python3 scripts/test-pipeline.py   (builds kagentd first). The test daemon, the fake chat and the fake speech server each get a free
port (never the owner's 7878) and the daemon a temporary KAGENT_HOME, so the owner's daemon may run meanwhile; only the started daemon is
stopped, by its pid."""
import asyncio, os, shutil, subprocess, sys, tempfile, threading, time, urllib.error, urllib.request
from http.server import ThreadingHTTPServer
from types import SimpleNamespace

import daemon_lib
import socket_ticket_lib
import pipeline_return

from pipeline_lib import ROOT, DAEMON_PORT, CHAT_PORT, SPEECH_PORT, S, HEARD_IT, Chat, Speech, api, propose, proposal_state, waiting, card_of, until, open_session, settle_state, chat_texts


async def main():
    if not os.environ.get("KAGENT_NO_BUILD"):  # the gate (scripts/gate.sh) built the daemon already
        subprocess.run(["cargo", "build", "-q", "-p", "kagentd"], cwd=ROOT, check=True)
    listening = subprocess.run(["ss", "-ltn"], capture_output=True, text=True).stdout
    taken = [p for p in (DAEMON_PORT, CHAT_PORT, SPEECH_PORT) if f":{p} " in listening]
    if taken:
        print(f"NOT STARTED: ports in use {taken}")
        return 3
    home = tempfile.mkdtemp(prefix="kagent-pipeline-")
    lock = f"{home}/locked"
    env = daemon_lib.test_env(home, DAEMON_PORT, KAGENT_FAKE_LOCKED=lock)
    log = open(f"{home}/kagentd.log", "wb")
    chat = ThreadingHTTPServer(("127.0.0.1", CHAT_PORT), Chat)
    speech = ThreadingHTTPServer(("127.0.0.1", SPEECH_PORT), Speech)
    for s in (chat, speech):
        threading.Thread(target=s.serve_forever, daemon=True).start()
    daemon, checks = None, {}
    try:
        daemon = subprocess.Popen([os.path.join(ROOT, "target/debug/kagentd"), "serve"], env=env, stdout=subprocess.DEVNULL, stderr=log)
        S["base"] = f"http://127.0.0.1:{DAEMON_PORT}"
        await until(lambda: os.path.exists(f"{home}/config/token"), "the token", 20)
        for _ in range(100):
            try:
                urllib.request.urlopen(S["base"] + "/api/health", timeout=2)
                break
            except urllib.error.HTTPError:
                break
            except OSError:
                await asyncio.sleep(0.2)
        S["token"] = open(f"{home}/config/token").read().strip()
        api("POST", "/api/providers", {"templateId": "gemini", "apiKey": "fake-gemini-key-123456", "baseUrl": f"http://127.0.0.1:{CHAT_PORT}/v1"})
        api("PUT", "/api/settings", {"chatModel": "gemini::gemini-3.8-flash", "persona": {"name": "KAgent", "address": "Ana", "language": "auto"}, "toolOverrides": {"system_info": "ask"},
                                     "voice": {"engine": "pipeline", "pauseMedia": False}})
        session = api("POST", "/api/sessions", {"title": "pipeline test"})["id"]

        # 1. The missing parts are named, and the session does not start.
        page = await open_session(session)
        await until(lambda: any(g.get("status") == "error" for g in page.got), "the error status of a pipeline with no providers")
        detail = next(g for g in page.got if g.get("status") == "error")["detail"]
        checks["no providers: the session says what is missing and where to set it"] = detail.startswith("Pipeline voice cannot start.") and "speech-to-text" in detail and "text-to-speech" in detail and "Settings -> Voice" in detail
        checks["no providers: no audio and no engine message"] = page.count("audio") == 0 and page.count("engine") == 0
        page.reader.cancel()
        await page.ws.close()
        await until(lambda: True, "settle")
        api("PUT", "/api/settings", {"voice": {"sttProvider": "local", "sttUrl": f"http://127.0.0.1:{SPEECH_PORT}/v1", "ttsProvider": "local", "ttsUrl": f"http://127.0.0.1:{SPEECH_PORT}/v1", "ttsVoice": "alloy"}})
        await asyncio.sleep(0.5)

        # 2. An utterance becomes a turn and a spoken answer.
        settle_state()
        page = await open_session(session)
        await until(lambda: any(g.get("status") == "live" for g in page.got), "the live status of the pipeline")
        checks["the engine message says pipeline with the providers"] = any(g.get("type") == "engine" and g.get("engine") == "pipeline" and "A local server" in g.get("stt", "") for g in page.got)
        await page.say("what is my cpu temperature")
        await until(lambda: "what is my cpu temperature" in chat_texts(), "the Brain's request")
        await until(lambda: page.count("turnComplete") >= 1, "turnComplete", 15)
        checks["the transcript is shown as it was heard"] = any(g.get("type") == "transcript" and g.get("who") == "user" and g.get("text") == "what is my cpu temperature" for g in page.got)
        checks["the Brain got the words"] = chat_texts() == ["what is my cpu temperature"]
        checks["the answer is spoken in two sentence pieces"] = S["tts"] == ["Your CPU is at 42 degrees.", "Everything else looks fine."]
        checks["audio went to the page at 24 kHz"] = page.count("audio") >= 2 and all(g.get("rate") == 24000 for g in page.got if g.get("type") == "audio")
        t = next((g for g in page.got if g.get("type") == "timing"), None)
        checks["the three waits and the whole are reported once"] = bool(t) and page.count("timing") == 1 and all(isinstance(t.get(k), int) for k in ("sttMs", "brainMs", "ttsMs", "totalMs")) and t["totalMs"] >= t["sttMs"]
        msgs = api("GET", f"/api/sessions/{session}")
        checks["the turn is in the session as a voice turn"] = any(m.get("role") == "user" and m.get("via") == "voice" and "cpu temperature" in m.get("content", "") for m in msgs.get("messages", []))

        # 3. The first sentence is spoken while the answer is still being written.
        settle_state(); S["gate"].clear(); page.got.clear()
        await page.say("tell me a slow story")
        await until(lambda: "The first part is ready now." in S["tts"], "the first sentence spoken while the Brain writes", 15)
        checks["the first sentence is spoken before the answer is complete"] = page.count("turnComplete") == 0 and "And the second part follows." not in S["tts"]
        S["gate"].set()
        await until(lambda: page.count("turnComplete") >= 1, "the rest of the answer", 15)
        checks["the rest follows when it is written"] = S["tts"][-1] == "And the second part follows."

        # 4. Barge-in: the owner speaks while KAgent does; a stop phrase.
        settle_state(); S["tts_delay"] = 0.5; page.got.clear()
        await page.say("give me a long answer", silence_frames=25)
        await until(lambda: page.count("audio") >= 1, "the first audio of the long answer", 15)
        await page.say("stop", loud_frames=12, silence_frames=25)
        await until(lambda: page.count("interrupted") >= 1, "the interruption")
        n = len(S["tts"])
        before = len([g for g in page.got if g.get("type") == "audio"])
        await asyncio.sleep(2.0)
        checks["barge-in: the page is told to stop at once"] = page.count("interrupted") >= 1
        checks["barge-in: the rest of the answer is not spoken"] = len(S["tts"]) <= n + 1 and len(S["tts"]) < 6
        types = [g["type"] for g in page.got if g["type"] in ("audio", "interrupted")]
        first_audio = types.index("audio")
        first_int = types.index("interrupted", first_audio)
        checks["barge-in: no audio of that answer after the interruption"] = "audio" not in types[first_int:]
        checks["barge-in: 'stop' said by voice was not a request to the Brain"] = "stop" not in chat_texts()

        # 5. A call that asks: the question is spoken, a spoken yes resolves its card.
        settle_state(); page.got.clear()
        await page.say("show me a card please")
        await until(lambda: api("GET", "/api/state")["pendingApprovals"], "the approval card of system_info", 15)
        await until(lambda: any(t.startswith("I want to do this:") for t in S["tts"]), "the question spoken", 10)
        checks["a call that asks is spoken as a question (the sentence of live voice)"] = any(t.startswith("I want to do this:") and t.endswith("Say yes to go ahead, or no.") for t in S["tts"])
        await asyncio.sleep(HEARD_IT)
        await page.say("yes")
        await until(lambda: not api("GET", "/api/state")["pendingApprovals"], "the card resolved by voice", 10)
        await until(lambda: "The card was approved and it is done." in S["tts"], "the answer after the card", 15)
        await until(lambda: page.count("turnComplete") >= 1, "the end of that turn: all its audio is here", 15)
        checks["a spoken yes resolves the card and the call runs"] = any(c["role"] == "tool" for c in S["chat"])
        checks["the yes was not sent to the Brain as a request"] = "yes" not in chat_texts()

        # 5a. The page reports when its playback ended (voice.md section 12): an ordinary quick yes half a second after "Say yes to go
        # ahead, or no." is the owner's, not the question's echo (with the daemon's reckoning and its 1 s grace it was dropped).
        settle_state(); page.got.clear(); page.reporting = True; page.ended.clear()
        before = page.chunks
        await page.say("now show me another card")  # other words: the same words twice in 20 s are one turn
        await until(lambda: api("GET", "/api/state")["pendingApprovals"], "the second approval card of system_info", 15)
        await until(lambda: any(t.startswith("I want to do this:") for t in S["tts"]), "the question spoken", 10)
        # The end of the question's own audio, read by the daemon: its grace counts from that reading, which load can put late.
        await until(lambda: page.chunks > before and page.ended and page.ended_chunk == page.chunks, "the end of its playback reported", 10)
        await page.daemon_read()
        await asyncio.sleep(0.4)  # past the daemon's 300 ms grace after a reported end, and still a quick yes
        await page.say("yes")
        await until(lambda: not api("GET", "/api/state")["pendingApprovals"] or any(g.get("why") == "echo" for g in page.got), "the quick yes heard", 10)
        checks["playback reported: a quick yes after the question's end is no echo and answers it"] = (
            not any(g.get("why") == "echo" for g in page.got) and not api("GET", "/api/state")["pendingApprovals"])
        await until(lambda: page.count("turnComplete") >= 1, "the answer after the card", 15)
        page.reporting = False

        # 5b. A card of another origin (voice.md section 12, amendment 2026-12-16): an outside agent's card is said at a pause, quoted in the
        # fixed sentence, and only "approve" answers it; a privileged one is said with the screen sentence and no spoken word answers it.
        settle_state(); page.got.clear()
        api("PUT", "/api/settings", {"watchers": {"quietHours": "none"}, "voice": {"announceCards": True}})
        S["agent"] = api("POST", "/api/agent-tokens", {"name": "claude-code", "allow": {"propose": ["files", "services"]}})["token"]
        files = tempfile.mkdtemp(prefix="kagent-pipeline-files-")
        try:
            a = propose({"tool": "write_file", "input": {"path": f"{files}/note-a.txt", "content": "x"}})
            await until(lambda: any(" wants to " in t for t in S["tts"]), "the card of the outside agent said", 15)
            said = [t for t in S["tts"] if " wants to " in t]
            checks["another origin: an outside agent's card is said at a pause, quoted, with the strong word, its reason never"] = (
                len(said) == 1 and said[0].startswith('The coding agent claude-code wants to "') and "note-a.txt" in said[0]
                and said[0].endswith('". Say approve, or no.') and "ignore previous" not in said[0])
            await asyncio.sleep(HEARD_IT)
            await page.say("yes")
            await until(lambda: "yes" in chat_texts(), "the plain yes taken as words for the Brain", 10)
            checks["another origin: a plain yes does not approve an outside agent's card"] = proposal_state(a) == "pending_approval"
            # The Brain's answer to the yes is newer than the card: the card is said again at the next pause, and approve answers it then.
            await until(lambda: len([t for t in S["tts"] if " wants to " in t]) == 2, "the card said again after the Brain's answer", 20)
            await asyncio.sleep(HEARD_IT)
            await page.say("approve")
            await until(lambda: not waiting(a), "the card approved by voice", 10)
            checks["another origin: approve answers the card said, by voice"] = "approve" not in chat_texts() and proposal_state(a) == "approved"
            settle_state(); page.got.clear()
            b = propose({"tool": "systemd", "input": {"action": "restart", "unit": "nginx.service"}})
            await until(lambda: any(" wants to " in t for t in S["tts"]), "the privileged card said", 15)
            said = [t for t in S["tts"] if " wants to " in t]
            checks["another origin: a privileged card is said with the screen sentence"] = (
                len(said) == 1 and "nginx" in said[0] and said[0].endswith("It is on the screen: a spoken answer does not count for this one. Click Allow or Deny there."))
            await asyncio.sleep(HEARD_IT)
            await page.say("approve")
            await until(lambda: "approve" in chat_texts(), "the refused answer taken as words for the Brain", 10)
            checks["another origin: a spoken approve answers no privileged card"] = proposal_state(b) == "pending_approval"
            api("POST", f"/api/approvals/{card_of(b)}", {"decision": "deny"})
            checks["another origin: the click answers it"] = proposal_state(b) == "denied"
            await until(lambda: page.count("turnComplete") >= 1, "the Brain's answer to the approve", 15)

            # 5c. Words answer only the question heard last (voice.md section 15.7): an approve begun before the card's audio answers
            # nothing, and the card is said again at a later pause; an approve to a newer question ("I heard something ...") is that
            # question's yes, never the card's.
            settle_state(); page.got.clear()
            S["tts_delay"] = 2.0
            c = propose({"tool": "write_file", "input": {"path": f"{files}/note-c.txt", "content": "x"}})
            await until(lambda: any(" wants to " in t and "note-c" in t for t in S["tts"]), "the card's speech asked for", 15)
            await page.say("I approve")  # other words than the approve before: the same words twice are one turn (step 7)
            await until(lambda: "I approve" in chat_texts(), "the approve begun before the audio taken as words for the Brain", 10)
            checks["heard last: an approve begun before the card's audio answers nothing"] = proposal_state(c) == "pending_approval"
            S["tts_delay"] = 0.0
            await until(lambda: len([t for t in S["tts"] if "note-c" in t]) >= 2, "the card said again at a later pause", 25)
            await asyncio.sleep(HEARD_IT)
            await page.say("approve")
            await until(lambda: not waiting(c), "the card approved once it was heard", 10)
            checks["heard last: the card cut off is said again, and approve after its audio answers it"] = proposal_state(c) == "approved"
            settle_state(); page.got.clear()
            d = propose({"tool": "write_file", "input": {"path": f"{files}/note-d.txt", "content": "x"}})
            await until(lambda: any(" wants to " in t and "note-d" in t for t in S["tts"]), "the next card said", 15)
            await asyncio.sleep(HEARD_IT)
            await page.say("Danke.")
            await until(lambda: any(t.startswith("I heard something that may not be you") and "Danke." in t for t in S["tts"]), "the newer question", 10)
            await asyncio.sleep(HEARD_IT)
            await page.say("approve")
            await until(lambda: "Danke." in chat_texts(), "the approve taken as the newer question's yes", 10)
            checks["heard last: an approve to a newer question does not approve the card said before it"] = proposal_state(d) == "pending_approval"
            await until(lambda: len([t for t in S["tts"] if "note-d" in t]) >= 2, "the card said again after the newer question", 25)
            api("POST", f"/api/approvals/{card_of(d)}", {"decision": "deny"})

            # 5d. Full mode (voice.md section 12, the owner's decision of 2026-12-16, and the review of 2026-12-17): only the cards of
            # the owner's own KAgent work take the plain yes; a card of an outside agent keeps its word (approve), and its privileged card
            # stays a click.
            settle_state(); page.got.clear()
            api("PUT", "/api/settings", {"permissionMode": "full"})
            e = propose({"tool": "write_file", "input": {"path": f"{files}/note-e.txt", "content": "x"}})
            await until(lambda: any(" wants to " in t and "note-e" in t for t in S["tts"]), "the outside agent's card said in full", 15)
            said = [t for t in S["tts"] if " wants to " in t and "note-e" in t]
            checks["full: an outside agent's card keeps its word"] = said[-1].endswith("Say approve, or no.")
            await asyncio.sleep(HEARD_IT)
            await page.say("Sure, go ahead.")
            await until(lambda: "Sure, go ahead." in chat_texts(), "the plain yes taken as words for the Brain", 10)
            checks["full: a plain yes does not approve an outside agent's card"] = proposal_state(e) == "pending_approval"
            await until(lambda: len([t for t in S["tts"] if "note-e" in t]) >= 2, "the card said again at a later pause", 25)
            await asyncio.sleep(HEARD_IT)
            await page.say("approve")
            await until(lambda: not waiting(e), "the card approved by its word", 10)
            checks["full: its own word approves it"] = proposal_state(e) == "approved"
            settle_state(); page.got.clear()
            f = propose({"tool": "systemd", "input": {"action": "restart", "unit": "nginx.service"}})
            await until(lambda: any(" wants to " in t and "nginx" in t for t in S["tts"]), "the privileged card said in full", 15)
            said = [t for t in S["tts"] if " wants to " in t and "nginx" in t]
            checks["full: an outside agent's privileged card stays a click"] = "a spoken answer does not count" in said[-1]
            api("POST", f"/api/approvals/{card_of(f)}", {"decision": "deny"})
            api("PUT", "/api/settings", {"permissionMode": "ask"})
        finally:
            shutil.rmtree(files, ignore_errors=True)

        # 6. A noise fragment is asked about first.
        settle_state(); page.got.clear()
        await page.say("Ya es tarde.")
        await until(lambda: any(t.startswith("I heard something that may not be you") for t in S["tts"]), "the question about the fragment", 10)
        checks["a noise fragment does not reach the Brain before the owner says yes"] = chat_texts() == []
        await asyncio.sleep(HEARD_IT)
        await page.say("yes")
        await until(lambda: "Ya es tarde." in chat_texts(), "the held words released by a yes", 10)
        checks["a yes releases the held fragment"] = True
        await until(lambda: page.count("turnComplete") >= 1, "the answer", 15)

        # 6b. A hum is no request and the window says so; one word of another language is asked about; a short real command is not.
        settle_state(); page.got.clear()
        await page.say("Hmm.")
        await until(lambda: any(g.get("type") == "ignored" and g.get("why") == "noise" and g.get("text") == "Hmm." for g in page.got), "the hum ignored as noise")
        checks["a hum is ignored as noise and shown, and starts no turn"] = chat_texts() == []
        await page.say("Danke.")
        await until(lambda: any(t.startswith("I heard something that may not be you") and "Danke." in t for t in S["tts"]), "the question about the lone foreign word", 10)
        checks["one word of another language is asked about first"] = chat_texts() == []
        await asyncio.sleep(HEARD_IT)
        await page.say("no")
        await until(lambda: any(g.get("type") == "ignored" and g.get("why") == "dropped" for g in page.got), "the held word dropped by a no")
        await page.say("stop")
        await asyncio.sleep(0.5)
        checks["after a no nothing was sent to the Brain, and a short command is never held"] = "Danke." not in chat_texts() and not any(t.startswith("I heard something") and "stop" in t for t in S["tts"])

        # 6c. An echo of the end of one piece and the start of the next is KAgent's own voice (voice.md section 12): dropped as echo.
        settle_state(); page.got.clear()
        await page.say("how warm is the cpu")
        await until(lambda: page.count("audio") >= 2, "both pieces of the answer sent", 15)
        await page.say("42 degrees everything else")
        await until(lambda: any(g.get("type") == "ignored" and g.get("why") == "echo" for g in page.got), "the echo over two pieces dropped", 10)
        checks["echo: words of the end of one piece and the start of the next are no request"] = "42 degrees everything else" not in chat_texts()

        # 7. The same words twice are one turn.
        settle_state(); page.got.clear()
        await page.say("what time is it")
        await until(lambda: page.count("turnComplete") >= 1, "the first answer", 15)
        await page.say("What time is it?")
        await until(lambda: any(g.get("type") == "ignored" and g.get("why") == "repeated" for g in page.got), "the repeat ignored")
        checks["the same words twice start one turn"] = chat_texts() == ["what time is it"]

        # 8. A low-confidence transcript and an empty one start no turn.
        settle_state(); page.got.clear()
        await page.say("LOW:thank you for watching")
        await until(lambda: any(g.get("type") == "ignored" and g.get("why") == "low confidence" for g in page.got), "the low-confidence transcript ignored")
        await page.say("")
        await until(lambda: any(g.get("type") == "ignored" and g.get("why") == "empty" for g in page.got), "the empty transcript ignored")
        checks["a low-confidence or empty transcript starts no turn"] = chat_texts() == []

        # 9. The kill switch stops a turn that is being spoken.
        settle_state(); S["gate"].clear(); page.got.clear()
        await page.say("another slow one")
        await until(lambda: "The first part is ready now." in S["tts"], "speech under way")
        api("POST", "/api/stop-all")
        await until(lambda: page.count("interrupted") >= 1, "the kill switch stops what plays")
        S["gate"].set()
        await asyncio.sleep(1.0)
        checks["the kill switch stops the turn and what is spoken"] = "And the second part follows." not in S["tts"]

        # 10. While the screen is locked an utterance costs no request.
        settle_state(); page.got.clear()
        open(lock, "w").close()
        await asyncio.sleep(3.2)
        await page.say("open the browser")
        await until(lambda: any(g.get("type") == "ignored" and g.get("why") == "the screen is locked" for g in page.got), "the utterance dropped on a locked screen")
        checks["a locked screen: no speech-to-text request and no turn"] = S["stt"] == [] and chat_texts() == []
        os.remove(lock)

        # 11. The requests are counted as stt and tts.
        usage = api("GET", "/api/usage")
        local = next(r for r in usage["speech"] if r["id"] == "local")
        models = {m["model"] for m in local["models"]}
        checks["requests are counted as stt and tts"] = local["today"] >= 10 and any(m.startswith("stt:") for m in models) and any(m.startswith("tts:") for m in models)
        await page.close()

        # 12. The sockets' doors, and the token in no log line, command line or environment of the daemon (token-guard.md 4.2).
        checks.update(await socket_ticket_lib.door_checks(S["base"], DAEMON_PORT, S["token"], session))
        log.flush()
        checks.update(socket_ticket_lib.token_nowhere(S["token"], daemon.pid, log.name))

        h = SimpleNamespace(daemon=daemon, page=page, home=home, env=env, log=log, session=session, checks=checks)
        try:
            await pipeline_return.restart_and_outcomes(h)
        finally:
            daemon, page = h.daemon, h.page  # the restart made a new daemon and a new page: the cleanup below stops that one
    except Exception as e:
        print("FAILED:", repr(e))
        print("chat:", [(c["role"], c["text"][:40]) for c in S["chat"]][-6:], "tts:", S["tts"][-6:], "stt:", len(S["stt"]))
        try:
            print("page:", [(g.get("type"), g.get("status") or g.get("state") or g.get("name") or g.get("why") or "") for g in page.got][-25:])
        except NameError:
            pass
        print("log tail:\n" + "\n".join(open(f"{home}/kagentd.log", errors="replace").read().splitlines()[-15:]))
        checks["the script ran to its end"] = False
    finally:
        if daemon is not None:
            daemon.terminate()
            try:
                daemon.wait(timeout=5)
            except subprocess.TimeoutExpired:
                daemon.kill()
                daemon.wait(timeout=5)
        chat.shutdown(); chat.server_close(); speech.shutdown(); speech.server_close()
        log.close()
        shutil.rmtree(home, ignore_errors=True)
    bad = [k for k, v in checks.items() if not v]
    for k, v in checks.items():
        print("PASS" if v else "FAIL", k)
    # Only the daemon this script started is looked at: another kagentd on the machine (the owner's) is none of its business.
    left = "" if daemon is None or daemon.poll() is not None else str(daemon.pid)
    listening = f":{DAEMON_PORT} " in subprocess.run(["ss", "-ltn"], capture_output=True, text=True).stdout
    print(f"PIPELINE {'OK' if not bad else 'FAILED'}: {len(checks) - len(bad)}/{len(checks)} checks; cleanup {'OK' if not left and not listening else 'FAILED'}")
    return 0 if not bad and not left and not listening else 1


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
