"""Machine facts for scripts/llama-probe.py. Read-only: files under /proc and /sys, and the two `nvidia-smi` queries named below.

Nothing here writes, kills, starts a server or needs root. Every function takes the roots (or the program runner) as a parameter so the
self-test can feed a fake tree and recorded text. A fact that cannot be read is the string "not measured" with the reason, never a guess.
"""
import glob
import os
import subprocess
import time

NM = "not measured"
# Field names: nvidia-smi --help-query-gpu (docs.nvidia.com/deploy/nvidia-smi/index.html, "query options"). The throttle field was
# renamed by newer drivers (clocks_event_reasons.active), so the query is tried with it and then without it.
GPU_BASE = ["index", "name", "utilization.gpu", "utilization.memory", "memory.used", "memory.total", "clocks.sm", "clocks.mem",
            "pstate", "temperature.gpu", "power.draw", "pcie.link.width.current", "pcie.link.gen.current"]
GPU_THROTTLE = ["clocks_throttle_reasons.active"]
APP_FIELDS = ["gpu_uuid", "pid", "process_name", "used_memory"]
GRAPHICS_NAMES = ("kwin_wayland", "kwin_x11", "plasmashell", "Xorg", "Xwayland", "gnome-shell", "picom", "sway", "Hyprland")


def run_program(argv):
    """(exit code, stdout). The only programs ever run: the two nvidia-smi queries, as a fixed argument list, no shell."""
    try:
        p = subprocess.run(argv, capture_output=True, text=True, timeout=15, stdin=subprocess.DEVNULL)
    except (OSError, subprocess.TimeoutExpired) as e:
        return 127, str(e)
    return p.returncode, p.stdout


def _num(s):
    s = s.strip()
    try:
        return float(s)
    except ValueError:
        return s


def csv_rows(text, fields):
    rows = []
    for line in text.strip().splitlines():
        cells = [c.strip() for c in line.split(",")]
        if len(cells) == len(fields):
            rows.append({f: _num(c) for f, c in zip(fields, cells)})
    return rows


def gpu_facts(runner=run_program):
    """GPU table and the compute processes. Other vendors: not measured. Graphics-only users of the card (the compositor, a browser's
    video decode) do not show in the compute list: they show as memory.used above what the compute list adds up to."""
    out = {"gpus": NM + ": nvidia-smi not found or failed (other vendors are not measured)", "compute_apps": NM}
    for fields in (GPU_BASE + GPU_THROTTLE, GPU_BASE):
        code, text = runner(["nvidia-smi", "--query-gpu=" + ",".join(fields), "--format=csv,noheader,nounits"])
        if code == 0:
            out["gpus"] = csv_rows(text, fields)
            break
    code, text = runner(["nvidia-smi", "--query-compute-apps=" + ",".join(APP_FIELDS), "--format=csv,noheader,nounits"])
    if code == 0:
        out["compute_apps"] = csv_rows(text, APP_FIELDS)
    if isinstance(out["gpus"], list) and isinstance(out["compute_apps"], list):
        used = sum(g["memory.used"] for g in out["gpus"] if isinstance(g.get("memory.used"), float))
        apps = sum(a["used_memory"] for a in out["compute_apps"] if isinstance(a.get("used_memory"), float))
        out["memory_not_in_compute_list_mib"] = max(0.0, used - apps)
    return out


def _read(path):
    try:
        with open(path, encoding="utf-8", errors="replace") as f:
            return f.read().strip()
    except OSError:
        return None


def cpu_facts(sys_root="/sys"):
    base = os.path.join(sys_root, "devices/system/cpu")
    govs, freqs = set(), []
    for d in sorted(glob.glob(os.path.join(base, "cpu[0-9]*/cpufreq"))):
        g, f = _read(d + "/scaling_governor"), _read(d + "/scaling_cur_freq")
        if g:
            govs.add(g)
        if f and f.isdigit():
            freqs.append(int(f) / 1000.0)
    out = {"governors": sorted(govs) or NM + ": no cpufreq", "mhz": NM}
    if freqs:
        out["mhz"] = {"min": round(min(freqs)), "mean": round(sum(freqs) / len(freqs)), "max": round(max(freqs)), "cpus": len(freqs)}
    first = glob.glob(os.path.join(base, "cpu0/cpufreq"))
    if first:
        out["epp"] = _read(first[0] + "/energy_performance_preference") or NM
    out["boost"] = _read(os.path.join(base, "cpufreq/boost")) or _read(os.path.join(base, "intel_pstate/no_turbo")) or NM
    out["platform_profile"] = _read(os.path.join(sys_root, "firmware/acpi/platform_profile")) or NM
    return out


def thermal_facts(sys_root="/sys"):
    zones = {}
    for d in sorted(glob.glob(os.path.join(sys_root, "class/thermal/thermal_zone*"))):
        t, v = _read(d + "/type"), _read(d + "/temp")
        if t and v and v.lstrip("-").isdigit():
            zones[t] = max(zones.get(t, -1e9), int(v) / 1000.0)
    return zones or NM + ": no thermal zones"


def loadavg(proc_root="/proc"):
    t = _read(os.path.join(proc_root, "loadavg"))
    return [float(x) for x in t.split()[:3]] if t else NM


def vmstat(proc_root="/proc"):
    t = _read(os.path.join(proc_root, "vmstat")) or ""
    d = dict(l.split() for l in t.splitlines() if len(l.split()) == 2)
    return {k: int(d[k]) for k in ("pswpin", "pswpout") if k in d}


def meminfo(proc_root="/proc"):
    t = _read(os.path.join(proc_root, "meminfo")) or ""
    d = {l.split(":")[0]: l.split(":")[1].split()[0] for l in t.splitlines() if ":" in l and l.split(":")[1].split()}
    return {k: int(d[k]) // 1024 for k in ("MemAvailable", "SwapTotal", "SwapFree") if k in d}


def proc_ticks(proc_root="/proc"):
    """{pid: (name, utime+stime ticks)}; a process that goes away while it is read is skipped."""
    out = {}
    for d in glob.glob(os.path.join(proc_root, "[0-9]*")):
        t = _read(d + "/stat")
        if not t or ")" not in t:
            continue
        head, _, rest = t.rpartition(")")
        f = rest.split()
        if len(f) > 12 and f[11].isdigit() and f[12].isdigit():
            out[os.path.basename(d)] = (head.partition("(")[2], int(f[11]) + int(f[12]))
    return out


def top_cpu(before, after, seconds, ticks_per_s=100, n=5):
    """The n processes that used most CPU between two proc_ticks snapshots, as percent of one core; graphics processes are named."""
    rows = []
    for pid, (name, t1) in after.items():
        if pid in before and seconds > 0:
            rows.append((round(100.0 * (t1 - before[pid][1]) / ticks_per_s / seconds, 1), name, pid))
    rows.sort(reverse=True)
    top = [{"pid": p, "name": nm, "cpu_percent": c} for c, nm, p in rows[:n]]
    gfx = [{"pid": p, "name": nm, "cpu_percent": c} for c, nm, p in rows if nm in GRAPHICS_NAMES]
    return {"top": top, "graphics": gfx}


def snapshot(runner=run_program, proc_root="/proc", sys_root="/sys"):
    return {"time": time.time(), "gpu": gpu_facts(runner), "cpu": cpu_facts(sys_root), "thermal": thermal_facts(sys_root),
            "load": loadavg(proc_root), "vmstat": vmstat(proc_root), "mem_mib": meminfo(proc_root)}
