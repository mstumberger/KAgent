#!/usr/bin/env python3
"""Voice audio in the daemon (voice-audio.md) end to end, with FAKE audio programs: no microphone, no sound card, no real PipeWire.

Runs kagentd (debug build) under a temporary KAGENT_HOME against the fake chat model and fake speech server of test-pipeline.py, with
`KAGENT_AUDIO_BIN_DIR` naming a folder of fake `pw-record` (square waves on a signal), `pw-play` (what it is given goes to a file) and
`pactl` (logs its calls). Checks: the refusals (the setting is `page`; an agent token; a second start while one runs; a start while the
screen is locked; the `ui` tool's `voice_start`), a session that hears an utterance, answers and plays the answer, the capture and
playback arguments, the echo-cancel module loaded and unloaded, mute, stop (the programs are gone within a second), the lock ends a
session, a recorder that dies ends it and is not restarted, a leftover module is swept at start, a daemon's shutdown leaves no program.

Usage: python3 scripts/test-voice-daemon.py (KAGENT_NO_BUILD=1 when target/debug/kagentd is fresh). Ports are free ones, never 7878; only
the daemon this script started is stopped, by its pid."""
import asyncio, importlib.util, json, os, shutil, signal, subprocess, sys, tempfile, threading, time, urllib.error, urllib.request
from http.server import ThreadingHTTPServer

import websockets
import daemon_lib
import socket_ticket_lib

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("pipeline_fakes", f"{HERE}/test-pipeline.py")
tp = importlib.util.module_from_spec(spec)
spec.loader.exec_module(tp)  # its main() runs only as a script
S, ROOT = tp.S, tp.ROOT

RECORD = '''#!/usr/bin/env python3
import os, struct, sys, time
d = os.path.dirname(os.path.abspath(__file__))
open(d + "/record.args", "w").write("\\n".join(sys.argv[1:]) + "\\n")
open(d + "/record.pids", "a").write(str(os.getpid()) + "\\n")
def frame(amp):
    return struct.pack("<640h", *[(amp if i % 20 < 10 else -amp) if amp else 0 for i in range(640)])
loud = 0
while True:
    if os.path.exists(d + "/say"):
        os.remove(d + "/say")
        loud = 16
    try:
        sys.stdout.buffer.write(frame(8000 if loud > 0 else 0))
        sys.stdout.buffer.flush()
    except BrokenPipeError:
        break
    loud -= 1
    time.sleep(0.04)
'''
PLAY = '#!/bin/sh\nd=$(dirname "$0")\nprintf \'%s\\n\' "$@" > "$d/play.args"\necho $$ >> "$d/play.pids"\nexec cat >> "$d/play.raw"\n'
PACTL = ('#!/bin/sh\nd=$(dirname "$0")\necho "$*" >> "$d/pactl.log"\ncase "$1" in\n  load-module) echo 42 ;;\n'
         '  list) cat "$d/$2-$3.txt" 2>/dev/null ;;\nesac\nexit 0\n')


def program(path, body):
    with open(path, "w") as f:
        f.write(body)
    os.chmod(path, 0o755)


def alive(pid):
    return os.path.exists(f"/proc/{pid}") and open(f"/proc/{pid}/stat").read().split(")")[-1].split()[0] != "Z"


def pids(path):
    try:
        return [int(x) for x in open(path).read().split()]
    except OSError:
        return []


def log(bin_dir):
    try:
        return open(f"{bin_dir}/pactl.log").read().splitlines()
    except OSError:
        return []


def call(method, path, body=None, token=None):
    req = urllib.request.Request(S["base"] + path, method=method, data=json.dumps(body).encode() if body is not None else None,
                                 headers={"Authorization": f"Bearer {token or S['token']}", "Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(req, timeout=10) as r:
            raw = r.read()
            return r.status, (json.loads(raw) if raw else None)
    except urllib.error.HTTPError as e:
        raw = e.read()
        return e.code, (json.loads(raw) if raw else None)


async def until(pred, what, seconds=10):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if pred():
            return True
        await asyncio.sleep(0.05)
    print("TIMEOUT:", what)
    return False


def state():
    return call("GET", "/api/voice/state")[1]


async def main():
    if not os.environ.get("KAGENT_NO_BUILD"):
        subprocess.run(["cargo", "build", "-q", "-p", "kagentd"], cwd=ROOT, check=True)
    home = tempfile.mkdtemp(prefix="kagent-voice-daemon-")
    bin_dir = f"{home}/bin"
    os.makedirs(bin_dir)
    program(f"{bin_dir}/pw-record", RECORD)
    program(f"{bin_dir}/pw-play", PLAY)
    program(f"{bin_dir}/pactl", PACTL)
    open(f"{bin_dir}/short-sources.txt", "w").write("7\tkagent_aec_source\tPipeWire\ts16le\tRUNNING\n")
    open(f"{bin_dir}/short-sinks.txt", "w").write("8\tkagent_aec_sink\tPipeWire\ts16le\tRUNNING\n")
    open(f"{bin_dir}/short-modules.txt", "w").write("19\tmodule-echo-cancel\taec_method=webrtc source_name=kagent_aec_source sink_name=kagent_aec_sink\n20\tmodule-echo-cancel\tsource_name=owners\n")
    lock = f"{home}/locked"
    env = daemon_lib.test_env(home, tp.DAEMON_PORT, KAGENT_FAKE_LOCKED=lock, KAGENT_AUDIO_BIN_DIR=bin_dir)
    chat = ThreadingHTTPServer(("127.0.0.1", tp.CHAT_PORT), tp.Chat)
    speech = ThreadingHTTPServer(("127.0.0.1", tp.SPEECH_PORT), tp.Speech)
    for s in (chat, speech):
        threading.Thread(target=s.serve_forever, daemon=True).start()
    daemon, checks, events = None, {}, []
    try:
        daemon = subprocess.Popen([os.path.join(ROOT, "target/debug/kagentd"), "serve"], env=env, stdout=subprocess.DEVNULL, stderr=open(f"{home}/kagentd.log", "wb"))
        S["base"] = f"http://127.0.0.1:{tp.DAEMON_PORT}"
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
        tp.api("POST", "/api/providers", {"templateId": "gemini", "apiKey": "fake-gemini-key-123456", "baseUrl": f"http://127.0.0.1:{tp.CHAT_PORT}/v1"})
        tp.api("PUT", "/api/settings", {"chatModel": "gemini::gemini-3.8-flash", "persona": {"name": "KAgent", "address": "Ana", "language": "auto"},
                                        "voice": {"engine": "pipeline", "pauseMedia": False, "sttProvider": "local", "sttUrl": f"http://127.0.0.1:{tp.SPEECH_PORT}/v1", "ttsProvider": "local", "ttsUrl": f"http://127.0.0.1:{tp.SPEECH_PORT}/v1", "ttsVoice": "alloy"}})

        # The page of the owner listens to the event bus, as the window does.
        ws = await websockets.connect(socket_ticket_lib.socket_url(S["base"], tp.DAEMON_PORT, S["token"], "events", None))

        async def read():
            async for raw in ws:
                events.append(json.loads(raw))
        reader = asyncio.create_task(read())

        # A crash left a module of KAgent's and the owner has one of his own: at the start only the first is unloaded.
        await until(lambda: "unload-module 19" in log(bin_dir), "the sweep at start")
        checks["start: a leftover echo-cancel module of KAgent is unloaded, the owner's own is not"] = "unload-module 19" in log(bin_dir) and "unload-module 20" not in log(bin_dir)

        # Refusals.
        code, body = call("POST", "/api/voice/start", {})
        checks["refused: the setting is `page` (the default): 409 and the sentence, no program started"] = code == 409 and "set to the window" in body["error"]["message"] and not pids(f"{bin_dir}/record.pids")
        tp.api("PUT", "/api/settings", {"voice": {"audio": "daemon"}})
        code, _ = call("POST", "/api/voice/start", {}, token="at_notatoken")
        checks["refused: an agent token gets 403 and no program starts"] = code == 403 and not pids(f"{bin_dir}/record.pids")
        code, body = call("POST", "/api/ui/tools/ui/call", {"input": {"action": "voice_start"}})
        checks["refused: the ui tool's voice_start is an error and no program starts"] = (body or {}).get("status") == "error" and "voice_start" not in json.dumps(body).split("must be one of")[-1] and not pids(f"{bin_dir}/record.pids")
        open(lock, "w").close()
        code, body = call("POST", "/api/voice/start", {})
        checks["refused: a locked screen: 409 and no program started"] = code == 409 and "locked" in body["error"]["message"] and not pids(f"{bin_dir}/record.pids")
        os.remove(lock)

        # A session: it hears, answers, and the answer is played.
        code, body = call("POST", "/api/voice/start", {})
        checks["start: 200 with the session and the echo state"] = code == 200 and body.get("audio") == "daemon" and body.get("echo") == "cancel" and bool(body.get("session"))
        session = (body or {}).get("session")
        await until(lambda: pids(f"{bin_dir}/record.pids"), "the recorder")
        rec = pids(f"{bin_dir}/record.pids")[0]
        args = open(f"{bin_dir}/record.args").read().splitlines()
        checks["start: the recorder runs with the KAgent name, the echo-cancel node and standard output"] = alive(rec) and args[-3:] == ["--target", "kagent_aec_source", "-"] and "{ application.name=KAgent media.name=\"KAgent voice\" node.name=kagent_voice_capture }" in args and not any(a.startswith("/") for a in args)
        checks["start: the echo-cancel module was loaded for the session"] = any(l.startswith("load-module module-echo-cancel aec_method=webrtc source_name=kagent_aec_source") for l in log(bin_dir))
        checks["start: the state says it runs"] = state()["running"] is True and state()["session"] == session
        code, _ = call("POST", "/api/voice/start", {})
        checks["a second start while one runs: 409 busy"] = code == 409
        S["queue"].append("what is my cpu temperature")
        open(f"{bin_dir}/say", "w").close()
        await until(lambda: any(e.get("type") == "voiceFrame" and e["frame"].get("type") == "turnComplete" for e in events), "the answer", 20)
        frames = [e["frame"] for e in events if e.get("type") == "voiceFrame" and e.get("sessionId") == session]
        checks["audio in: the utterance was heard (a transcript frame on the bus)"] = any(f.get("type") == "transcript" and f.get("who") == "user" and f.get("text") == "what is my cpu temperature" for f in frames)
        checks["audio in: the Brain got the words"] = "what is my cpu temperature" in tp.chat_texts()
        await until(lambda: os.path.exists(f"{bin_dir}/play.raw") and os.path.getsize(f"{bin_dir}/play.raw") >= 9600, "the played audio", 10)
        checks["audio out: the answer was played (24 kHz PCM16 into the player)"] = os.path.exists(f"{bin_dir}/play.raw") and os.path.getsize(f"{bin_dir}/play.raw") >= 9600 and "24000" in open(f"{bin_dir}/play.args").read().split()
        checks["audio out: the player was told the KAgent nodes"] = open(f"{bin_dir}/play.args").read().split()[-3:] == ["--target", "kagent_aec_sink", "-"]
        checks["frames reach the page: status, timing and the turn's end, and never the audio"] = {"status", "timing", "turnComplete"} <= {f.get("type") for f in frames} and "audio" not in {f.get("type") for f in frames}
        stored = tp.api("GET", f"/api/sessions/{session}")
        checks["the turn is in the session as a voice turn"] = any(m.get("role") == "user" and m.get("via") == "voice" for m in stored.get("messages", []))
        code, _ = call("POST", "/api/voice/mute", {"on": True})
        checks["mute: 204 and the state says muted"] = code == 204 and state()["muted"] is True

        # Stop: the programs are gone within a second.
        players = pids(f"{bin_dir}/play.pids")
        t = time.monotonic()
        code, _ = call("POST", "/api/voice/stop")
        gone = await until(lambda: not alive(rec) and not any(alive(p) for p in players), "the programs gone", 1.5)
        checks["stop: 204, and neither the recorder nor the player is left within a second"] = code == 204 and gone and time.monotonic() - t < 1.5
        await until(lambda: not state()["running"], "the state", 5)
        checks["stop: the state says it is over and the module was unloaded by its index"] = state()["running"] is False and log(bin_dir)[-1] == "unload-module 42"

        # The lock ends a session.
        n_rec = len(pids(f"{bin_dir}/record.pids"))
        code, _ = call("POST", "/api/voice/start", {})
        await until(lambda: len(pids(f"{bin_dir}/record.pids")) == n_rec + 1, "the second recorder")
        rec2 = pids(f"{bin_dir}/record.pids")[-1]
        open(lock, "w").close()
        ended = await until(lambda: not state()["running"] and not alive(rec2), "the lock ends the session", 6)
        os.remove(lock)
        checks["the screen lock ends the session and closes the microphone"] = code == 200 and ended

        # A recorder that dies ends the session, and it is not started again.
        n_rec = len(pids(f"{bin_dir}/record.pids"))
        code, _ = call("POST", "/api/voice/start", {})
        await until(lambda: len(pids(f"{bin_dir}/record.pids")) == n_rec + 1, "the third recorder")
        rec3 = pids(f"{bin_dir}/record.pids")[-1]
        os.kill(rec3, signal.SIGKILL)
        ended = await until(lambda: not state()["running"], "the death of the recorder is noticed", 6)
        await asyncio.sleep(1.0)
        checks["the death of the recorder ends the session, with an error frame, and nothing restarts it"] = code == 200 and ended and len(pids(f"{bin_dir}/record.pids")) == n_rec + 1 and any(e.get("type") == "voiceFrame" and e["frame"].get("status") == "error" for e in events)

        # A daemon's shutdown leaves nothing.
        n_rec = len(pids(f"{bin_dir}/record.pids"))
        n_play = len(pids(f"{bin_dir}/play.pids"))
        before = len([l for l in log(bin_dir) if l == "unload-module 42"])
        code, _ = call("POST", "/api/voice/start", {})
        await until(lambda: len(pids(f"{bin_dir}/record.pids")) == n_rec + 1, "the fourth recorder")
        rec4 = pids(f"{bin_dir}/record.pids")[-1]
        S["queue"].append("what is my cpu temperature")
        open(f"{bin_dir}/say", "w").close()
        await until(lambda: len(pids(f"{bin_dir}/play.pids")) > n_play, "a player running", 20)
        everything = [rec4] + pids(f"{bin_dir}/play.pids")[n_play:]
        daemon.send_signal(signal.SIGTERM)
        try:
            daemon.wait(timeout=15)
        except subprocess.TimeoutExpired:
            daemon.kill()
            daemon.wait()
        await asyncio.sleep(0.3)
        checks["daemon shutdown: no recorder or player is left, and the module is unloaded"] = not any(alive(p) for p in everything) and len([l for l in log(bin_dir) if l == "unload-module 42"]) == before + 1
        daemon = None
        reader.cancel()
    except Exception as e:  # the checks so far are still reported
        checks[f"the run did not finish: {e!r}"] = False
    finally:
        if daemon is not None:
            daemon.terminate()
            try:
                daemon.wait(timeout=10)
            except subprocess.TimeoutExpired:
                daemon.kill()
        for f in ("record.pids", "play.pids"):
            for p in pids(f"{bin_dir}/{f}"):
                if alive(p):
                    os.kill(p, signal.SIGKILL)
        shutil.rmtree(home, ignore_errors=True)
    bad = [k for k, v in checks.items() if not v]
    for k, v in checks.items():
        print("PASS" if v else "FAIL", k)
    print(f"VOICE IN THE DAEMON {'OK' if not bad else 'FAILED'}: {len(checks) - len(bad)}/{len(checks)} checks")
    return 0 if not bad else 1


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
