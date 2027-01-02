#!/usr/bin/env python3
"""The v0.0.4 routes against a real debug daemon (api.md sections 38 to 40): a temporary KAGENT_HOME on a spare port, the owner's token,
plain HTTP as the window sends it. No model, no mail server and no keyring of the owner's: the daemon's Ollama is a closed port, the mail
server's name does not resolve, HOME is a temporary folder, and the session bus of the daemon is a socket of this script that only
counts who connects (a keyring is reached over that bus): the secret routes must connect to nothing. Checked: the mailbox watch's routes (create, list, the switch's refusals,
the password, a Check that cannot connect, delete), the goal's routes on a conversation (set, the refusals, pause, resume, remove; the
goal turn itself fails for want of a model, which pauses the goal), the secret routes (an unknown card, the list, a value that is too
short) and that the daemon serves what it was built with. Run from the repo root after `cargo build -p kagentd`; the gate's suites
step runs it (gate_suites.py, DAEMON)."""
import json, os, shutil, signal, socket, subprocess, sys, tempfile, threading, time, traceback, urllib.request, urllib.error
import daemon_lib

# A TERM (the gate stopping its suites, Ctrl-C's sibling) ends the run as an exit does, so the `finally` below stops the daemon and
# removes the bus folder and the home: nothing stays under /tmp.
signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))

ROOT = os.getcwd()
PORT = daemon_lib.free_port()
BASE = f"http://127.0.0.1:{PORT}"
home = tempfile.mkdtemp(prefix="kagent-v004-")
results = {}
OWNER = {"v": ""}
# The session bus the daemon is given: a socket that takes a connection, counts it and closes it. Short path: a socket's name is
# at most 108 bytes, and the temporary folder of a gate run is long.
bus_dir = tempfile.mkdtemp(prefix="kb-", dir="/tmp")
BUS = {"path": os.path.join(bus_dir, "bus"), "seen": 0}


def fake_bus():
    server = socket.socket(socket.AF_UNIX)
    server.bind(BUS["path"])
    server.listen(16)

    def serve():
        while True:
            try:
                conn, _ = server.accept()
            except OSError:
                return
            BUS["seen"] += 1
            conn.close()

    threading.Thread(target=serve, daemon=True).start()
    return server
SECRET = "mail-pass Zg! 42 made up"


def api(method, path, body=None, raw=None):
    data = raw if raw is not None else (json.dumps(body).encode() if body is not None else None)
    kind = "text/plain" if raw is not None else "application/json"
    req = urllib.request.Request(BASE + path, method=method, data=data, headers={"Authorization": f"Bearer {OWNER['v']}", "Content-Type": kind, "Host": f"127.0.0.1:{PORT}"})
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            got = r.read()
            return r.status, (json.loads(got) if got else {})
    except urllib.error.HTTPError as e:
        got = e.read()
        try:
            return e.code, (json.loads(got) if got else {})
        except ValueError:
            return e.code, {"raw": got.decode(errors="replace")}


def words(answer):
    return json.dumps(answer)


def goal_of(session):
    return (api("GET", f"/api/sessions/{session}")[1].get("meta") or {}).get("goal")


def until(what, seconds=30):
    end = time.time() + seconds
    while time.time() < end:
        got = what()
        if got:
            return got
        time.sleep(0.2)
    return None


def mail():
    form = {"name": "invoices", "account": {"host": "imap.invalid", "user": "me@example.com"}, "senders": [{"address": "Billing@Example.org", "tools": ["ticket_add"]}],
            "auth": {"server": "mx.example.com"}, "what": "Say who wants what.", "deliver": ["desktop", "telegram"], "maxBytes": 5000, "policy": {"cooldownSec": 600, "maxPerDay": 7}}
    s, made = api("POST", "/api/mail-watches", dict(form, enabled=True))
    results["mail: a new watch is 201, off whatever was asked, with the fields as sent"] = s == 201 and made.get("enabled") is False and made.get("maxBytes") == 5000 and made.get("policy") == {"cooldownSec": 600, "maxPerDay": 7} and "telegram" in made.get("deliver", []) and "session" in made.get("deliver", [])
    wid = made.get("id", "none")
    results["mail: the view has a revision, no password and no signature"] = len(made.get("revision", "")) == 64 and made.get("hasPassword") is False and "mac" not in made
    s, bad = api("POST", "/api/mail-watches", dict(form, name="Bad Name"))
    results["mail: a name that is not allowed is 400 with the rule"] = s == 400 and "name" in words(bad)
    s, taken = api("POST", "/api/mail-watches", form)
    results["mail: a taken name is 409"] = s == 409
    s, listed = api("GET", "/api/mail-watches")
    results["mail: the list has the one watch and no problem"] = s == 200 and [w["id"] for w in listed["watches"]] == [wid] and listed["problem"] is None
    s, _ = api("PUT", f"/api/mail-watches/{wid}/enabled", {"enabled": True})
    results["mail: on without the revision is 400"] = s == 400
    s, _ = api("PUT", f"/api/mail-watches/{wid}/enabled", {"enabled": True, "revision": "0" * 64})
    results["mail: on with a stale revision is 409"] = s == 409
    s, why = api("PUT", f"/api/mail-watches/{wid}/enabled", {"enabled": True, "revision": made.get("revision")})
    results["mail: on without a password, a model and a Check is 409"] = s == 409 and "password" in words(why)
    s, _ = api("PUT", f"/api/mail-watches/{wid}/password", {"password": SECRET})
    s2, seen = api("GET", "/api/mail-watches")
    results["mail: the password is stored (204) and no answer holds it"] = s == 204 and seen["watches"][0]["hasPassword"] is True and SECRET not in words(seen)
    s, check = api("POST", f"/api/mail-watches/{wid}/check")
    results["mail: a Check of a server that cannot be reached says so and does not pass"] = s == 200 and check.get("passed") is False and check.get("connected") is False and bool(check.get("reason")) and SECRET not in words(check)
    s, off = api("PUT", f"/api/mail-watches/{wid}/enabled", {"enabled": False})
    results["mail: off in the off state is 200"] = s == 200 and off.get("enabled") is False
    s, dec = api("GET", f"/api/mail-watches/{wid}/decisions")
    results["mail: the decisions are an empty list"] = s == 200 and dec == {"decisions": []}
    s, _ = api("DELETE", f"/api/mail-watches/{wid}")
    s2, after = api("GET", "/api/mail-watches")
    results["mail: delete is 204, the watch is gone and a second delete is 404"] = s == 204 and after["watches"] == [] and api("DELETE", f"/api/mail-watches/{wid}")[0] == 404
    kept = subprocess.run(["grep", "-rl", SECRET, home], capture_output=True, text=True).stdout.strip()
    results["mail: after the delete no file of the daemon holds the password"] = kept == ""


def goal():
    s, made = api("POST", "/api/sessions", {"title": "goal"})
    sid = made.get("id", "none")
    results["goal: a conversation is made"] = s == 201
    base = f"/api/sessions/{sid}/goal"
    results["goal: an empty text, a limit of 51 and an unknown field are each 400"] = [api("PUT", base, b)[0] for b in ({"text": "  "}, {"text": "x", "maxTurns": 51}, {"text": "x", "more": 1})] == [400, 400, 400]
    results["goal: a conversation that is not there is 404"] = api("PUT", "/api/sessions/sess_none/goal", {"text": "x"})[0] == 404
    s, set_ = api("PUT", base, {"text": "Sort the photos", "maxTurns": 4})
    g = set_.get("goal", {})
    results["goal: set answers the active goal with its limit"] = s == 200 and g.get("state") == "active" and g.get("maxTurns") == 4 and g.get("text") == "Sort the photos"
    results["goal: a second goal is 409"] = api("PUT", base, {"text": "another"})[0] == 409
    # No model answers here: the goal turn fails, and a failed turn pauses the goal.
    paused = until(lambda: (lambda x: x if x and x.get("state") == "paused" else None)(goal_of(sid)))
    results["goal: the goal turn fails for want of a model and the goal is paused, in the conversation's meta"] = bool(paused) and paused.get("reason") == "the turn failed" and paused.get("turns") == 1
    results["goal: pause of a paused goal is 409"] = api("POST", f"{base}/pause")[0] == 409
    s, again = api("POST", f"{base}/resume", {"maxTurns": 6})
    results["goal: resume answers the active goal with the raised limit and the count kept"] = s == 200 and again.get("goal", {}).get("state") == "active" and again["goal"].get("maxTurns") == 6 and again["goal"].get("turns") == 1
    until(lambda: (lambda x: x if x and x.get("state") == "paused" else None)(goal_of(sid)))
    results["goal: resume below the count is 409"] = api("POST", f"{base}/resume", {"maxTurns": 2})[0] == 409
    had = goal_of(sid)
    s, _ = api("DELETE", base)
    results["goal: remove is 204, the meta has no goal and a second remove is 404"] = s == 204 and bool(had) and goal_of(sid) is None and api("DELETE", base)[0] == 404
    audit = open(f"{home}/data/audit.jsonl").read() if os.path.exists(f"{home}/data/audit.jsonl") else ""
    # "end" is the record of a goal turn that ended the goal's run (here: it failed).
    results["goal: the audit log has set, end, resume and remove without the goal's text"] = all(f'"goal":"{a}"' in audit for a in ("set", "end", "resume", "remove")) and "Sort the photos" not in audit


def secrets():
    s, _ = api("POST", "/api/secret-request/nocard", raw=b"a made up value 1234")
    results["secret: a value for a card that does not exist is 404 and is not echoed"] = s == 404 and "made up value" not in words(_)
    results["secret: dismissing a card that does not exist is 404"] = api("DELETE", "/api/secret-request/nocard")[0] == 404
    # A daemon with a home of its own uses no keyring (secret-request.md section 5): the list is empty, a delete is refused before
    # anything is looked up, and neither opens a connection to the bus a keyring is reached over.
    before = BUS["seen"]
    s, listed = api("GET", "/api/agent-secrets")
    results["secret: the list of a home of its own is empty"] = s == 200 and listed == {"secrets": []}
    s, said = api("DELETE", "/api/agent-secrets/not-there")
    results["secret: deleting a name is 503, no keyring is used here"] = s == 503 and "no keyring" in words(said)
    time.sleep(0.5)
    results["secret: neither route connected to the bus of a keyring"] = BUS["seen"] == before
    kept = subprocess.run(["grep", "-rl", "a made up value 1234", home], capture_output=True, text=True).stdout.strip()
    results["secret: the refused value is in no file of the daemon"] = kept == ""


proc, bus, crashed = None, None, None
try:
    bus = fake_bus()
    # Both ways a program finds the session bus lead to the counting socket, never to the owner's.
    env = daemon_lib.test_env(home, PORT, DBUS_SESSION_BUS_ADDRESS=f"unix:path={BUS['path']}", XDG_RUNTIME_DIR=bus_dir)
    env.pop("KAGENT_KEYRING", None)
    # The counter itself: one connection of this script's own is seen.
    with socket.socket(socket.AF_UNIX) as probe:
        probe.connect(BUS["path"])
    time.sleep(0.2)
    results["the counting bus counts a connection"] = BUS["seen"] == 1
    proc = subprocess.Popen([f"{ROOT}/target/debug/kagentd", "serve"], env=env, stdout=subprocess.DEVNULL, stderr=open(f"{home}-daemon.log", "wb"))
    for _ in range(200):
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
    mail()
    goal()
    secrets()
    log = open(f"{home}-daemon.log", errors="replace").read()
    results["no password and no refused value in the daemon's log"] = SECRET not in log and "a made up value 1234" not in log
    results["the daemon did not panic"] = "panicked" not in log
except Exception:
    # What was checked so far can all be true: the home and the log are kept, and the run fails.
    crashed = traceback.format_exc()
    results["the suite ran to its end"] = False
finally:
    if proc:
        proc.terminate()
        try:
            proc.wait(timeout=20)
        except subprocess.TimeoutExpired:
            proc.kill()
    if bus:
        bus.close()
    shutil.rmtree(bus_dir, ignore_errors=True)
    failed = [k for k, v in results.items() if not v]
    if not failed:
        shutil.rmtree(home, ignore_errors=True)
        if os.path.exists(f"{home}-daemon.log"):
            os.remove(f"{home}-daemon.log")

if crashed:
    print(crashed)
print(f"(connections to the counting bus in all, one of them this script's own: {BUS['seen']})")
for name, ok in results.items():
    print(("PASS " if ok else "FAIL ") + name)
print(f"{'OK' if not failed else 'FAILED'}: {len(results) - len(failed)}/{len(results)} checks" + ("" if not failed else f"; the daemon's home is kept at {home}"))
sys.exit(1 if failed else 0)
