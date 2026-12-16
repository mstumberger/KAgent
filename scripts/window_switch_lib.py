"""The second half of scripts/test-window-x11.py (docs/specs/shell.md section 10.13): the real kagent-window host driven by a real daemon
on the virtual display with a compositing kwin_x11. The switch between the widget and the main window with a frame check and times, hide and
show, the places, a killed host, and a hide during a voice session against a fake Gemini Live. Everything happens on the virtual display
(never the owner's) with a throwaway KAGENT_HOME and ports of their own.

The frame check: the screen is sampled as fast as the grab allows during a switch; every sample is the window's size and a 16 by 12 grid
of mean colours. The settled layouts give two reference grids. A sample whose window has the widget's size must look like the widget, and one
with the main window's size must look like the main window: a sample that has one layout in the other's size is the flash the plan wants gone."""
import asyncio, base64, json, os, struct, subprocess, sys, threading, time, urllib.request

import numpy as np
from PIL import Image, ImageGrab

import daemon_lib

# What the compositor shows where there is no window (the virtual display's desktop is black).
GROUND = np.array([0, 0, 0])
SCREEN = (2200, 1400)
CAP = (400, 200, 2200, 1400)  # the main window (centred) and the widget (bottom right, or where the owner left it) lie inside


def sh(*a, **kw):
    return subprocess.run(list(a), capture_output=True, text=True, timeout=30, **kw).stdout


def grab():
    return np.asarray(ImageGrab.grab(bbox=CAP).convert("RGB"))


def window_of(frame):
    """The window in a sample: its size and a 16 by 12 grid of mean colours, or None when the screen shows no window."""
    mask = np.abs(frame.astype(int) - GROUND).sum(2) > 24
    ys, xs = np.where(mask)
    if len(xs) < 2000:
        return None
    x0, x1, y0, y1 = xs.min(), xs.max() + 1, ys.min(), ys.max() + 1
    im = Image.fromarray(frame[y0:y1, x0:x1]).resize((16, 12), Image.BOX)
    return (int(x1 - x0), int(y1 - y0)), np.asarray(im, dtype=float)


def size_class(size):
    w = size[0]
    return "full" if w >= 1000 else "compact" if w <= 450 else "mid"


class Sampler(threading.Thread):
    """Grabs the screen in a loop and keeps (time, size, grid) of each frame."""
    def __init__(self):
        super().__init__(daemon=True)
        self.frames, self.stop = [], False

    def run(self):
        while not self.stop:
            f = grab()
            t = time.monotonic()
            self.frames.append((t, window_of(f)))


def looks(grid, refs):
    return min(refs, key=lambda k: np.abs(grid - refs[k]).mean())


def judge(frames, refs, t_call):
    """The sampled frames of a switch: (violations, seconds from the call to the first frame with the new layout in the new size, frames)."""
    bad, seen = [], [f for f in frames if f[1]]
    for t, (size, grid) in seen:
        cls = size_class(size)
        if cls == "mid" or cls != looks(grid, refs):
            bad.append((round(t - t_call, 3), size, looks(grid, refs)))
    return bad, seen


def first_with(seen, refs, want, t_call):
    for t, (size, grid) in seen:
        if t >= t_call and size_class(size) == want and looks(grid, refs) == want:
            return t - t_call
    return None


class Fake:
    """A fake Gemini Live: setupComplete, a tone every 100 ms, the count of what it is sent."""
    def __init__(self, port):
        self.port, self.conns, self.open, self.uplink = port, 0, 0, 0
        self.loop = asyncio.new_event_loop()
        ready = threading.Event()
        threading.Thread(target=self.main, args=(ready,), daemon=True).start()
        ready.wait(10)

    def main(self, ready):
        asyncio.set_event_loop(self.loop)
        import websockets
        async def serve():
            async with websockets.serve(self.conn, "127.0.0.1", self.port):
                ready.set()
                await asyncio.Future()
        self.loop.run_until_complete(serve())

    async def conn(self, ws):
        self.conns += 1
        self.open += 1
        try:
            await ws.recv()
            await ws.send(json.dumps({"setupComplete": {}}).encode())
            pcm = base64.b64encode(b"".join(struct.pack("<h", int(6000 * np.sin(2 * np.pi * 440 * i / 24000))) for i in range(2400))).decode()
            async def tone():
                while True:
                    await ws.send(json.dumps({"serverContent": {"modelTurn": {"parts": [{"inlineData": {"mimeType": "audio/pcm;rate=24000", "data": pcm}}]}}}).encode())
                    await asyncio.sleep(0.1)
            t = asyncio.create_task(tone())
            async for m in ws:
                if b"realtimeInput" in (m if isinstance(m, bytes) else m.encode()):
                    self.uplink += 1
            t.cancel()
        except Exception:
            pass
        finally:
            self.open -= 1


class Daemon:
    def __init__(self, root, tmp, env_extra):
        self.home = f"{tmp}/kagent-home"
        os.makedirs(self.home, mode=0o700)
        self.port = daemon_lib.free_port()
        self.fake = Fake(daemon_lib.free_port())
        env = daemon_lib.test_env(self.home, self.port, KAGENT_GEMINI_WS=f"ws://127.0.0.1:{self.fake.port}/ws", KAGENT_WINDOW_MOCK_CAPTURE="1", **env_extra)
        env.pop("INVOCATION_ID", None)  # no systemd scope: the host is the daemon's own child
        self.log = open(f"{tmp}/kagentd.log", "wb")
        self.p = subprocess.Popen([f"{root}/target/debug/kagentd", "serve"], env=env, stdout=subprocess.DEVNULL, stderr=self.log)
        for _ in range(200):
            if os.path.exists(f"{self.home}/config/token"):
                break
            time.sleep(0.1)
        self.token = open(f"{self.home}/config/token").read().strip()
        for _ in range(200):
            try:
                self.api("GET", "/api/state")
                break
            except Exception:
                time.sleep(0.1)

    def api(self, method, path, body=None):
        req = urllib.request.Request(f"http://127.0.0.1:{self.port}{path}", method=method, data=json.dumps(body).encode() if body is not None else None,
                                     headers={"Authorization": f"Bearer {self.token}", "Content-Type": "application/json"})
        with urllib.request.urlopen(req, timeout=15) as r:
            raw = r.read()
            return json.loads(raw) if raw else None

    def tool(self, **inp):
        return self.api("POST", "/api/ui/tools/ui/call", {"input": inp})

    def host_pids(self):
        return [int(x) for x in sh("pgrep", "-P", str(self.p.pid), "-x", "kagent-window").split()]

    def stop(self):
        self.p.terminate()
        try:
            self.p.wait(timeout=10)
        except Exception:
            self.p.kill()


def window_id(timeout=20):
    for _ in range(int(timeout / 0.2)):
        out = sh("xdotool", "search", "--onlyvisible", "--name", "^KAgent$").split()
        if out:
            return out[0]
        time.sleep(0.2)
    return None


def geom(wid):
    o = sh("xwininfo", "-id", wid)
    import re
    g = lambda k: int(re.search(rf"{k}:\s+(-?\d+)", o).group(1))
    return g("Absolute upper-left X"), g("Absolute upper-left Y"), g("Width"), g("Height")


def saved(d):
    try:
        return json.load(open(f"{d.home}/data/window.json"))
    except Exception:
        return {}


def run(root, tmp, results, shots, xwd_png):
    """Phase two of the X11 suite. `results` gets one entry per check; the numbers go to the printed report."""
    d = Daemon(root, tmp, {})
    report = []
    try:
        d.api("POST", "/api/providers", {"templateId": "gemini", "apiKey": "fake-gemini-key-123456", "baseUrl": f"http://127.0.0.1:{daemon_lib.free_port()}/v1"})
        d.api("PUT", "/api/settings", {"liveModel": "gemini::gemini-3.8-live", "liveVoice": "Puck", "voice": {"brain": "live"}, "footprint": {"windowHost": "tauri", "windowCloseAfterSecs": 0}})
        t0 = time.monotonic()
        d.api("POST", "/api/ui/window", {"mode": "compact"})
        wid = window_id()
        results["a daemon with windowHost tauri opens the widget in the host"] = wid is not None and len(d.host_pids()) == 1
        if not wid:
            return report
        t_open = time.monotonic() - t0
        time.sleep(2.5)
        w, h = geom(wid)[2:]
        results[f"the widget has the widget's size ({w}x{h})"] = (w, h) == (340, 460)
        refs = {"compact": window_of(grab())[1]}
        d.api("POST", "/api/ui/window", {"mode": "full"})
        time.sleep(3)
        refs["full"] = window_of(grab())[1]
        d.api("POST", "/api/ui/window", {"mode": "compact"})
        time.sleep(3)
        xwd_png(f"{shots}/10-widget.png")
        pid0 = d.host_pids()[0]
        # ---- the switch, both ways, five times: the frame check and the times
        times = {"full": [], "compact": []}
        bad_all, frames_n = [], 0
        for i in range(5):
            for want in ("full", "compact"):
                s = Sampler()
                s.start()
                time.sleep(0.4)
                t_call = time.monotonic()
                d.api("POST", "/api/ui/window", {"mode": want})
                time.sleep(2.2)
                s.stop = True
                s.join()
                bad, seen = judge(s.frames, refs, t_call)
                bad_all += bad
                frames_n += len(seen)
                t_new = first_with(seen, refs, want, t_call)
                times[want].append(t_new)
                if i == 0:
                    xwd_png(f"{shots}/11-switched-{want}.png")
        ok_times = [t for ts in times.values() for t in ts if t is not None]
        med = {k: sorted(t for t in v if t is not None)[len([t for t in v if t is not None]) // 2] if any(t is not None for t in v) else None for k, v in times.items()}
        fmt = lambda v: "none" if v is None else f"{v:.3f}"
        report.append(f"switch times {times}")
        report.append(f"switch: widget to main window median {fmt(med['full'])} s, main window to widget {fmt(med['compact'])} s from the call to the first frame with the new layout in the new size (max {fmt(max(ok_times) if ok_times else None)} s; the daemon call included; first open of the widget {t_open:.2f} s); {frames_n} frames sampled, {len(bad_all)} with a layout in the other's size")
        if bad_all:
            report.append(f"bad frames: {bad_all[:8]}")
        results[f"the switch: no sampled frame ({frames_n}) shows one layout in the other's size, ten switches (bad: {bad_all[:3]})"] = not bad_all and frames_n > 40
        results["the switch: every one of ten shows the new layout in the new size"] = len(ok_times) == 10
        results["the switch keeps the same host process"] = d.host_pids() == [pid0]
        import window_rapid_lib
        d.api("POST", "/api/ui/window", {"mode": "compact"})
        time.sleep(2.5)
        window_rapid_lib.rapid(d, refs, results, report)
        d.api("POST", "/api/ui/window", {"mode": "compact"})
        time.sleep(2.5)
        frame = sh("xprop", "-id", wid, "_NET_FRAME_EXTENTS")
        results["the switch: no title bar in either mode"] = "not found" in frame or "= 0, 0, 0, 0" in frame
        results["the switch: always on top and out of the taskbar in the widget"] = all(k in sh("xprop", "-id", wid, "_NET_WM_STATE") for k in ("_NET_WM_STATE_ABOVE", "_NET_WM_STATE_SKIP_TASKBAR"))
        d.api("POST", "/api/ui/window", {"mode": "full"})
        time.sleep(2)
        st = sh("xprop", "-id", wid, "_NET_WM_STATE")
        results["the main window is not above all and is in the taskbar"] = "_NET_WM_STATE_ABOVE" not in st and "_NET_WM_STATE_SKIP_TASKBAR" not in st
        # ---- places: moved by the owner (the window manager), reported, kept per mode
        sh("xdotool", "windowmove", wid, "300", "200")
        sh("xdotool", "windowsize", wid, "1100", "700")
        time.sleep(2)
        s1 = saved(d)
        results[f"a move and a resize of the main window are kept in window.json (full: {s1.get('full')})"] = s1.get("full") == {"x": 300, "y": 200, "w": 1100, "h": 700}
        d.api("POST", "/api/ui/window", {"mode": "compact"})
        time.sleep(2.5)
        sh("xdotool", "windowmove", wid, "1000", "300")
        time.sleep(2)
        s2 = saved(d)
        results[f"the widget has a place of its own (compact: {s2.get('compact')}, full still {s2.get('full')})"] = (s2.get("compact") or {}).get("x") == 1000 and s2.get("full") == {"x": 300, "y": 200, "w": 1100, "h": 700}
        d.api("POST", "/api/ui/window", {"mode": "full"})
        time.sleep(2.5)
        results["the main window comes back where it was left"] = geom(wid) == (300, 200, 1100, 700)
        # ---- hide, the host ends, show starts a new one in place
        d.api("POST", "/api/ui/window", {"mode": "hidden"})
        gone = False
        for _ in range(100):
            if not d.host_pids():
                gone = True
                break
            time.sleep(0.1)
        results["a hide with nothing that needs the page ends the host (delay 0)"] = gone
        t1 = time.monotonic()
        d.api("POST", "/api/ui/window", {"mode": "full"})
        wid = window_id()
        t_show = time.monotonic() - t1
        time.sleep(2)
        results[f"show after the host ended starts a new host at the stored place ({geom(wid) if wid else None})"] = bool(wid) and geom(wid) == (300, 200, 1100, 700) and len(d.host_pids()) == 1
        report.append(f"show: a new host from nothing to a visible window {t_show:.2f} s")
        # ---- a place on a monitor that is gone, a size larger than the screen
        d.api("POST", "/api/ui/window", {"mode": "hidden"})
        for _ in range(100):
            if not d.host_pids():
                break
            time.sleep(0.1)
        w_json = f"{d.home}/data/window.json"
        j = saved(d)
        j["full"] = {"x": 6000, "y": 300, "w": 1200, "h": 820}
        json.dump(j, open(w_json, "w"))
        d.api("POST", "/api/ui/window", {"mode": "full"})
        wid = window_id()
        time.sleep(2)
        x, y, w, h = geom(wid)
        results[f"a stored place on a monitor that is gone comes back visible ({x},{y} {w}x{h} on a {SCREEN[0]}x{SCREEN[1]} screen)"] = 0 <= x and x + w <= SCREEN[0] and 0 <= y and y + h <= SCREEN[1]
        d.api("POST", "/api/ui/window", {"mode": "hidden"})
        for _ in range(100):
            if not d.host_pids():
                break
            time.sleep(0.1)
        j["full"] = {"x": 100, "y": 100, "w": 5000, "h": 3000}
        json.dump(j, open(w_json, "w"))
        d.api("POST", "/api/ui/window", {"mode": "full"})
        wid = window_id()
        time.sleep(2)
        x, y, w, h = geom(wid)
        results[f"a stored size larger than the screen is cut to it ({w}x{h})"] = w <= SCREEN[0] and h <= SCREEN[1] and x >= 0 and y >= 0
        # ---- a killed host
        pid = d.host_pids()[0]
        os_kill = subprocess.run(["kill", "-9", str(pid)])
        time.sleep(1.5)
        results["a killed host: the daemon is alive and the window is gone"] = d.p.poll() is None and not d.host_pids()
        d.api("POST", "/api/ui/window", {"mode": "compact"})
        wid = window_id()
        results["after a killed host the daemon opens a new one"] = bool(wid) and len(d.host_pids()) == 1 and d.host_pids()[0] != pid
        time.sleep(2)
        # ---- a hide during a voice session keeps the session
        before = (d.fake.conns, d.fake.open)
        d.tool(action="voice_start", target="app")
        for _ in range(100):
            # Hidden at once, before the page's next report of its state (every few seconds): the daemon must know by itself.
            if d.fake.open == 1 and d.fake.uplink > 5:
                break
            time.sleep(0.02)
        results[f"a voice session runs in the host's page (fake Gemini: {d.fake.open} open, {d.fake.uplink} frames up)"] = d.fake.open == 1 and d.fake.uplink > 5
        pid = d.host_pids()[0]
        d.api("POST", "/api/ui/window", {"mode": "hidden"})
        up0, t_h = d.fake.uplink, time.monotonic()
        time.sleep(8)
        rate = (d.fake.uplink - up0) / (time.monotonic() - t_h)
        results[f"a hide during a voice session keeps the host, the page and the session ({rate:.0f} frames a second up while hidden)"] = d.host_pids() == [pid] and d.fake.open == 1 and d.fake.conns == before[0] + 1 and rate > 3
        d.api("POST", "/api/ui/window", {"mode": "compact"})
        time.sleep(2)
        wid = window_id()
        results["show brings the same page back (same host, the same session, no new connection)"] = bool(wid) and d.host_pids() == [pid] and d.fake.conns == before[0] + 1 and d.fake.open == 1
        report.append(f"voice: hidden {rate:.0f} frames/s up (shown: see the next line), connections {d.fake.conns - before[0]}")
        d.api("POST", "/api/ui/window", {"mode": "hidden"})
        d.tool(action="voice_stop")
        ended = False
        for _ in range(180):
            if not d.host_pids():
                ended = True
                break
            time.sleep(0.25)
        results["when the session ends the hidden host ends (the next check of the rule, at most 30 s)"] = ended
    finally:
        d.stop()
        for p in d.host_pids() if d.p.poll() is None else []:
            subprocess.run(["kill", "-9", str(p)])
    return report
