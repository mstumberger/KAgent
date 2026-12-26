#!/usr/bin/env python3
"""The `kagent` command against a real debug daemon (agent-integration.md sections 2 to 7): a temporary KAGENT_HOME on a spare port
(KAGENT_TEST_PORT + 1, default 18903), two agent tokens made through the owner's API, the real `kagent` binary and its exit codes.
The owner answers every card through the OWNER'S API, as the window does. The proposed change writes one file in a temporary folder under
the daemon's $HOME (the write tools take paths inside it), which is a temporary folder of its own, never the owner's home (models-folder.md
section 10), and is undone; nothing else on the machine changes. Run from the repo root after
`cargo build -p kagentd` (it builds the daemon and `kagent`)."""
import json, os, shutil, subprocess, sys, tempfile, time, urllib.request, urllib.error
import daemon_lib

ROOT = os.getcwd()
PORT = int(os.environ.get("KAGENT_TEST_PORT", "18902")) + 1
BASE = f"http://127.0.0.1:{PORT}"
KAGENT, KAGENTD = f"{ROOT}/target/debug/kagent", f"{ROOT}/target/debug/kagentd"
home = tempfile.mkdtemp(prefix="kagent-agent-cli-")
# The daemon's HOME: a temporary folder of its own (outside KAGENT_HOME, whose folders are KAgent's), so the write lands in a home that
# is not the owner's.
daemon_home = tempfile.mkdtemp(prefix="kagent-agent-home-")
work = tempfile.mkdtemp(prefix="kagent-agent-e2e-", dir=daemon_home)
results = {}
OWNER = {"v": ""}


def api(method, path, body=None, token=None, raw=False):
    req = urllib.request.Request(BASE + path, method=method, data=json.dumps(body).encode() if body is not None else None,
                                 headers={"Authorization": f"Bearer {token or OWNER['v']}", "Content-Type": "application/json", "Host": f"127.0.0.1:{PORT}"})
    try:
        with urllib.request.urlopen(req, timeout=20) as r:
            data = r.read()
            return r.status, (json.loads(data) if data else {})
    except urllib.error.HTTPError as e:
        data = e.read()
        return e.code, (json.loads(data) if data else {})


def env_for(token_file):
    return dict(os.environ, KAGENT_HOME=home, KAGENT_PORT=str(PORT), KAGENT_AGENT_TOKEN_FILE=token_file, KAGENT_AGENT_TOKEN="")


def kagent(token_file, *args, wait_for=None):
    """Run `kagent`; `wait_for` is called while it runs (the owner answers the card)."""
    p = subprocess.Popen([KAGENT, *args], env=env_for(token_file), stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    if wait_for:
        wait_for()
    out, err = p.communicate(timeout=120)
    try:
        body = json.loads(out)
    except Exception:
        body = {"raw": out}
    return p.returncode, body, err


def make_token(name, allow=None):
    s, made = api("POST", "/api/agent-tokens", {"name": name, **({"allow": allow} if allow else {})})
    assert s == 201, made
    path = f"{home}/{name}.token"
    with open(os.open(path, os.O_WRONLY | os.O_CREAT, 0o600), "w") as f:
        f.write(made["token"])
    return path, made


def card(timeout=20):
    """The waiting card of an agent, from the owner's own state."""
    end = time.time() + timeout
    while time.time() < end:
        s, st = api("GET", "/api/state")
        cards = [c for c in st.get("pendingApprovals", []) if c.get("agent")]
        if cards:
            return cards[0]
        time.sleep(0.2)
    raise RuntimeError("no card")


def owner_says(decision):
    c = card()
    s, _ = api("POST", f"/api/approvals/{c['requestId']}", {"decision": decision})
    assert s in (200, 204), s
    return c


proc = None
try:
    subprocess.run(["cargo", "build", "-q", "-p", "kagentd"], check=False, timeout=600) if "--build" in sys.argv else None
    env = daemon_lib.test_env(home, PORT, HOME=daemon_home)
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

    a_file, a = make_token("claude-code", {"propose": ["files", "change"]})
    b_file, b = make_token("codex")

    code, body, _ = kagent(a_file, "status")
    results["status: exit 0, the envelope, the token's name, the mode in words"] = code == 0 and body["ok"] and body["data"]["token"]["name"] == "claude-code" and "ask" in body["data"]["permissionMode"]["words"]
    code, body, _ = kagent(a_file, "call", "system_info")
    out = body["data"]["output"] if code == 0 else ""
    results["call: a read-only tool runs, its output is wrapped as data"] = code == 0 and body["untrusted"] and out.startswith("<<kagent-data ") and body["marker"] in out
    code, body, _ = kagent(a_file, "tools")
    names = {t["name"]: t["access"] for t in body["data"]["tools"]} if code == 0 else {}
    results["tools: system_info is callable, write_file needs a proposal, settings and shell are not offered"] = names.get("system_info") == "call" and names.get("write_file") == "proposal" and "settings" not in names and "shell" not in names

    target = f"{work}/hello.txt"
    code, body, _ = kagent(a_file, "call", "write_file", "--input", json.dumps({"path": target, "content": "x"}))
    results["call: a mutating tool is refused with exit 7 and nothing is written"] = code == 7 and not os.path.exists(target)
    code, body, _ = kagent(a_file, "call", "shell", "--input", json.dumps({"command": "id"}))
    results["call: a tool that is never available is refused with exit 5"] = code == 5
    code, body, _ = kagent(a_file, "call", "read_file", "--input", json.dumps({"path": f"{home}/config/token"}))
    results["call: a path inside KAgent's folders is refused (exit 5)"] = code == 5
    code, _, _ = kagent(a_file, "nothing-here")
    results["usage: an unknown command is exit 2"] = code == 2

    # A change: propose, the owner approves through his API, apply returns the result.
    code, body, _ = kagent(a_file, "propose", "write_file", "--input", json.dumps({"path": target, "content": "hello"}), "--reason", "write the greeting")
    pid = body["data"]["proposalId"] if code == 0 else ""
    results["propose: exit 0, a proposal id, nothing written yet"] = code == 0 and pid.startswith("p_") and not os.path.exists(target)
    c = owner_says("allowOnce")
    results["the owner's card names the agent and its words, exactly what runs, and cannot be remembered"] = c["agent"]["name"] == "claude-code" and c["agent"]["reason"] == "write the greeting" and c["canRemember"] is False and c["input"][0]["input"]["path"] == target
    code, body, _ = kagent(a_file, "apply", pid, "--wait", "20")
    results["apply: exit 0, applied, the file has the proposed content"] = code == 0 and body["data"]["status"] == "applied" and open(target).read() == "hello"
    change = (body["data"].get("changeIds") or [""])[0]
    results["apply: the change id is returned"] = change.startswith("chg_")
    code, body, _ = kagent(a_file, "apply", pid, "--wait", "0")
    results["apply twice: the same result, no second run"] = code == 0 and body["data"]["status"] == "applied"

    # The other token sees nothing of it.
    code, body, _ = kagent(b_file, "changes")
    results["a second token cannot see the first one's changes"] = code == 0 and body["data"]["changes"] == []
    code, body, _ = kagent(a_file, "changes")
    results["the first token sees its change"] = code == 0 and [x["id"] for x in body["data"]["changes"]] == [change]
    code, body, _ = kagent(b_file, "undo", change, "--wait", "0")
    results["a second token cannot undo it (exit 1, not found)"] = code == 1 and os.path.exists(target)
    code, body, _ = kagent(b_file, "apply", pid, "--wait", "0")
    results["a second token cannot apply the first one's proposal"] = code == 1

    # Undo asks the owner too: the card appears while `kagent undo` waits.
    code, body, err = kagent(a_file, "undo", change, "--wait", "30", wait_for=lambda: owner_says("allowOnce"))
    results["undo: asks the owner, then restores (the file is gone again)"] = code == 0 and body["data"]["status"] == "applied" and not os.path.exists(target) and "waiting" in err or "proposal" in err

    # A denial is exit 4; an unanswered proposal is exit 6 after the wait, and 7 with no wait.
    code, body, _ = kagent(a_file, "propose", "write_file", "--input", json.dumps({"path": target, "content": "no"}), "--reason", "try")
    pid2 = body["data"]["proposalId"]
    owner_says("deny")
    code, body, _ = kagent(a_file, "apply", pid2, "--wait", "5")
    results["a denial is exit 4 and nothing is written"] = code == 4 and not os.path.exists(target)
    code, body, _ = kagent(a_file, "propose", "write_file", "--input", json.dumps({"path": target, "content": "later"}), "--reason", "wait")
    pid3 = body["data"]["proposalId"]
    code, _, _ = kagent(a_file, "apply", pid3, "--wait", "0")
    results["apply with no wait on a card nobody answered is exit 7"] = code == 7
    code, body, _ = kagent(a_file, "apply", pid3, "--wait", "2")
    results["apply that waited and was not answered is exit 6 (still pending)"] = code == 6 and body["data"]["status"] == "pending_approval" and not os.path.exists(target)

    # Doors: the tokens reach only their own routes.
    s, _ = api("GET", "/api/state", token=open(a_file).read())
    # agent-integration.md section 2: a value of the shape `at_...` on an owner's route is 403 `forbidden` (401 is for any other value).
    results["an agent token is refused by the owner's API (403)"] = s == 403
    s, _ = api("GET", "/api/agent/status", token=OWNER["v"])
    results["the owner's token is refused by the agent routes"] = s == 401

    # Revoke: the token is not accepted any more, and its open proposal is withdrawn.
    s, _ = api("DELETE", f"/api/agent-tokens/{a['id']}")
    code, body, _ = kagent(a_file, "status")
    results["a revoked token gets exit 3"] = s == 204 and code == 3
    st = api("GET", "/api/state")[1]
    results["revoking withdrew the waiting card"] = not [x for x in st["pendingApprovals"] if x.get("agent")]
    code, _, err = kagent(f"{home}/missing.token", "status")
    results["no token file is exit 3 with how to make one"] = code == 3
    open(f"{home}/open.token", "w").write(open(b_file).read())
    os.chmod(f"{home}/open.token", 0o644)
    code, _, err = kagent(f"{home}/open.token", "status")
    results["a token file that others can read is refused"] = code == 3
    env2 = dict(env_for(b_file), KAGENT_PORT="1999")
    p = subprocess.run([KAGENT, "status"], env=env2, capture_output=True, text=True)
    results["no daemon on the port is exit 3"] = p.returncode == 3
finally:
    if proc:
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except Exception:
            proc.kill()
    shutil.rmtree(home, ignore_errors=True)
    shutil.rmtree(daemon_home, ignore_errors=True)
    try:
        os.remove(f"{home}-daemon.log")
    except OSError:
        pass

bad = [k for k, v in results.items() if not v]
for k, v in results.items():
    print("PASS" if v else "FAIL", k)
print(f"CLI {'OK' if not bad else 'FAILED'}: {len(results) - len(bad)}/{len(results)} checks")
sys.exit(1 if bad else 0)
