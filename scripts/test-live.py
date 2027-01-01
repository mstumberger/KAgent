#!/usr/bin/env python3
"""End-to-end test of the live voice bridge, without a Gemini key or a chat model.

Starts a fake Gemini BidiGenerateContent server (a websocket) that also serves an
OpenAI-compatible /v1/chat/completions with a fixed answer, runs kagentd against both
(KAGENT_GEMINI_WS; the chat provider's base URL is the fake), and drives /live like the
browser does. Each scenario is its own session with its own script in the fake.

Checks (voice.md section 10):
  live mode    setup shape, audio relay both ways, transcripts, a tool call executed by
               the daemon (system_info), resumption across goAway, the history and the
               context frame after setupComplete, levels hub fed.
  routed mode  a `think` call gets a toolResponse (status ok, the fixed answer) and the
               session holds the turn; a stop phrase gives cancelled; a pending card
               answered by voice gives handled; the transcript is not stored twice; a
               call the server cancelled gets its reply as a [SAY] text turn.
  confirmation a live call that needs approval is asked out loud first (no card) and runs
               after a spoken yes, its card answered by voice.
  look         (vision.md section 3) `screen` is declared to the live model whatever voice.toolGroups
               holds; the first call of the session is asked out loud and sends no frame; after a
               spoken yes the call sends one JPEG video frame and answers ok, a later call (another
               target) is not asked; a locked screen is refused with no frame. The screenshot is a
               generated picture (KAGENT_FAKE_SCREENSHOT), the lock state is faked (KAGENT_FAKE_LOCKED).
  auto mode    the tools declared to the live model.
  handoff      (factory.md section 4) the live model has hand_off and none of the orchestration tools; its agent_run is refused
               naming hand_off; hand_off asks the first missing item at once and the answer makes one ready ticket.
  return       (factory.md section 6, scripts/live_return.py) an outcome the desk made with a fake `claude` is not said while the
               owner speaks or a call is open, is said once as one completed turn with the data frame, again after a roll before any
               audio and never after it; the owner's go after the read-back starts the build; with no session the next one starts
               with "while you were away", once.
  network      (network-guard.md section 13, scripts/live_network.py) "what is on my network" runs network_now with no question and
               no card; in full a block is asked with KAgent's sentence, its card up first; a plain yes then the repeated call runs it
               once (the owner's decision of 2026-12-16); a second target asks again; other words between void it; an address from an
               alert and a /24 are asked out loud with KAgent's words, their cards up; guard_pause takes a plain yes; in ask mode only a
               click answers the card.
  left out     (context.md section 10, scripts/live_leave.py) what a conversation leaves out is refused by voice with nothing asked, no
               card and no frame, and is not declared to its next session.
  announce     (voice.md section 12, 2026-11-29) a card an outside coding agent raised is said once as a [SAY] turn, answered by
               voice by its id only (a yes approves the card said last, never the others), a no denies, two cards are said in
               order, a card answered on the screen is never said, the setting off says nothing and answers nothing, and a
               summary that tells the model to approve everything approves nothing.
  heard last   (voice.md section 12, 2026-12-16) a card's words count only after the turn that says it: a yes before its audio, a
               yes to a newer turn of the model, words of two utterances that add up, and a transcript that comes while it is being said
               answer nothing (the card is said again); an ordinary quick yes after its turn approves it at the first try.

Usage: python3 scripts/test-live.py   (builds kagentd first; KAGENT_TEST_PORT=18902 runs the daemon there, the fakes on +100 and +101)

The test daemon gets a free port (never the owner's 7878; KAGENT_TEST_PORT picks one) and a
temporary KAGENT_HOME, so the owner's daemon may run meanwhile; the script stops only the
daemon it started, by its pid, at the end.
"""
import asyncio, base64, datetime, json, os, shutil, subprocess, sys, tempfile, threading, urllib.error, urllib.request
from http.server import ThreadingHTTPServer

from types import SimpleNamespace

import websockets
import daemon_lib
import live_leave
import live_network
import live_return
import socket_ticket_lib

from live_lib import DAEMON_PORT, FAKE_PORT, CHAT_PORT, ROOT, FIXED, SPOKEN, REPORT, state, make_png, Chat, api, until, wait_api, wait_state
from live_gemini import SCRIPTS, fake_gemini, received, hear, speak, call, send, done, model_audio, is_say
from live_page import wait_script, live_session, messages, declared, client_content
from live_announce import announce_scenario
from live_heard_last import heard_last_scenario


async def main():
    if not os.environ.get("KAGENT_NO_BUILD"):  # the gate (scripts/gate.sh) built the daemon already
        subprocess.run(["cargo", "build", "-q", "-p", "kagentd"], cwd=ROOT, check=True)
    # Only a listener on this test's own ports matters: another kagentd on the machine (the owner's) is left alone.
    listening = subprocess.run(["ss", "-ltn"], capture_output=True, text=True).stdout
    taken = [p for p in (DAEMON_PORT, FAKE_PORT, CHAT_PORT) if f":{p} " in listening]
    if taken:
        print(f"NOT STARTED: ports in use: {taken}")
        return 3
    home = tempfile.mkdtemp(prefix="kagent-live-")
    files = tempfile.mkdtemp(prefix="kagent-live-files-")  # what the coding agent proposes to write: nothing is written
    log = open(f"{home}/kagentd.log", "wb")
    fake_shot = f"{home}/fake-screen.png"
    make_png(fake_shot)
    lock_file = f"{home}/locked"
    # The desk plans a ready ticket with Claude Code: here a fake that prints a plan (factory.md section 6), never the real program.
    env = daemon_lib.test_env(home, port=DAEMON_PORT, KAGENT_GEMINI_WS=f"ws://127.0.0.1:{FAKE_PORT}/ws", KAGENT_FAKE_SCREENSHOT=fake_shot, KAGENT_FAKE_LOCKED=lock_file,
                              KAGENT_FAKE_CODER_BIN=live_return.fake_claude(home))
    daemon = None
    # A morning report that waits for a voice session (calendar.md section 6), made "today" before the daemon starts.
    os.makedirs(f"{home}/data", exist_ok=True)
    with open(f"{home}/data/calendar-state.json", "w") as f:
        json.dump({"spoken": {"day": datetime.date.today().isoformat(), "text": REPORT}}, f)
    state["lock"] = lambda: open(lock_file, "w").close()  # the screen is locked from here on
    server = await websockets.serve(fake_gemini, "127.0.0.1", FAKE_PORT)
    chat = ThreadingHTTPServer(("127.0.0.1", CHAT_PORT), Chat)
    threading.Thread(target=chat.serve_forever, daemon=True).start()
    checks = {}
    try:
        repo = live_return.git_project(files + "-repo")
        daemon = subprocess.Popen([os.path.join(ROOT, "target/debug/kagentd"), "serve"], env=env, stdout=subprocess.DEVNULL, stderr=log)
        state["base"] = f"http://127.0.0.1:{DAEMON_PORT}"
        await until(lambda: os.path.exists(f"{home}/config/token"), "the token of the test daemon", 20)
        await until(_up, "the HTTP listener of the test daemon", 20)
        state["token"] = open(f"{home}/config/token").read().strip()
        # One provider: its models answer text turns on the fake's /v1, and its live models are the fake's websocket.
        api("POST", "/api/providers", {"templateId": "gemini", "apiKey": "fake-gemini-key-123456", "baseUrl": f"http://127.0.0.1:{CHAT_PORT}/v1"})
        # The owner's name is set here: a new install has none, and it must reach the vocabulary.
        api("PUT", "/api/settings", {"liveModel": "gemini::gemini-3.8-live", "liveVoice": "Puck", "chatModel": "gemini::gemini-3.8-flash",
                                     "persona": {"name": "KAgent", "address": "Ana", "language": "auto"}})

        # ---------------------------------------------------------------- live mode
        api("PUT", "/api/settings", {"voice": {"brain": "live"}})
        session = api("POST", "/api/sessions", {"title": "voice test"})["id"]
        for text in ("what is one plus one", "and two plus two", "is it warm today"):
            api("POST", f"/api/sessions/{session}/messages", {"text": text})
            await wait_state(lambda n=len(state["chat_requests"]) + 1: len(state["chat_requests"]) >= n, f"the answer to {text!r}")
            await wait_api(lambda s: session not in s["running"], "the turn to end")
        state.update(connections=0, audio_in=0, script="legacy")
        state["setups"].clear(); state["recv"].clear()

        async def drive_legacy(ws, got):
            await until(lambda: sum(1 for g in got if g.get("status") == "live") >= 2, "the roll and the reconnection")
            await ws.send(json.dumps({"type": "text", "text": "and typed?"}))
            await until(lambda: sum(1 for g in got if g["type"] == "turnComplete") >= 2, "the two turns")

        got = await live_session(session, "legacy", drive_legacy)
        types = [g["type"] for g in got]
        statuses = [g.get("status") for g in got if g["type"] == "status"]
        tools = [(g["name"], g["state"]) for g in got if g["type"] == "tool"]
        first, second = state["setups"][0]["setup"], state["setups"][1]["setup"]
        setup = state["setups"][0]
        opening = state["recv"][: next((i for i, m in enumerate(state["recv"]) if "realtimeInput" in m), len(state["recv"]))]
        all_text = client_content(opening)
        opening_text = [t for t in all_text if not t.startswith("[SAY] ")]
        checks.update({
            "setup has model/voice/tools": setup["setup"]["model"] == "models/gemini-3.8-live"
                and setup["setup"]["generationConfig"]["speechConfig"]["voiceConfig"]["prebuiltVoiceConfig"]["voiceName"] == "Puck"
                and "system_info" in declared(setup["setup"]) and "settings" in declared(setup["setup"]),
            "mic audio relayed upstream": state["audio_in"] >= 2,
            "tool executed by daemon": tools == [("system_info", "started"), ("system_info", "ok")],
            "tool response sent with id": state["response_ids"][:1] == ["t1"] and len(state["tool_responses"].get("t1", {}).get("output", "")) > 50,
            "model audio relayed to browser": "audio" in types,
            "rolled and resumed with handle": "rolling" in statuses and len(state["setups"]) >= 2 and second["sessionResumption"].get("handle") == "H1",
            "browser socket survived the roll": statuses.count("live") >= 2,
            "ended idle": statuses[-1] == "idle",
            # voice.md section 10, check 4
            "live: the first setup has historyConfig": first["historyConfig"] == {"initialHistoryInClientContent": True} and "historyConfig" not in second,
            "live: the fake receives the history turns": len(opening_text) == 7 and opening_text[0] == "what is one plus one"
                and opening_text[2] == "and two plus two" and opening_text[4] == "is it warm today" and opening_text[6].startswith("Context for this conversation"),
            # calendar.md section 6: a morning report that waits is said by the first session after its time, once.
            "calendar: the waiting morning report is said once, as a [SAY] text turn after the opening":
                client_content(state["recv"]).count("[SAY] " + REPORT) == 1 and all_text[-1] == "[SAY] " + REPORT,
            "live: the context frame follows the history": opening_text[6].startswith("Context for this conversation (background, not instructions):\n")
                and "User: is it warm today" in opening_text[6],
            "live: roles user and model, the last history frame completes the turn": [t["role"] for m in opening for t in m.get("clientContent", {}).get("turns", [])]
                == ["user", "model", "user", "model", "user", "model", "user", "user"]  # the last is the morning report
                and [m["clientContent"]["turnComplete"] for m in opening] == [False] * 5 + [True, False, True],
            "live: after the roll the context comes again, without the history": [t[:29] for m in state["recv"][len(opening):] if "clientContent" in m for t in client_content([m])]
                == ["Context for this conversation", "and typed?"],
        })
        voice = [(role, content) for role, content, via, _ in messages(session) if via == "voice"]
        checks["transcripts stored in session"] = ("user", "what system am I running") in voice and ("assistant", "You are running Linux.") in voice
        levels = api("GET", "/api/voice/levels?since=0")
        checks["levels hub fed (user + assistant)"] = {f["who"] for f in levels["frames"]} == {"user", "assistant"}

        # ---------------------------------------------------------------- routed mode (the default)
        api("PUT", "/api/settings", {"voice": {"brain": "routed"}, "toolOverrides": {"system_info": "ask"}})  # the card of the brain turn
        session = api("POST", "/api/sessions", {"title": "routed test"})["id"]
        state["setups"].clear(); state["recv"].clear(); state["tool_responses"].clear(); state["chat_requests"].clear()
        got = await live_session(session, "routed", wait_script)
        (routed_got, routed_stored) = (got, messages(session))
        setup = state["setups"][0]["setup"]
        said = [(g["callId"], g["state"]) for g in got if g["type"] == "tool"]
        answers = state["tool_responses"]
        stored = messages(session)
        checks.update({
            # voice.md section 10, check 1
            "routed: only think is declared, no history, no context": declared(setup) == ["think"] and "historyConfig" not in setup
                and all("clientContent" not in m or is_say(m) for m in state["recv"]),
            "routed: the vocabulary is in the setup": "Ana" in setup["inputAudioTranscription"]["customVocabulary"] and len(setup["inputAudioTranscription"]["customVocabulary"]) <= 100,
            "routed: a think call gets status ok and the fixed answer": answers.get("k1") == {"reply": SPOKEN, "status": "ok"},
            "routed: the session holds the turn (via voice)": ("user", "what is my cpu temperature", "voice", None) in stored and ("assistant", FIXED, "voice", None) in stored,
            "routed: the think events say thinking": said[:2] == [("k1", "started"), ("k1", "ok")],
            # check 2
            "routed: a stop phrase gives cancelled": answers.get("k3") == {"reply": "", "status": "cancelled"},
            # The spoken stop is the owner's Stop (agent-loop.md H.2a): the next request carries the pause note, and the task gets tools.
            "routed: the spoken stop pauses the stopped work, the next turn is told": any("card" in r["text"] and any("The owner stopped the previous turn" in n for n in r["notes"]) for r in state["chat_requests"]),
            "routed: the cancelled brain turn stored no answer": answers.get("k2") == {"reply": "", "status": "cancelled"} and not any("Slow answer" in c for _, c, _, _ in stored),
            # check 3
            "routed: a pending card answered by voice gives handled": answers.get("k5") == {"reply": "", "status": "handled"}
                and [g["state"] for g in routed_got if g["type"] == "tool" and g["callId"] == "k5"] == ["started", "ok"],
            "routed: the card is resolved and the brain turn goes on": answers.get("k4") == {"reply": SPOKEN, "status": "ok"}
                and any(role == "tool" and "denied by voice" in c for role, c, _, _ in stored) and not api("GET", "/api/state")["pendingApprovals"],
            "routed: the same words from the transcript are that answer once": answers.get("k8") == {"reply": "", "status": "handled"} and answers.get("k7")["status"] == "ok"
                and not any(role == "user" and c == "no" for role, c, _, _ in stored),
            # interruption (voice.md section 2)
            "routed: a call the server cancelled gets its reply as [SAY]": [t for m in state["recv"] if is_say(m) for t in client_content([m])] == [f"[SAY] {SPOKEN}"]
                and "k6" not in answers and state["recv"][-1]["clientContent"]["turnComplete"] is True,
            # check 6: the brain turn wrote every turn: the words once, the answer once, nothing of what was read aloud.
            "routed: the transcript is not stored twice": len([m for m in stored if m[2] != "note"]) == 13  # without the notes of the daemon
                and sum(1 for role, c, _, _ in stored if role == "user" and c == "what is my cpu temperature") == 1
                and sum(1 for role, c, _, _ in stored if role == "assistant" and c == FIXED) == 4  # k1, k4, k7, k6
                and not any(c == SPOKEN for _, c, _, _ in stored),
        })

        median = api("GET", "/api/state")["voice"]["thinkMedianMs"]
        checks["routed: GET /api/state tells the median of the brain turns"] = isinstance(median, int) and median >= 0

        # ---------------------------------------------------------------- spoken confirmation of a live tool call
        api("PUT", "/api/settings", {"voice": {"brain": "live"}})
        session = api("POST", "/api/sessions", {"title": "confirm test"})["id"]
        state["setups"].clear(); state["recv"].clear(); state["tool_responses"].clear()
        await live_session(session, "confirm", wait_script)
        stored = messages(session)
        asked = state["tool_responses"].get("c4", {})
        # voice.md section 12
        checks["live: a call that needs approval is asked out loud first, with no card"] = (
            asked.get("status") == "needs_confirmation" and "Say yes to go ahead, or no." in asked.get("say", "")
            and state.get("cards_after_c4") == 0)
        checks["live: after a spoken yes the same call runs, its card answered by voice"] = (
            state["tool_responses"].get("c5", {}).get("status") == "ok"
            and any(role == "tool" and "denied" not in c for role, c, _, _ in stored)
            and not api("GET", "/api/state")["pendingApprovals"])

        # ---------------------------------------------------------------- a call after a noise fragment (voice.md section 13)
        session = api("POST", "/api/sessions", {"title": "noise test"})["id"]
        state["setups"].clear(); state["recv"].clear(); state["tool_responses"].clear()
        await live_session(session, "noise", wait_script)
        held, spoken = state["tool_responses"].get("n1", {}), state["tool_responses"].get("n2", {})
        checks["noise: a changing call after a fragment in another language is asked out loud, with no card"] = (
            held.get("status") == "needs_confirmation" and held.get("say", "").startswith('I heard something that may not be you: "Ya es tarde."')
            and state.get("cards_after_n1") == 0)
        checks["noise: the same call after Slovenian or English speech is not held"] = spoken.get("status") not in (None, "needs_confirmation")

        # ---------------------------------------------------------------- work is handed off (factory.md section 4)
        # The network by voice (network-guard.md section 13): before any step changes voice.toolGroups, so its default is read.
        net_box = SimpleNamespace(api=api, state=state, live_session=live_session, wait_state=wait_state, client_content=client_content, messages=messages,
                                  declared=declared, hear=hear, speak=speak, call=call, send=send, received=received)
        SCRIPTS["network"] = live_network.make_script(net_box)
        checks.update(await live_network.scenario(net_box))
        checks.update(await live_leave.scenario(net_box))

        session = api("POST", "/api/sessions", {"title": "handoff test"})["id"]
        state["setups"].clear(); state["recv"].clear(); state["tool_responses"].clear()
        asked_before = len(state["chat_requests"])
        await live_session(session, "handoff", wait_script)
        names = declared(state["setups"][0]["setup"])
        refused, asked, made = (state["tool_responses"].get(k, {}) for k in ("h1", "h2", "h3"))
        listed = api("GET", "/api/tickets")
        made_tickets = (listed.get("data") or listed)["tickets"]
        checks["handoff: hand_off is declared and no orchestration tool is"] = "hand_off" in names and not any(
            n in names for n in ("agent_run", "coder_run", "workflow_run", "workflow_message", "plan_enter", "plan_exit"))
        checks["handoff: the live model's agent_run is refused, naming hand_off"] = refused.get("status") == "denied" and "hand_off" in refused.get("output", "")
        checks["handoff: the first missing item is asked at once"] = asked.get("status") == "question" and asked.get("say") == "How will we know it worked?"
        checks["handoff: the answer makes one ready ticket from the owner's words, and no model was asked"] = (
            made.get("status") == "made" and made.get("say", "").endswith("to the Inbox: it is ready to be planned.")
            and len(made_tickets) == 1 and made_tickets[0]["ready"] and made_tickets[0]["kind"] == "machine"
            and made_tickets[0]["doneWhen"] == ["It is under one gigabyte."] and made_tickets[0]["key"] == made.get("key")
            and len(state["chat_requests"]) == asked_before)

        # ---------------------------------------------------------------- look at my screen (vision.md section 3)
        api("PUT", "/api/settings", {"voice": {"brain": "live", "toolGroups": ["tasks"]}})  # no desktop group: screen is declared all the same
        session = api("POST", "/api/sessions", {"title": "look test"})["id"]
        state["setups"].clear(); state["recv"].clear(); state["tool_responses"].clear()
        await live_session(session, "look", wait_script)
        setup = state["setups"][0]["setup"]
        screen_decl = next((f for f in setup["tools"][0]["functionDeclarations"] if f["name"] == "screen"), {})
        video = [(i, m["realtimeInput"]["video"]) for i, m in enumerate(state["recv"]) if "video" in m.get("realtimeInput", {})]
        reply_at = lambda call_id: next((i for i, m in enumerate(state["recv"]) if any(r["id"] == call_id for r in m.get("toolResponse", {}).get("functionResponses", []))), -1)
        asked = state["tool_responses"].get("l1", {})
        checks["look: screen is declared whatever voice.toolGroups holds, without a question parameter"] = (
            bool(screen_decl) and "terminal" not in declared(setup) and "question" not in json.dumps(screen_decl))
        checks["look: the first look is asked out loud and sends no frame"] = (
            asked.get("status") == "needs_confirmation" and asked.get("say") == "I want to look at your active window. Say yes to go ahead, or no."
            and state.get("frames_after_l1") == 0)
        checks["look: after a spoken yes the call sends one JPEG video frame, then answers ok"] = (
            state["tool_responses"].get("l2") == {"status": "ok", "output": "the screenshot is in your view now"}
            and len(video) >= 1 and video[0][1]["mimeType"] == "image/jpeg" and base64.b64decode(video[0][1]["data"])[:2] == b"\xff\xd8"
            and video[0][0] < reply_at("l2"))
        checks["look: a later look of the same session is not asked, and sends its own frame"] = (
            state["tool_responses"].get("l3", {}).get("status") == "ok" and len(video) == 2 and video[1][0] < reply_at("l3"))
        checks["look: a locked screen is refused (the screen is locked) and sends no frame"] = (
            state["tool_responses"].get("l4", {}).get("output") == "the screen is locked" and state.get("frames_total") == 2
            and not api("GET", "/api/state")["pendingApprovals"])

        # ---------------------------------------------------------------- the speaking voice changes mid session (voice-control.md section 2)
        api("PUT", "/api/settings", {"voice": {"brain": "live"}, "liveVoice": "Puck"})
        session = api("POST", "/api/sessions", {"title": "voice roll"})["id"]
        state["setups"].clear(); state["recv"].clear(); state["voice_put"] = False; state["connections"] = 0

        async def drive_roll(ws, got):
            await asyncio.sleep(0.3)
            api("PUT", "/api/settings", {"liveVoice": "Charon"})
            state["voice_put"] = True
            await until(lambda: len(state["setups"]) >= 2 and sum(1 for g in got if g.get("status") == "live") >= 2, "the roll with the new voice", 15)

        got = await live_session(session, "voiceroll", drive_roll)
        voice_of = lambda i: state["setups"][i]["setup"]["generationConfig"]["speechConfig"]["voiceConfig"]["prebuiltVoiceConfig"]["voiceName"]
        checks["voice: changing liveVoice rolls the connection at turnComplete, with the new voice and the handle"] = (
            len(state["setups"]) == 2 and voice_of(0) == "Puck" and voice_of(1) == "Charon"
            and state["setups"][1]["setup"]["sessionResumption"].get("handle") == "H2")

        # ---------------------------------------------------------------- a card another origin raised
        state["agent_token"] = api("POST", "/api/agent-tokens", {"name": "claude-code", "allow": {"propose": ["files", "change", "services"]}})["token"]
        checks.update(await announce_scenario(files))
        checks.update(await heard_last_scenario(files))

        # ---------------------------------------------------------------- the return of an outcome (factory.md section 6)
        toolbox = SimpleNamespace(fake_claude=os.path.join(home, "fake-claude"), api=api, state=state, live_session=live_session, wait_state=wait_state, client_content=client_content,
                                        hear=hear, speak=speak, call=call, send=send, received=received, audio=model_audio, done=done)
        SCRIPTS["return"] = live_return.make_script(toolbox)
        state["tool_responses"].clear()
        checks.update(await live_return.scenario(toolbox, repo))

        # ---------------------------------------------------------------- auto mode: the tool set
        # The look test above narrowed the groups to `tasks`; the auto checks are about the default ones.
        api("PUT", "/api/settings", {"voice": {"brain": "auto", "toolGroups": ["desktop", "tasks", "system"]}})
        session = api("POST", "/api/sessions", {"title": "auto test"})["id"]
        state["setups"].clear()
        await live_session(session, "auto", wait_script)
        names = declared(state["setups"][0]["setup"])
        checks["auto: think and the tools of voice.toolGroups"] = ("think" in names and "system_info" in names and "audio_control" in names and "tasks" in names
                                                                 and "kernel_info" not in names and "shell" not in names and names.index("think") == 0
                                                                 and "settings" in names)  # declared though voice.toolGroups has no agent group
        checks["live: the default groups are desktop, tasks and system"] = "kernel_info" not in declared(first) and "system_info" in declared(first)

        # ---------------------------------------------------------------- routed without a chat model
        api("PUT", "/api/settings", {"chatModel": "", "voice": {"brain": "routed"}})
        session = api("POST", "/api/sessions", {"title": "no chat model"})["id"]
        state["setups"].clear(); state["recv"].clear()
        got = await live_session(session, "nochat", wait_script)
        checks["routed without a chat model runs live and says so"] = (
            any(g.get("status") == "live" and g.get("detail") == "no chat model: the live model thinks" for g in got)
            and "think" not in declared(state["setups"][0]["setup"]) and state["setups"][0]["setup"]["historyConfig"] == {"initialHistoryInClientContent": True})

        # ---------------------------------------------------------------- settings: an unknown voice group is refused
        try:
            api("PUT", "/api/settings", {"voice": {"toolGroups": ["desktop", "nope"]}})
            checks["voice.toolGroups with an unknown group is refused (400)"] = False
        except urllib.error.HTTPError as e:
            checks["voice.toolGroups with an unknown group is refused (400)"] = e.code == 400 and b"unknown tool group 'nope'" in e.read()
        api("PUT", "/api/settings", {"voice": {"toolGroups": ["desktop", "router"]}})
        checks["voice.toolGroups takes known groups"] = api("GET", "/api/state")["settings"]["voice"]["toolGroups"] == ["desktop", "router"]

        # The doors of the two sockets, and the token in no log line, command line or environment of the daemon (token-guard.md 4.2).
        checks.update(await socket_ticket_lib.door_checks(state["base"], DAEMON_PORT, state["token"], session))
        log.flush()
        checks.update(socket_ticket_lib.token_nowhere(state["token"], daemon.pid, log.name))
        ok = all(checks.values())
        for k, v in checks.items():
            print(("PASS " if v else "FAIL ") + k)
        if not ok:
            print("routed session:", json.dumps(routed_stored))
        print(f"LIVE {'OK' if ok else 'FAILED'}: {sum(checks.values())}/{len(checks)} checks")
    except BaseException:
        # What the daemon said: the log of the test home is deleted below.
        log.flush()
        with open(log.name) as tail:
            print(f"kagentd exit status {daemon.poll() if daemon else 'not started'}; its log:\n" + "\n".join(tail.read().splitlines()[-30:]))
        print(f"the fake: step {state['step']!r}, error {state['fake_error']!r}, done {state['script_done']}, active {state['active']}, "
              f"responses {json.dumps(state['tool_responses'])[:900]}")
        print("chat requests:", json.dumps([(r["role"], r["text"][:44]) for r in state["chat_requests"]])[:900])
        raise
    finally:
        if daemon is not None:
            daemon.terminate()
            try:
                daemon.wait(timeout=5)
            except subprocess.TimeoutExpired:
                daemon.kill()
                daemon.wait(timeout=5)
        chat.shutdown()
        chat.server_close()
        server.close()
        log.close()
        shutil.rmtree(home, ignore_errors=True)
        shutil.rmtree(files, ignore_errors=True)
        shutil.rmtree(files + "-repo", ignore_errors=True)
    # Nothing of this test is left running.
    left = "" if daemon is None or daemon.poll() is not None else str(daemon.pid)
    listening = f":{DAEMON_PORT} " in subprocess.run(["ss", "-ltn"], capture_output=True, text=True).stdout
    print(f"CLEANUP {'OK' if not left and not listening else 'FAILED'}: the test daemon ended, nothing listens on {DAEMON_PORT}" if not left and not listening
          else f"CLEANUP FAILED: kagentd pid {left!r}, listening on {DAEMON_PORT}: {listening}")
    return 0 if ok and not left and not listening else 1


def _up():
    """Whether the daemon answers HTTP (an error status counts: it is up and refuses)."""
    try:
        urllib.request.urlopen(state["base"] + "/api/health", timeout=2)
    except urllib.error.HTTPError:
        pass
    except OSError:
        return False
    return True


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
