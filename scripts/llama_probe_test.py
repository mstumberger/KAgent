"""Self-test of scripts/llama-probe.py: a throwaway fake server on 127.0.0.1 (port 0), fake /proc and /sys trees, recorded nvidia-smi text.
No GPU, no network, no real llama-server; the real ports 8080, 7878 and 11434 are never used."""
import http.server
import json
import os
import tempfile
import threading
import urllib.error

# nvidia-smi output: from documentation (docs.nvidia.com/deploy/nvidia-smi/index.html, "csv" format with noheader,nounits), not recorded.
GPU_TEXT = ("0, NVIDIA GeForce RTX 3060, 0, 0, 10500, 12288, 1912, 7300, P2, 52, 80.12, 16, 4, 0x0000000000000000\n"
            "1, NVIDIA GeForce RTX 3060, 3, 1, 10100, 12288, 210, 405, P8, 47, 15.50, 4, 3, 0x0000000000000001\n")
APPS_TEXT = "GPU-aaaa, 4242, /usr/bin/llama-server, 10000\nGPU-bbbb, 777, /opt/conda/bin/python3, 104\n"


def fake_runner(argv):
    assert argv[0] == "nvidia-smi" and len(argv) == 3 and argv[2] == "--format=csv,noheader,nounits"
    if argv[1].startswith("--query-gpu="):
        return 0, GPU_TEXT
    if argv[1].startswith("--query-compute-apps="):
        return 0, APPS_TEXT
    raise AssertionError(argv)


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)


def fake_tree(root):
    proc, sysd = os.path.join(root, "proc"), os.path.join(root, "sys")
    write(proc + "/loadavg", "1.50 1.20 0.90 2/500 999\n")
    write(proc + "/vmstat", "pswpin 10\npswpout 20\n")
    write(proc + "/meminfo", "MemAvailable: 20480000 kB\nSwapTotal: 8192000 kB\nSwapFree: 8000000 kB\n")
    write(proc + "/100/stat", "100 (kwin_wayland) S 1 1 1 0 0 0 0 0 0 0 5 5 0 0\n")
    write(proc + "/200/stat", "200 (a (odd) name) S 1 1 1 0 0 0 0 0 0 0 1 1 0 0\n")
    for i, f in enumerate(("2000000", "3000000")):
        d = f"{sysd}/devices/system/cpu/cpu{i}/cpufreq"
        write(d + "/scaling_governor", "powersave\n")
        write(d + "/scaling_cur_freq", f + "\n")
    write(sysd + "/devices/system/cpu/cpu0/cpufreq/energy_performance_preference", "balance_performance\n")
    write(sysd + "/firmware/acpi/platform_profile", "balanced\n")
    write(sysd + "/class/thermal/thermal_zone0/type", "x86_pkg_temp\n")
    write(sysd + "/class/thermal/thermal_zone0/temp", "61000\n")
    return proc, sysd


def check(cond, msg):
    if not cond:
        raise AssertionError(msg)


def self_test(P):
    S = P.S
    seen = {"paths": [], "auth": [], "bodies": []}
    speed = {"v": 61.0}

    class Fake(http.server.BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            n = int(self.headers.get("Content-Length", 0))
            body = json.loads(self.rfile.read(n))
            seen["paths"].append(self.path)
            seen["auth"].append(self.headers.get("Authorization"))
            seen["bodies"].append(body)
            if self.path.startswith("/redirect"):
                self.send_response(302)
                self.send_header("Location", "http://127.0.0.1:1/elsewhere")
                self.end_headers()
                return
            out = json.dumps({"content": "x", "timings": {"predicted_per_second": speed["v"], "prompt_per_second": 150.0,
                                                           "predicted_n": body["n_predict"], "prompt_n": 18}}).encode()
            self.send_response(200)
            self.send_header("Content-Length", str(len(out)))
            self.end_headers()
            self.wfile.write(out)

    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fake)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{srv.server_port}"
    tmp = tempfile.mkdtemp(prefix="kagent-h-probe-")
    try:
        # loopback only
        for bad in ("http://192.168.1.5:8080", "http://example.com", "https://127.0.0.1:1", "http://user:pw@127.0.0.1:1", "ftp://127.0.0.1"):
            check(not P.loopback(bad), f"{bad} must be refused")
        for good in ("http://127.0.0.1:1", "http://[::1]:1", "http://localhost:1"):
            check(P.loopback(good), f"{good} must be accepted")
        try:
            P.complete("http://10.0.0.1:8080", 8)
            raise AssertionError("a non-loopback address was used")
        except ValueError:
            pass
        # no redirect, no proxy
        os.environ["http_proxy"] = os.environ["HTTP_PROXY"] = "http://127.0.0.1:1"
        try:
            P.complete(url + "/redirect", 8)
            raise AssertionError("a redirect was followed")
        except urllib.error.HTTPError as e:
            check(e.code == 302, "redirect must surface as the 302")
        # request: bounded, fixed, key from the environment only
        os.environ["LLAMA_PROBE_API_KEY"] = "secret-test-key"
        t = P.complete(url, 100000)
        check(seen["bodies"][-1]["n_predict"] == P.MAX_TOKENS and seen["bodies"][-1]["prompt"] == P.PROMPT, "tokens bounded, prompt fixed")
        check(seen["bodies"][-1]["seed"] == 42 and seen["bodies"][-1]["cache_prompt"] is False, "fixed seed, no cache")
        check(seen["auth"][-1] == "Bearer secret-test-key" and t["predicted_per_second"] == 61.0, "key sent, timings read")
        check(set(seen["paths"]) <= {"/redirect/completion", "/completion"}, "only POST /completion")
        # facts
        g = S.gpu_facts(fake_runner)
        check(g["gpus"][1]["pstate"] == "P8" and g["gpus"][0]["clocks.sm"] == 1912.0 and len(g["compute_apps"]) == 2, "gpu parse")
        check(g["memory_not_in_compute_list_mib"] == 10500 + 10100 - 10104.0, "memory outside the compute list")
        nog = S.gpu_facts(lambda argv: (127, ""))
        check(nog["gpus"].startswith("not measured") and nog["compute_apps"] == "not measured", "no nvidia-smi: not measured")
        proc, sysd = fake_tree(tmp)
        c = S.cpu_facts(sysd)
        check(c["governors"] == ["powersave"] and c["mhz"]["mean"] == 2500 and c["platform_profile"] == "balanced", "cpu facts")
        check(S.thermal_facts(sysd) == {"x86_pkg_temp": 61.0} and S.loadavg(proc) == [1.5, 1.2, 0.9], "thermal, load")
        check(S.vmstat(proc) == {"pswpin": 10, "pswpout": 20} and S.meminfo(proc)["SwapTotal"] == 8000, "vmstat, meminfo")
        t0 = S.proc_ticks(proc)
        check(t0["200"][0] == "a (odd) name", "comm with brackets")
        write(proc + "/100/stat", "100 (kwin_wayland) S 1 1 1 0 0 0 0 0 0 0 55 45 0 0\n")
        top = S.top_cpu(t0, S.proc_ticks(proc), 2.0)
        check(top["top"][0]["name"] == "kwin_wayland" and top["top"][0]["cpu_percent"] == 45.0 and top["graphics"][0]["pid"] == "100", "top cpu")
        # two labelled runs, the file, the report
        out = os.path.join(tmp, "out", "facts.md")
        for label, v in (("quiet", 61.0), ("browser-video", 36.0), ("quiet", 62.0)):
            speed["v"] = v
            P.append_run(out, P.record_run(url, label, 3, 64, runner=fake_runner, proc_root=proc, sys_root=sysd))
        text = P.write_report(out)
        check("Largest effect: `browser-video` slows generation by" in text and "61.5" in text and "36.0" in text, "report names the condition: " + text)
        again = P.write_report(out)
        with open(out, encoding="utf-8") as f:
            doc = f.read()
        check(doc.count(P.START) == 1 and doc.count("## Run:") == 3 and again == text and "secret-test-key" not in doc, "file stable, no key")
        speed["v"] = 60.0
        P.append_run(out, P.record_run(url, "noise", 3, 64, runner=fake_runner, proc_root=proc, sys_root=sysd))
        check("NO condition is named" in P.report([r for r in P.load_runs(out) if r["label"] != "browser-video"]), "noise is not named")
        check("need at least two" in P.report(P.load_runs(out)[:1]), "one label is not enough")
    finally:
        srv.shutdown()
        import shutil
        shutil.rmtree(tmp, ignore_errors=True)
        os.environ.pop("LLAMA_PROBE_API_KEY", None)
    print("self-test ok")
    return 0
