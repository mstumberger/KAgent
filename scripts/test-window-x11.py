#!/usr/bin/env python3
"""The real Tauri host on a virtual display with a real window manager (docs/specs/shell.md section 10.12): drag, resize, maximize with a double click,
minimize, restore, measured on the X11 window (position and size from xwininfo, `_NET_WM_STATE` and `WM_STATE` from xprop) while real mouse events
(xdotool) hit the page's bar and edges. The page is the real build of web/ served by the mock of the web suites (no daemon, no network beyond
loopback); the host is `target/debug/kagent-window` (CARGO_TARGET_DIR=target cargo build --manifest-path window/Cargo.toml) and the daemon `target/debug/kagentd`.

Nothing is drawn on a real display: it re-runs itself under `xvfb-run` and a private D-Bus session that activates no service, with `kwin_x11` as the window
manager, every XDG folder temporary, no sound server. Run from the repo root with KAGENT_DIST set to a build of web/.
After the host alone (drag, resize, maximize, the probe) a second half drives the same host by a real daemon (`window_switch_lib.py`, shell.md
section 10.13): the switch with a frame check, hide and show, the places, a killed host, a hide during a voice session against a fake Gemini
Live. The window manager runs with its compositor (KWIN_COMPOSE=O2, software GL): the host's see-through window needs one.
Screenshots (xwd of the virtual display) in /tmp/kagent-v003-window-shots/x11/."""
import json, os, re, shutil, struct, subprocess, sys, tempfile, threading, time

ROOT = os.getcwd()
INNER = os.environ.get("KAGENT_WINDOW_X11_INNER")


def outer():
    tmp = tempfile.mkdtemp(prefix="kagent-window-x11-")
    try:
        conf = f"{tmp}/bus.conf"
        open(conf, "w").write("""<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>""")
        env = dict(os.environ, KAGENT_WINDOW_X11_INNER=tmp)
        env.pop("DISPLAY", None)
        env.pop("WAYLAND_DISPLAY", None)
        return subprocess.call(["xvfb-run", "-a", "-s", "-screen 0 2200x1400x24 +extension RENDER", "dbus-run-session", f"--config-file={conf}", "--", sys.executable, os.path.abspath(__file__)], env=env, cwd=ROOT)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


# The probe: calls commands the page must not have and the five it may, and posts what happened (a refusal says "not allowed").
CALLS = [("plugin:window|is_maximized", {"label": "main"}), ("plugin:window|toggle_maximize", {"label": "main"}), ("plugin:window|start_resize_dragging", {"label": "main", "value": "North"}),
         ("plugin:window|start_dragging", {"label": "main"}), ("plugin:window|minimize", {"label": "main"}),
         ("plugin:window|close", {"label": "main"}), ("plugin:window|destroy", {"label": "main"}), ("plugin:window|hide", {"label": "main"}), ("plugin:window|show", {"label": "main"}),
         ("plugin:window|set_title", {"label": "main", "value": "x"}), ("plugin:window|set_fullscreen", {"label": "main", "value": True}), ("plugin:window|set_always_on_top", {"label": "main", "value": True}),
         ("plugin:window|set_size", {"label": "main", "value": {"Logical": {"width": 10, "height": 10}}}), ("plugin:window|inner_size", {"label": "main"}), ("plugin:window|set_focus", {"label": "main"}),
         ("plugin:window|internal_toggle_maximize", {"label": "main"}), ("plugin:window|available_monitors", {}),
         ("plugin:webview|create_webview_window", {"options": {"label": "x", "url": "https://example.com"}}), ("plugin:webview|webview_close", {"label": "main"}), ("plugin:webview|webview_hide", {"label": "main"}),
         ("plugin:app|version", {}), ("plugin:app|name", {}), ("plugin:app|app_hide", {}), ("plugin:path|resolve_directory", {"directory": 1}), ("plugin:event|emit", {"event": "x", "payload": 1}),
         ("plugin:event|listen", {"event": "x", "target": {"kind": "Any"}, "handler": 1}), ("plugin:resources|close", {"rid": 1}), ("plugin:menu|new", {"kind": "Menu", "options": {}}),
         ("plugin:tray|new", {"options": {}}), ("plugin:image|new", {}), ("not_a_command", {})]
PROBE = """<!doctype html><title>probe</title><script>
const calls = %s; const out = {};
(async () => {
  for (const [cmd, args] of calls) {
    try { await window.__TAURI_INTERNALS__.invoke(cmd, args); out[cmd] = "allowed"; }
    catch (e) { const m = String(e); out[cmd] = m.includes("not allowed") || m.includes("not found") ? "refused" : "allowed:" + m.slice(0, 60); }
  }
  await fetch("/api/probe", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(out) });
})();
</script>""" % json.dumps(CALLS)
ALLOWED = {"plugin:window|" + c for c in ("is_maximized", "toggle_maximize", "start_resize_dragging", "start_dragging", "minimize")}


def sh(*a, **kw):
    return subprocess.run(list(a), capture_output=True, text=True, timeout=30, **kw).stdout


def xwd_png(path):
    """The virtual display as a PNG (xwd's 32 bit ZPixmap, little endian BGRX)."""
    from PIL import Image
    raw = subprocess.run(["xwd", "-root", "-silent"], capture_output=True, timeout=30).stdout
    hdr = struct.unpack(">25I", raw[:100])
    size, w, h, bpl, ncolors, hsize = hdr[0], hdr[4], hdr[5], hdr[12], hdr[19], hdr[0]
    off = hsize + ncolors * 12
    Image.frombuffer("RGBX", (w, h), raw[off:off + bpl * h], "raw", "BGRX", bpl, 1).convert("RGB").save(path)


def drag(x, y, dx, dy, steps=14):
    """A real press at (x, y), a pointer path of `steps` moves to (x + dx, y + dy), a release."""
    sh("xdotool", "mousemove", str(x), str(y))
    time.sleep(0.4)
    sh("xdotool", "mousedown", "1")
    time.sleep(0.3)
    for i in range(1, steps + 1):
        sh("xdotool", "mousemove", str(x + dx * i // steps), str(y + dy * i // steps))
        time.sleep(0.05)
    time.sleep(0.2)
    sh("xdotool", "mouseup", "1")
    time.sleep(0.8)


def dismiss_toasts(w):
    """The mock has no /api/state, so the page shows a toast over the bar's buttons: close it with a real click on its X."""
    x, y, W, H = w.geom()
    sh("xdotool", "mousemove", str(x + W - 32), str(y + 33))
    time.sleep(0.3)
    sh("xdotool", "click", "1")
    time.sleep(0.5)


class Win:
    def __init__(self, wid):
        self.id = wid

    def geom(self):
        o = sh("xwininfo", "-id", self.id)
        g = lambda k: int(re.search(rf"{k}:\s+(-?\d+)", o).group(1))
        return g("Absolute upper-left X"), g("Absolute upper-left Y"), g("Width"), g("Height")

    def state(self):
        return sh("xprop", "-id", self.id, "_NET_WM_STATE", "WM_STATE")


def main():
    tmp = INNER
    sys.path.insert(0, f"{ROOT}/scripts")
    import daemon_lib
    os.environ["KAGENT_TEST_PORT"] = str(daemon_lib.free_port())
    # a copy of the build with one page more, the probe (what the page may call, and what it may not)
    dist = f"{tmp}/dist"
    shutil.copytree(os.environ.get("KAGENT_DIST") or f"{ROOT}/web/dist", dist)
    open(f"{dist}/probe.html", "w").write(PROBE)
    os.environ["KAGENT_DIST"] = dist
    import picker_web_lib as lib
    results, shots = {}, "/tmp/kagent-v003-window-shots/x11"
    os.makedirs(shots, exist_ok=True)
    for f in os.listdir(shots):
        os.remove(f"{shots}/{f}")
    host_bin = host_bin_path()
    if not os.path.exists(host_bin):
        print("build the host first: CARGO_TARGET_DIR=target cargo build --manifest-path window/Cargo.toml")
        return 2
    xdg = {k: f"{tmp}/{k}" for k in ("config", "data", "cache", "state", "run")}
    for p in xdg.values():
        os.makedirs(p, mode=0o700, exist_ok=True)
    env = dict(os.environ, XDG_CONFIG_HOME=xdg["config"], XDG_DATA_HOME=xdg["data"], XDG_CACHE_HOME=xdg["cache"], XDG_STATE_HOME=xdg["state"], XDG_RUNTIME_DIR=xdg["run"],
               GDK_BACKEND="x11", WEBKIT_DISABLE_DMABUF_RENDERER="1", HOME=tmp, PULSE_SERVER="/nonexistent")
    lib.reset()
    server = lib.Quiet(("127.0.0.1", lib.PORT), lib.Mock)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    # A compositor: the host keeps its window see-through while it switches (opacity), which needs one (the owner's KDE has it).
    wm = subprocess.Popen(["kwin_x11", "--replace"], env=dict(env, KWIN_COMPOSE="O2", LIBGL_ALWAYS_SOFTWARE="1"), stdout=subprocess.DEVNULL, stderr=open(f"{tmp}/kwin.log", "wb"))
    host = None
    try:
        time.sleep(4)
        host = subprocess.Popen([host_bin], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
        send = lambda o: (host.stdin.write(json.dumps(o) + "\n"), host.stdin.flush())
        send({"cmd": "open", "url": f"http://127.0.0.1:{lib.PORT}/?app&resume#ticket=abc123", "mode": "full", "dataDir": f"{tmp}/window-profile"})
        wid = None
        for _ in range(100):
            out = sh("xdotool", "search", "--onlyvisible", "--name", "^KAgent$").split()
            if out:
                wid = out[0]
                break
            send({"cmd": "show"})
            time.sleep(0.3)
        results["the host's window appears"] = wid is not None
        if not wid:
            return finish(results)
        w = Win(wid)
        time.sleep(3)
        send({"cmd": "show"})
        time.sleep(1)
        x0, y0, W, H = w.geom()
        sw, sh_ = 2200, 1400
        results[f"it opens at the full mode's size ({W}x{H})"] = (W, H) == (1200, 820)
        xwd_png(f"{shots}/01-opened.png")
        frame = sh("xprop", "-id", wid, "_NET_FRAME_EXTENTS")
        results["the window manager adds no frame"] = "not found" in frame or "= 0, 0, 0, 0" in frame
        dismiss_toasts(w)
        # drag: the empty part of the bar
        drag(x0 + 700, y0 + 16, 120, 80)
        x1, y1, W1, H1 = w.geom()
        results[f"drag: the bar moves the window by the pointer's way (moved {x1 - x0},{y1 - y0}; asked 120,80)"] = abs((x1 - x0) - 120) <= 6 and abs((y1 - y0) - 80) <= 6 and (W1, H1) == (W, H)
        xwd_png(f"{shots}/02-dragged.png")
        # resize: the south east corner, 100 right and 60 down
        drag(x1 + W1 - 4, y1 + H1 - 4, 100, 60)
        x2, y2, W2, H2 = w.geom()
        results[f"resize: the south east corner grows the window (by {W2 - W1},{H2 - H1}; asked 100,60)"] = abs((W2 - W1) - 100) <= 6 and abs((H2 - H1) - 60) <= 6 and (x2, y2) == (x1, y1)
        # resize from the west edge: the left side moves and the right side stays
        drag(x2 + 3, y2 + H2 // 2, -50, 0)
        x3, y3, W3, H3 = w.geom()
        results[f"resize: the west edge moves the left side only (x {x3 - x2}, width {W3 - W2}; asked -50, +50)"] = abs((x3 - x2) + 50) <= 6 and abs((W3 - W2) - 50) <= 6 and x3 + W3 == x2 + W2
        # resize from the north edge
        drag(x3 + W3 // 2, y3 + 3, 0, 40)
        x3b, y3b, W3b, H3b = w.geom()
        results[f"resize: the north edge moves the top only (y {y3b - y3}, height {H3b - H3}; asked +40, -40)"] = abs((y3b - y3) - 40) <= 6 and abs((H3b - H3) + 40) <= 6 and y3b + H3b == y3 + H3
        x3, y3, W3, H3 = x3b, y3b, W3b, H3b
        # maximize: a double click on the bar
        bx, by = x3 + 600, y3 + 16
        sh("xdotool", "mousemove", str(bx), str(by))
        time.sleep(0.5)
        sh("xdotool", "click", "--repeat", "2", "--delay", "120", "1")
        time.sleep(1.5)
        st = w.state()
        x4, y4, W4, H4 = w.geom()
        results[f"maximize: a double click on the bar maximizes (state: {'MAXIMIZED_VERT' in st and 'MAXIMIZED_HORZ' in st}, {W4}x{H4} on a {sw}x{sh_} screen)"] = "MAXIMIZED_VERT" in st and "MAXIMIZED_HORZ" in st and W4 >= sw - 2 and H4 >= sh_ - 80
        xwd_png(f"{shots}/03-maximized.png")
        sh("xdotool", "mousemove", str(x4 + 600), str(y4 + 16))
        time.sleep(0.5)
        sh("xdotool", "click", "--repeat", "2", "--delay", "120", "1")
        time.sleep(1.5)
        st = w.state()
        x5, y5, W5, H5 = w.geom()
        results[f"restore: a second double click restores it ({W5}x{H5})"] = "MAXIMIZED" not in st and (W5, H5) == (W3, H3)
        # the Maximize button, then Restore
        by = y5 + 16
        sh("xdotool", "mousemove", str(x5 + W5 - 52), str(by))
        time.sleep(0.4)
        sh("xdotool", "click", "1")
        time.sleep(1.5)
        results["the Maximize button maximizes"] = "MAXIMIZED_HORZ" in w.state()
        x6, y6, W6, H6 = w.geom()
        sh("xdotool", "mousemove", str(x6 + W6 - 52), str(y6 + 16))
        time.sleep(0.4)
        sh("xdotool", "click", "1")
        time.sleep(1.5)
        results["the Restore button restores"] = "MAXIMIZED" not in w.state()
        # minimize
        x7, y7, W7, H7 = w.geom()
        sh("xdotool", "mousemove", str(x7 + W7 - 82), str(y7 + 16))
        time.sleep(0.4)
        sh("xdotool", "click", "1")
        time.sleep(1.5)
        st = w.state()
        results["the Minimize button minimizes (hidden / iconic)"] = "_NET_WM_STATE_HIDDEN" in st or "Iconic" in st
        xwd_png(f"{shots}/04-minimized.png")
        # the host is still alive and the page still answers: show it again
        sh("xdotool", "windowmap", wid)
        sh("xdotool", "windowactivate", wid)
        time.sleep(1)
        results["the host is still running"] = host.poll() is None
        results.update(probe(env, send, host, lib))
        # the first host's window goes before the daemon starts its own (the daemon-driven half, window_switch_lib.py)
        host.stdin.close()
        host.wait(timeout=10)
        os.environ.update(env)
        import window_switch_lib
        for line in window_switch_lib.run(ROOT, tmp, results, shots, xwd_png):
            print("MEASURED", line)
    finally:
        if host:
            try:
                host.stdin.close()
                host.wait(timeout=5)
            except Exception:
                host.kill()
        wm.terminate()
        try:
            wm.wait(timeout=5)
        except Exception:
            wm.kill()
    return finish(results)


PROBED = []


def probe(env, send, host, lib):
    """The same real host, the probe page on the daemon's origin: exactly the five commands answer, every other command of Tauri is refused."""
    lib.ROUTES.append(lambda m, path, body: (PROBED.append(body) or (200, {"ok": True})) if path == "/api/probe" and m == "POST" else None)
    # a second host (the first one is still there, minimized): its first page is the probe
    h2 = subprocess.Popen([host_bin_path(), ], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
    try:
        h2.stdin.write(json.dumps({"cmd": "open", "url": f"http://127.0.0.1:{lib.PORT}/probe.html?app#ticket=abc123", "mode": "full", "dataDir": f"{env['HOME']}/window-profile2"}) + "\n")
        h2.stdin.flush()
        for _ in range(100):
            if PROBED:
                break
            time.sleep(0.3)
    finally:
        h2.stdin.close()
        try:
            h2.wait(timeout=5)
        except Exception:
            h2.kill()
    got = PROBED[0] if PROBED else {}
    allowed = {c for c, v in got.items() if v.startswith("allowed")}
    return {f"the probe ran {len(got)} commands on the daemon's origin": len(got) == len(CALLS),
            f"exactly the five answer, and no other (answered: {sorted(c.split('|')[-1] for c in allowed)})": allowed == ALLOWED,
            "every other command of the window, webview, app, path, event, resources, menu, tray and image plugins is refused": all(v == "refused" for c, v in got.items() if c not in ALLOWED)}


def host_bin_path():
    # built into the worktree's target folder with the daemon (CARGO_TARGET_DIR), else the host's own
    for p in (f"{ROOT}/target/debug/kagent-window", f"{ROOT}/window/target/debug/kagent-window"):
        if os.path.exists(p):
            return p
    return f"{ROOT}/target/debug/kagent-window"


def finish(results):
    bad = [k for k, v in results.items() if not v]
    for k, v in results.items():
        print("PASS" if v else "FAIL", k)
    print(f"X11 {'OK' if not bad else 'FAILED'}: {len(results) - len(bad)}/{len(results)} checks")
    return 0 if not bad else 1


sys.exit(main() if INNER else outer())
