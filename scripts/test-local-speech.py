#!/usr/bin/env python3
"""Local speech (docs/specs/local-speech.md section 9) against a REAL debug daemon: a temporary KAGENT_HOME on a spare port, the debug
seam KAGENT_FAKE_SPEECH_HOST pointing the catalog's https://huggingface.co at a fake file server on loopback (a release build ignores
the seam), and a FAKE whisper-cli (a shell script in a temporary folder, never the real program). Checks:
- the doors: Install and Remove with no token, a wrong token and an agent token are refused, an agent cannot reach them through its own
  routes, and the fake file server has seen NOTHING;
- the owner without the licence tick is refused (400) and the server has still seen nothing; with it the file arrives and the card says
  installed;
- the Test row of speech to text runs the fake whisper in the real sandbox (bwrap) and shows its transcript;
- Remove deletes the model and leaves a planted neighbour file.
Run from the repo root after `cargo build -p kagentd`. Nothing of the owner's is touched; every folder made is removed."""
import base64, http.server, json, os, shutil, stat, subprocess, sys, tempfile, threading, time, urllib.error, urllib.request
import daemon_lib

ROOT = os.getcwd()
KAGENTD = f"{ROOT}/target/debug/kagentd"
PORT = daemon_lib.free_port()
BASE = f"http://127.0.0.1:{PORT}"
TINY = "/ggerganov/whisper.cpp/resolve/main/ggml-tiny.bin"
MODEL = b"a stand-in of ggml-tiny.bin, from this test, not a model"
home = tempfile.mkdtemp(prefix="kagent-local-speech-")
progs = tempfile.mkdtemp(prefix="kagent-local-speech-prog-")
results = {}
OWNER = {"v": ""}
SEEN = []


class Files(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        SEEN.append(self.path)
        if self.path != TINY:
            self.send_response(404)
            self.end_headers()
            return
        self.send_response(200)
        self.send_header("Content-Length", str(len(MODEL)))
        self.send_header("Content-Type", "application/octet-stream")
        self.end_headers()
        self.wfile.write(MODEL)

    def log_message(self, *a):
        pass


def api(method, path, body=None, token=None):
    req = urllib.request.Request(BASE + path, method=method, data=json.dumps(body).encode() if body is not None else None,
                                 headers={"Authorization": f"Bearer {OWNER['v'] if token is None else token}", "Content-Type": "application/json", "Host": f"127.0.0.1:{PORT}"})
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            data = r.read()
            return r.status, (json.loads(data) if data else {})
    except urllib.error.HTTPError as e:
        data = e.read()
        try:
            return e.code, (json.loads(data) if data else {})
        except ValueError:
            return e.code, {"raw": data.decode(errors="replace")}


def choice(view, engine, cid):
    e = next(x for x in view["engines"] if x["id"] == engine)
    return next(c for c in e["choices"] if c["id"] == cid)


files = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Files)
threading.Thread(target=files.serve_forever, daemon=True).start()
proc = None
try:
    fake_host = f"http://127.0.0.1:{files.server_address[1]}"
    env = daemon_lib.test_env(home, PORT, KAGENT_FAKE_SPEECH_HOST=fake_host)
    proc = subprocess.Popen([KAGENTD, "serve"], env=env, stdout=subprocess.DEVNULL, stderr=open(f"{home}-daemon.log", "wb"))
    for _ in range(150):
        if os.path.exists(f"{home}/config/token"):
            OWNER["v"] = open(f"{home}/config/token").read().strip()
            try:
                if api("GET", "/api/state")[0] == 200:
                    break
            except Exception:
                pass
        time.sleep(0.2)
    else:
        raise RuntimeError("the daemon did not start")

    s, made = api("POST", "/api/agent-tokens", {"name": "claude-code"})
    agent = made.get("token", "") if s == 201 else ""
    body = {"choice": "tiny", "licenceAccepted": True}
    s1, _ = api("POST", "/api/voice/local/whisper/install", body, token="")
    s2, _ = api("POST", "/api/voice/local/whisper/install", body, token="not-the-token")
    s3, _ = api("POST", "/api/voice/local/whisper/install", body, token=agent)
    s4, _ = api("DELETE", "/api/voice/local/whisper/tiny", token=agent)
    doors = (s1, s2, s3, s4)
    results[f"Install and Remove: no token and a wrong token 401, an agent token 403 (got {doors}, agent token made: {agent != ''})"] = agent != "" and doors == (401, 401, 403, 403)
    s5, _ = api("POST", "/api/agent/call", {"tool": "settings", "input": {"action": "set", "key": "voice.whisperProgram", "value": "/tmp/x"}}, token=agent)
    s6, _ = api("POST", "/api/agent/voice/local/whisper/install", body, token=agent)
    results["an agent reaches neither the settings tool nor an install route of its own"] = s5 >= 400 and s6 >= 400
    s7, said = api("POST", "/api/voice/local/whisper/install", {"choice": "tiny"})
    results["the owner without the licence tick: 400, it names the tick"] = s7 == 400 and "licenceAccepted" in json.dumps(said)
    results["the fake file server has seen nothing so far"] = SEEN == []

    s, view = api("POST", "/api/voice/local/whisper/install", body)
    ok = s == 202
    for _ in range(100):
        view = api("GET", "/api/voice/local")[1]
        if choice(view, "whisper", "tiny")["state"] in ("installed", "failed"):
            break
        time.sleep(0.1)
    c = choice(view, "whisper", "tiny")
    # The model goes into the models folder (models-folder.md section 11): the default ~/models of the daemon's HOME, which test_env keeps
    # inside the temporary folder; the records stay in <data>/speech.
    speech = f"{home}/home/models/kagent/speech"
    model = f"{speech}/whisper/ggml-tiny.bin"
    results["the owner's Install fetched exactly the catalog's file and it is installed"] = ok and c["state"] == "installed" and SEEN == [TINY] and open(model, "rb").read() == MODEL
    results["the view shows the licence first-hand data and no published checksum"] = c["licence"]["name"].startswith("MIT") and c["files"][0]["sha256"] is None and c["files"][0]["host"] == "127.0.0.1"
    mode = stat.S_IMODE(os.stat(f"{home}/data/speech").st_mode)
    results["the speech records folder is the user's only (0700)"] = mode == 0o700

    # The fake whisper: what it prints is the transcript; it also says it ran with no network and no home folder.
    prog = f"{progs}/whisper/bin/whisper-cli"
    os.makedirs(os.path.dirname(prog))
    # The folders above a program must not be writable by the group (the umask may allow it): 0755 each.
    for d in (f"{progs}/whisper", f"{progs}/whisper/bin"):
        os.chmod(d, 0o755)
    with open(prog, "w") as f:
        f.write("#!/bin/bash\nif (exec 3<>/dev/tcp/127.0.0.1/%d) 2>/dev/null; then n=open; else n=cut; fi\necho \"heard by the fake whisper, network $n, args $#\"\n" % PORT)
    os.chmod(prog, 0o755)
    s, _ = api("PUT", "/api/settings", {"voice": {"sttProvider": "local-whisper", "sttModel": "tiny", "whisperProgram": prog}})
    pcm = base64.b64encode(b"\0\0" * 16000).decode()
    s, t = api("POST", "/api/voice/test/stt", {"audio": pcm, "rate": 16000})
    results["the Test row runs the fake whisper in the sandbox (no network) with the fixed eleven arguments"] = s == 200 and t.get("text") == "heard by the fake whisper, network cut, args 11"
    leftovers = os.listdir(f"{home}/data/speech/run") if os.path.isdir(f"{home}/data/speech/run") else []
    results["the run's folder is removed after the run"] = leftovers == []

    with open(f"{speech}/whisper/notes.txt", "w") as f:
        f.write("the owner's")
    s, gone = api("DELETE", "/api/voice/local/whisper/tiny")
    results["Remove deletes the model and leaves the planted neighbour"] = s == 200 and gone.get("freedBytes") == len(MODEL) and not os.path.exists(model) and os.path.exists(f"{speech}/whisper/notes.txt")
    s, t = api("POST", "/api/voice/test/stt", {"audio": pcm, "rate": 16000})
    results[f"after Remove, speech to text says it is not installed (400, got {s})"] = s == 400 and "not installed" in json.dumps(t)
finally:
    if proc:
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except Exception:
            proc.kill()
    files.shutdown()
    shutil.rmtree(home, ignore_errors=True)
    shutil.rmtree(progs, ignore_errors=True)
    try:
        os.remove(f"{home}-daemon.log")
    except OSError:
        pass

bad = [k for k, v in results.items() if not v]
for k, v in results.items():
    print("PASS" if v else "FAIL", k)
print(f"LOCAL SPEECH {'OK' if not bad else 'FAILED'}: {len(results) - len(bad)}/{len(results)} checks")
sys.exit(1 if bad else 0)
