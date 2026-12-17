#!/usr/bin/env python3
"""A test daemon never talks to the real Ollama (daemon_lib.py, crates/kagentd/src/seams.rs KAGENT_FAKE_OLLAMA).
"The real address" is stood in for by a listener on a temporary port that the daemon is told is the Ollama provider's address (what the
default 127.0.0.1:11434 would be on a machine); the configured stand-in is a second listener. After the daemon was asked about its local
models, the stand-in was asked and the other listener was not. Needs the debug build (target/debug/kagentd); no network beyond loopback.
Run from the repo root. The owner's daemon on 7878 is not touched: this one has its own port and home."""
import json, os, shutil, socket, subprocess, sys, tempfile, threading, time, urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import daemon_lib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def listener(name):
    hits = []

    class H(BaseHTTPRequestHandler):
        def do_GET(self):
            hits.append(self.path)
            body = json.dumps({"version": "0.9.0", "models": []}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *a):
            pass

    server = ThreadingHTTPServer(("127.0.0.1", 0), H)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server, hits, f"http://127.0.0.1:{server.server_address[1]}"


def spare_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def call(port, token, method, path, body=None):
    req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", method=method, data=json.dumps(body).encode() if body is not None else None,
                                 headers={"Authorization": f"Bearer {token}", "Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=15) as r:
        return json.loads(r.read() or b"null")


def main():
    results = {}
    real_srv, real_hits, real = listener("real")
    stand_srv, stand_hits, stand = listener("stand-in")
    home, port, proc = tempfile.mkdtemp(prefix="kagent-isolation-"), spare_port(), None
    try:
        env = daemon_lib.test_env(home, port=port, ollama=stand)
        proc = subprocess.Popen([f"{ROOT}/target/debug/kagentd", "serve"], env=env, stdout=subprocess.DEVNULL, stderr=open(f"{home}/daemon.log", "wb"))
        token = None
        for _ in range(100):
            try:
                token = open(f"{home}/config/token").read().strip()
                call(port, token, "GET", "/api/state")
                break
            except Exception:
                time.sleep(0.2)
        else:
            print("the daemon did not start; see", f"{home}/daemon.log")
            return 1
        # The Ollama provider of this home points at "the real address": without the seam that is what the daemon would probe.
        call(port, token, "POST", "/api/providers", {"templateId": "ollama", "baseUrl": real + "/v1"})
        results["the Ollama provider of the test home is at the stand-in for the real address"] = real in json.dumps(call(port, token, "GET", "/api/providers"))
        view = call(port, token, "GET", "/api/local-models")
        results["the local models page asked the configured stand-in"] = len(stand_hits) > 0 and view["ollama"]["baseUrl"] == stand
        results["nothing asked the address of the Ollama provider (the real address)"] = real_hits == []
        results["daemon_lib.test_env gives a closed loopback address by default, never 11434"] = ":11434" not in daemon_lib.closed_base()
    finally:
        if proc:
            proc.terminate()
            try:
                proc.wait(10)
            except subprocess.TimeoutExpired:
                proc.kill()
        real_srv.shutdown()
        stand_srv.shutdown()
        shutil.rmtree(home, ignore_errors=True)
    bad = [k for k, v in results.items() if not v]
    for k, v in results.items():
        print(("PASS " if v else "FAIL ") + k)
    print(f"ISOLATION {'OK' if not bad else 'FAILED'}: {len(results) - len(bad)}/{len(results)} checks")
    return 1 if bad else 0


sys.exit(main())
