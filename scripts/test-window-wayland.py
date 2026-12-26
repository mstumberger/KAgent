#!/usr/bin/env python3
"""KAgent's own window (the Tauri host) on Wayland, in a nested, virtual kwin_wayland (docs/specs/shell.md section 10.15). Not a gate suite:
run it before a pull request that touches window/ (it needs kwin_wayland and takes about four minutes).

Safety: it re-runs itself under `dbus-run-session` with a private bus, an environment built from a short list (nothing of the owner's
session: no DISPLAY, WAYLAND_DISPLAY, XAUTHORITY or bus address), and every XDG folder and HOME in one temporary folder. It checks that
before it starts anything and stops otherwise. The compositor is `kwin_wayland --virtual` (no real output) on a socket in that temporary
runtime folder; the host gets WebKit's fake microphone (KAGENT_WINDOW_MOCK_CAPTURE, debug builds), no sound server; the daemon is a
throwaway `kagentd` on a free port with a temporary KAGENT_HOME (daemon_lib.py). Every process it starts is stopped by its PID.

First half, the host alone with a probe page: M0 a hide really hides (KWin no longer has the window within 500 ms), M1 a frame within
250 ms of every show (20 cycles 1 s apart, and one after a hide of 120 s), M2 the page's state is kept (no reload), M3 the microphone
track stays live and its frames keep coming, a new getUserMedia is granted by the host's handler. Recorded, not failed: a switch of a
hidden window with the veil, the veil's opacity and the widget's traits as KWin sees them (GTK 3 does not set them on Wayland).
Second half, the real page from a real daemon (windowHost tauri, windowCloseAfterSecs 300): hide and show through the API keep the one
host, KWin drops and gets back the window, and the compositor gets a new frame after each show.

How KWin's view is read: a KWin script on the private bus `print()`s JSON lines, read from kwin's stderr (QT_LOGGING_RULES).
Run from the repo root after `cargo build -p kagentd` and `CARGO_TARGET_DIR=target cargo build --manifest-path window/Cargo.toml`
(both land in target/debug) and a build of web/ (web/dist)."""
import hashlib, json, os, shutil, signal, subprocess, sys, tempfile, threading, time, urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ROOT = os.getcwd()
INNER = os.environ.get("KAGENT_WINDOW_WL_INNER")
KEEP = ("PATH", "LANG", "LANGUAGE", "LC_ALL", "LC_CTYPE", "USER", "LOGNAME", "SHELL", "TERM")
HOST = f"{ROOT}/target/debug/kagent-window"
DAEMON = f"{ROOT}/target/debug/kagentd"


def outer():
    for b in (HOST, DAEMON, f"{ROOT}/web/dist/index.html"):
        if not os.path.exists(b):
            print(f"missing {b}: build it first (see the top of this file)")
            return 2
    if not shutil.which("kwin_wayland") or not shutil.which("dbus-run-session") or not shutil.which("gdbus"):
        print("needs kwin_wayland, dbus-run-session and gdbus")
        return 2
    tmp = tempfile.mkdtemp(prefix="kagent-window-wl-")
    try:
        conf = f"{tmp}/bus.conf"
        open(conf, "w").write("""<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>""")
        env = {k: os.environ[k] for k in KEEP if k in os.environ}
        env.update(KAGENT_WINDOW_WL_INNER=tmp, HOME=tmp, KAGENT_WL_OWNER_BUS=hashlib.sha256(os.environ.get("DBUS_SESSION_BUS_ADDRESS", "").encode()).hexdigest())
        p = subprocess.Popen(["dbus-run-session", f"--config-file={conf}", "--", sys.executable, "-I", os.path.abspath(__file__)], env=env, cwd=ROOT)
        open(f"{tmp}/pids", "a").write(f"{p.pid}\n")
        try:
            return p.wait(timeout=900)
        except subprocess.TimeoutExpired:
            print("FAIL the check took longer than 900 s")
            return 1
    finally:
        # Whatever is left of what this run started, by PID only.
        for line in open(f"{tmp}/pids").read().split() if os.path.exists(f"{tmp}/pids") else []:
            try:
                os.kill(int(line), signal.SIGKILL)
            except ProcessLookupError:
                pass
        shutil.rmtree(tmp, ignore_errors=True)


EV, LOCK, CMD = [], threading.RLock(), []
PAGE = """<!doctype html><title>KAgent</title><body style="margin:0;background:#235;color:#fff;height:3000px">
<input id=t><div id=s style="height:300px;width:400px;overflow:auto"><div style="height:4000px">scroll</div></div><canvas id=c width=200 height=200></canvas>
<script>
const marker = Math.random().toString(36).slice(2), T = document.getElementById('t'), S = document.getElementById('s');
T.value = 'typed ' + marker; S.scrollTop = 777;
const post = o => fetch('/ev', {method: 'POST', body: JSON.stringify(o)}).catch(() => {});
let n = 0; const cx = document.getElementById('c').getContext('2d');
function f() { n++; cx.fillStyle = n % 2 ? '#f80' : '#08f'; cx.fillRect(0, 0, 200, 200); post({k: 'raf', t: Date.now()}); requestAnimationFrame(f); }
requestAnimationFrame(f);
let frames = 0, track = null, err = null;
(async () => { try {
  const s = await navigator.mediaDevices.getUserMedia({audio: true}); track = s.getAudioTracks()[0];
  const ctx = new AudioContext(); await ctx.audioWorklet.addModule('/worklet.js');
  const node = new AudioWorkletNode(ctx, 'count'); node.port.onmessage = e => { frames = e.data; };
  const g = ctx.createGain(); g.gain.value = 0; ctx.createMediaStreamSource(s).connect(node); node.connect(g); g.connect(ctx.destination);
} catch (e) { err = String(e); } })();
setInterval(async () => {
  const nav = performance.getEntriesByType('navigation')[0];
  post({k: 'state', t: Date.now(), marker, input: T.value, scroll: S.scrollTop, nav: nav && nav.type, track: track && track.readyState, frames, err, vis: document.visibilityState});
  try { if (await (await fetch('/cmd')).text() === 'gum2') {
    try { const s2 = await navigator.mediaDevices.getUserMedia({audio: true}); post({k: 'gum2', ok: s2.getAudioTracks()[0].readyState === 'live'}); s2.getTracks().forEach(x => x.stop()); }
    catch (e) { post({k: 'gum2', ok: false}); } } } catch (e) {}
}, 250);
</script>"""
WORKLET = """class C extends AudioWorkletProcessor { constructor() { super(); this.n = 0; this.c = 0; }
process(i) { if (i[0] && i[0][0]) this.n += i[0][0].length; if (++this.c % 32 === 0) this.port.postMessage(this.n); return true; } }
registerProcessor('count', C);"""


class Probe(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def _send(self, body, ctype):
        b = body.encode()
        self.send_response(200)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(b)))
        self.end_headers()
        self.wfile.write(b)

    def do_GET(self):
        if self.path.startswith("/worklet.js"):
            return self._send(WORKLET, "text/javascript")
        if self.path.startswith("/cmd"):
            with LOCK:
                return self._send(CMD.pop(0) if CMD else "", "text/plain")
        return self._send(PAGE, "text/html")

    def do_POST(self):
        try:
            o = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))))
            with LOCK:
                EV.append(o)
        except ValueError:
            pass
        self._send("{}", "application/json")


# KWin's view: every window added, removed, minimized, its traits, and a damage (a new buffer): the first after a pause of 100 ms, then one every 250 ms.
WATCH = """function info(w) { return {pid: w.pid, cap: w.caption, rc: w.resourceClass, min: w.minimized, op: w.opacity, ka: w.keepAbove, oad: w.onAllDesktops, st: w.skipTaskbar, x11: !!w.x11}; }
function out(e, w) { print("KWS " + JSON.stringify({e: e, t: Date.now(), w: info(w)})); }
function watch(w) { out("added", w);
  w.minimizedChanged.connect(function () { out("min", w); });
  var last = 0, said = 0; w.damaged.connect(function () { var t = Date.now(); if (t - last > 100 || t - said > 250) { out("dmg", w); said = t; } last = t; }); }
workspace.windowAdded.connect(watch);
workspace.windowRemoved.connect(function (w) { out("removed", w); });
var l = workspace.windowList(); for (var i = 0; i < l.length; i++) watch(l[i]);"""
DUMP = """var l = workspace.windowList(); for (var i = 0; i < l.length; i++) print("KWS " + JSON.stringify({e: "dump", t: Date.now(), w: {pid: l[i].pid, op: l[i].opacity, ka: l[i].keepAbove, oad: l[i].onAllDesktops, st: l[i].skipTaskbar}}));"""


def gdbus(path, method, *args):
    return subprocess.run(["gdbus", "call", "--session", "--dest", "org.kde.KWin", "--object-path", path, "--method", method, *args], capture_output=True, text=True, timeout=10)


def kwin_script(tmp, name, text):
    open(f"{tmp}/{name}.js", "w").write(text)
    sid = gdbus("/Scripting", "org.kde.kwin.Scripting.loadScript", f"{tmp}/{name}.js", name).stdout.strip().strip("(),").strip()
    ok = sid.isdigit() and gdbus(f"/Scripting/Script{sid}", "org.kde.kwin.Script.run").returncode == 0
    return ok


def kws(log):
    out = []
    for line in open(log, errors="replace"):
        i = line.find("KWS {")
        if i >= 0:
            try:
                out.append(json.loads(line[i + 4:].strip()))
            except ValueError:
                pass
    return out


def bus_names():
    return subprocess.run(["gdbus", "call", "--session", "--dest", "org.freedesktop.DBus", "--object-path", "/org/freedesktop/DBus", "--method", "org.freedesktop.DBus.ListNames"],
                          capture_output=True, text=True, timeout=10).stdout


def inner():
    tmp, results = INNER, {}
    pids = open(f"{tmp}/pids", "a")
    started = lambda p: (pids.write(f"{p.pid}\n"), pids.flush(), p)[2]
    xdg = {k: f"{tmp}/{k}" for k in ("config", "data", "cache", "state", "run")}
    for p in xdg.values():
        os.makedirs(p, mode=0o700, exist_ok=True)
    sock = f"kagent-wl-{os.getpid()}"
    base = {k: os.environ[k] for k in KEEP if k in os.environ}
    base.update(HOME=tmp, XDG_CONFIG_HOME=xdg["config"], XDG_DATA_HOME=xdg["data"], XDG_CACHE_HOME=xdg["cache"], XDG_STATE_HOME=xdg["state"], XDG_RUNTIME_DIR=xdg["run"],
                DBUS_SESSION_BUS_ADDRESS=os.environ["DBUS_SESSION_BUS_ADDRESS"], PULSE_SERVER="/nonexistent")
    names = bus_names()
    safe = {"the bus is a private one, not the owner's": hashlib.sha256(os.environ["DBUS_SESSION_BUS_ADDRESS"].encode()).hexdigest() != os.environ.get("KAGENT_WL_OWNER_BUS"),
            "no KWin and no Plasma on that bus before the nested kwin": "org.kde.KWin" not in names and "plasmashell" not in names,
            "no DISPLAY, WAYLAND_DISPLAY or XAUTHORITY of the owner's session": all(os.environ.get(k) is None for k in ("DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY"))}
    results.update(safe)
    if not all(safe.values()):
        return finish(results)
    klog = f"{tmp}/kwin.log"
    kw = started(subprocess.Popen(["kwin_wayland", "--virtual", "--socket", sock, "--width", "1600", "--height", "1000", "--no-lockscreen"],
                                  env=dict(base, QT_LOGGING_RULES="kwin_scripting.debug=true", LIBGL_ALWAYS_SOFTWARE="1"), stdout=subprocess.DEVNULL, stderr=open(klog, "wb")))
    host = daemon = None
    try:
        for _ in range(150):
            if os.path.exists(f"{xdg['run']}/{sock}") and "org.kde.KWin" in bus_names():
                break
            time.sleep(0.1)
        results["the nested kwin's socket is in the temporary runtime folder"] = os.path.exists(f"{xdg['run']}/{sock}")
        results["KWin's script runs on the private bus"] = kwin_script(tmp, "kagentwatch", WATCH)
        if not all(results.values()):
            return finish(results)
        henv = dict(base, WAYLAND_DISPLAY=sock, GDK_BACKEND="wayland", KAGENT_WINDOW_MOCK_CAPTURE="1")
        host_alone(tmp, henv, klog, results, started)
        daemon_half(tmp, henv, klog, results, started)
    finally:
        kw.terminate()
        try:
            kw.wait(timeout=8)
        except subprocess.TimeoutExpired:
            kw.kill()
    return finish(results)


def host_alone(tmp, henv, klog, results, started):
    srv = ThreadingHTTPServer(("127.0.0.1", 0), Probe)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    out = []
    host = started(subprocess.Popen([HOST], env=henv, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True))
    threading.Thread(target=lambda: [out.append(l.strip()) for l in host.stdout], daemon=True).start()

    def send(o):
        t = time.time()
        host.stdin.write(json.dumps(o) + "\n")
        host.stdin.flush()
        return t

    def states(since=0):
        with LOCK:
            return [e for e in EV if e.get("k") == "state" and e["t"] >= since]

    def rafs(since):
        with LOCK:
            return sorted(e["t"] for e in EV if e.get("k") == "raf" and e["t"] >= since)

    try:
        send({"cmd": "open", "url": f"http://127.0.0.1:{srv.server_address[1]}/?app", "mode": "full", "dataDir": f"{tmp}/profile"})
        for _ in range(200):
            if any(s["frames"] > 0 for s in states()):
                break
            time.sleep(0.1)
        results["the probe page opens with a live fake microphone"] = any(s["frames"] > 0 and s["track"] == "live" for s in states())
        send({"cmd": "show"})
        time.sleep(2)
        first = states()[-1]

        def cycle(hidden_for):
            th = send({"cmd": "hide"})
            time.sleep(0.6)
            gone = [e for e in kws(klog) if e["e"] == "removed" and th * 1000 <= e["t"] <= th * 1000 + 500 and e["w"]["pid"] == host.pid]
            before = states()[-1]["frames"]
            time.sleep(hidden_for - 0.6)
            ts = send({"cmd": "show"})
            time.sleep(1.0)
            r = rafs(ts * 1000)
            s = (states(ts * 1000 + 300) or [None])[-1]
            return {"hid": bool(gone), "ms": round(r[1] - ts * 1000) if len(r) >= 2 else None, "hidden_rafs": len([t for t in rafs(th * 1000 + 150) if t < ts * 1000]),
                    "kept": bool(s) and all(s[k] == first[k] for k in ("marker", "input", "scroll", "nav")), "mic": bool(s) and s["track"] == "live" and s["frames"] > before}

        quick = [cycle(1.0) for _ in range(20)]
        ms = [c["ms"] for c in quick]
        results[f"M0: a hide removes the window from KWin within 500 ms, 20 of 20 ({sum(c['hid'] for c in quick)})"] = all(c["hid"] for c in quick)
        results["the page draws no frame while it is hidden"] = all(c["hidden_rafs"] == 0 for c in quick)
        good = sorted(m for m in ms if m is not None)
        results[f"M1: a frame within 250 ms of every show, 20 of 20 (min {good[:1]}, median {good[len(good) // 2:len(good) // 2 + 1]}, max {good[-1:]} ms)"] = all(m is not None and m <= 250 for m in ms)
        results["M2: the page's state is kept after every show (marker, input, scroll, no reload)"] = all(c["kept"] for c in quick)
        results["M3: the microphone track stays live and its frames keep coming after every show"] = all(c["mic"] for c in quick)
        long = cycle(120.0)
        results[f"after a hide of 120 s: hidden, a frame in {long['ms']} ms, state and microphone kept"] = long["hid"] and long["ms"] is not None and long["ms"] <= 250 and long["kept"] and long["mic"]
        with LOCK:
            CMD.append("gum2")
        time.sleep(1.5)
        with LOCK:
            gum2 = [e for e in EV if e.get("k") == "gum2"]
        results["a new getUserMedia after the shows is granted by the host's handler"] = bool(gum2) and gum2[0]["ok"] and sum('"permission"' in l for l in out) >= 1
        results["the host opened the page once"] = sum('"opened"' in l for l in out) == 1
        # Recorded: a switch of a hidden window (mapped see-through, the page paints, then shown), the veil and the widget's traits.
        for m in ("compact", "full"):
            send({"cmd": "hide"})
            time.sleep(1.0)
            tm = send({"cmd": "mode", "mode": m, "veil": True})
            time.sleep(0.5)
            r = rafs(tm * 1000)
            ts = send({"cmd": "show"})
            time.sleep(1.0)
            r2 = rafs(ts * 1000)
            print(f"MEASURED a hidden window switched to {m}: a frame while see-through in {round(r[1] - tm * 1000) if len(r) >= 2 else None} ms, after the show in {round(r2[1] - ts * 1000) if len(r2) >= 2 else None} ms")
        send({"cmd": "mode", "mode": "compact", "veil": True})
        time.sleep(0.3)
        kwin_script(tmp, "kagentdump1", DUMP)
        send({"cmd": "show"})
        time.sleep(1.0)
        kwin_script(tmp, "kagentdump2", DUMP)
        dumps = [e["w"] for e in kws(klog) if e["e"] == "dump" and e["w"]["pid"] == host.pid]
        print(f"MEASURED the veil and the widget as KWin sees them (veiled, then shown): {dumps}")
        results["the host is alive at the end of the first half"] = host.poll() is None
    finally:
        try:
            host.stdin.write('{"cmd":"quit"}\n')
            host.stdin.flush()
            host.wait(timeout=8)
        except (OSError, subprocess.TimeoutExpired):
            host.kill()
        srv.shutdown()


def daemon_half(tmp, henv, klog, results, started):
    sys.path.insert(0, f"{ROOT}/scripts")
    import daemon_lib
    home, port = f"{tmp}/kagent-home", daemon_lib.free_port()
    os.makedirs(home, mode=0o700)
    os.environ.update(henv)
    env = daemon_lib.test_env(home, port)
    d = started(subprocess.Popen([DAEMON, "serve"], env=env, stdout=subprocess.DEVNULL, stderr=open(f"{tmp}/kagentd.log", "wb")))
    try:
        for _ in range(300):
            if os.path.exists(f"{home}/config/token"):
                break
            time.sleep(0.1)
        token = open(f"{home}/config/token").read().strip()

        def api(method, path, body=None):
            req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", method=method, data=json.dumps(body).encode() if body is not None else None,
                                         headers={"Authorization": f"Bearer {token}", "Content-Type": "application/json"})
            with urllib.request.urlopen(req, timeout=15) as r:
                raw = r.read()
                return json.loads(raw) if raw else None

        for _ in range(200):
            try:
                api("GET", "/api/state")
                break
            except OSError:
                time.sleep(0.1)
        hosts = lambda: [int(x) for x in subprocess.run(["pgrep", "-P", str(d.pid), "-x", "kagent-window"], capture_output=True, text=True).stdout.split()]
        api("PUT", "/api/settings", {"footprint": {"windowHost": "tauri", "windowCloseAfterSecs": 300}})
        api("POST", "/api/ui/window", {"mode": "full"})
        for _ in range(100):
            if hosts() and any(e["e"] == "dmg" and e["w"]["pid"] == hosts()[0] for e in kws(klog)):
                break
            time.sleep(0.2)
        h = hosts()
        results["a daemon with windowHost tauri opens the real page in the host on Wayland"] = len(h) == 1
        if len(h) != 1:
            return
        time.sleep(3)
        ok_hide, ok_show, delays = 0, 0, []
        for _ in range(5):
            th = time.time()
            api("POST", "/api/ui/window", {"mode": "hidden"})
            time.sleep(1.0)
            ok_hide += any(e["e"] == "removed" and e["w"]["pid"] == h[0] and th * 1000 <= e["t"] <= th * 1000 + 500 for e in kws(klog))
            ts = time.time()
            api("POST", "/api/ui/window", {"mode": "full"})
            time.sleep(1.0)
            dm = [e["t"] for e in kws(klog) if e["e"] == "dmg" and e["w"]["pid"] == h[0] and e["t"] >= ts * 1000]
            delays.append(round(dm[0] - ts * 1000) if dm else None)
            ok_show += bool(dm) and dm[0] - ts * 1000 <= 250
        results[f"the real page: 5 hides through the API remove the window ({ok_hide}/5) and keep the one host ({hosts() == h})"] = ok_hide == 5 and hosts() == h
        results[f"the real page: KWin gets a new frame within 250 ms of every show ({delays} ms from the API call)"] = ok_show == 5
        for m in ("compact", "full"):
            ts = time.time()
            api("POST", "/api/ui/window", {"mode": m})
            time.sleep(2.0)
            dm = [e["t"] for e in kws(klog) if e["e"] == "dmg" and e["w"]["pid"] == h[0] and e["t"] >= ts * 1000]
            print(f"MEASURED the switch to {m} through the daemon: first new frame {round(dm[0] - ts * 1000) if dm else None} ms after the call")
        results["the daemon and its one host are alive at the end"] = d.poll() is None and hosts() == h
    finally:
        d.terminate()
        try:
            d.wait(timeout=10)
        except subprocess.TimeoutExpired:
            d.kill()


def finish(results):
    bad = [k for k, v in results.items() if not v]
    for k, v in results.items():
        print("PASS" if v else "FAIL", k)
    print(f"Wayland {'OK' if not bad else 'FAILED'}: {len(results) - len(bad)}/{len(results)} checks")
    return 0 if not bad else 1


sys.exit(inner() if INNER else outer())
