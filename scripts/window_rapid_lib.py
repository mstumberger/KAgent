"""Many switches between the widget and the main window, some of them close after each other (shell.md section 10.14): the sampled frames of the whole
run must show no layout in the other's size. Called by window_switch_lib.run after its ten calm switches; `d` is its Daemon, `refs` the two reference grids."""
import time

import window_switch_lib as lib

GAPS = [2.0, 0.10, 0.15, 0.20, 0.12, 0.10, 0.18, 1.0]  # seconds between two calls; the short ones are the race


def rapid(d, refs, results, report, count=48):
    s = lib.Sampler()
    s.start()
    time.sleep(0.4)
    modes, t_first, t_last = ["full", "compact"], None, None
    for i in range(count):
        want = modes[i % 2]
        t_last = time.monotonic()
        t_first = t_first or t_last
        d.api("POST", "/api/ui/window", {"mode": want})
        time.sleep(GAPS[i % len(GAPS)])
    time.sleep(2.5)
    s.stop = True
    s.join()
    bad, seen = lib.judge(s.frames, refs, t_first)
    want = modes[(count - 1) % 2]
    last = lib.first_with(seen, refs, want, t_last)
    report.append(f"rapid: {count} switches, gaps {GAPS}: {len(seen)} frames sampled, {len(bad)} with a layout in the other's size{(' ' + str(bad[:6])) if bad else ''}; the last one shows its layout after {last}")
    results[f"{count} switches, 36 of them 100 to 200 ms after each other: no sampled frame ({len(seen)}) has one layout in the other's size (bad: {bad[:3]})"] = not bad and len(seen) > 100
    results["the last of the rapid switches ends in its own layout and size"] = last is not None
