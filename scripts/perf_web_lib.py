"""The scenario and the measurements of scripts/perf-web.py and scripts/test-perf-web.py (docs/specs/ui-performance.md section 2).

A long conversation from the mock (400 messages) is opened in headless Chrome, a long answer (6000 characters, a table, two code
blocks) is streamed through `window.__emit` in 300 pieces, and the page is measured through the DevTools protocol. The build under test
is made with `--mode perf` (the render counter `window.__renders`); `build_perf()` makes it in a temporary directory."""
import asyncio
import json
import os
import shutil
import statistics
import subprocess
import tempfile
import time

# The suites of the other checkout use the default ports of the library: these have their own.
os.environ.setdefault("KAGENT_TEST_PORT", "18811")
os.environ.setdefault("KAGENT_TEST_CDP", "9341")
import picker_web_lib as lib  # noqa: E402

MARKER = "ZZ-LAST-MARKER"
PIECES, PIECE_MS = 300, 16
ANSWER_CHARS = PIECES * 20

TABLE = "| Budget | GPU | VRAM | Price |\n|--------|-----|------|-------|\n" + "".join(f"| Tier {i} | RTX {3000 + i * 10} | {8 + i} GB | ${300 + i * 25} |\n" for i in range(8))
CODE = "```rust\nfn main() {\n" + "".join(f"    let value_{i} = compute({i}) + {i};\n" for i in range(14)) + "}\n```\n"


def long_answer(n=ANSWER_CHARS):
    """6000 characters: prose, a table, a code block, prose, a code block, a list; cut to exactly `n`."""
    prose = "The tradeoff here is memory against speed, and the numbers below show where each option lands for this machine. "
    parts = [prose * 3, "\n\n" + TABLE, "\n" + prose * 4, "\n\n" + CODE, "\n" + prose * 5, "\n\n" + CODE.replace("value_", "other_"), "\n"]
    parts += [f"- **Item {i}**: {prose}\n" for i in range(40)]
    text = "".join(parts)
    while len(text) < n:
        text += prose
    return text[:n]


def history(count=400):
    """`count` stored messages: short ones, long markdown with tables and code blocks, tool cards, images that are placeholders."""
    out = []
    for i in range(count):
        k = i % 8
        if i == count - 1:
            out.append({"role": "assistant", "content": f"The last answer. {MARKER}"})
        elif k == 0:
            out.append({"role": "user", "content": f"question {i}: what about the memory of this machine?"})
        elif k == 1:
            out.append({"role": "assistant", "content": f"## Answer {i}\n\nA first paragraph with `code` and **bold** text and a [link](https://example.com).\n\n" + TABLE + "\n" + CODE + "\nA closing line.", "toolCalls": []})
        elif k == 2:
            out.append({"role": "assistant", "content": "", "toolCalls": [{"id": f"c{i}", "name": "system_info", "input": {}}]})
        elif k == 3:
            out.append({"role": "tool", "toolCallId": f"c{i - 1}", "toolName": "system_info", "content": "ok " * 40})
        elif k == 4:
            out.append({"role": "user", "content": f"and this picture {i}", "images": [{"id": f"img{i}", "mime": "image/png", "width": 640, "height": 360, "bytes": 1000}]})
        elif k == 5:
            out.append({"role": "assistant", "content": f"Short reply {i}."})
        elif k == 6:
            out.append({"role": "user", "content": f"next, {i}"})
        else:
            out.append({"role": "assistant", "content": f"### Notes {i}\n\n- one\n- two\n- three\n\n" + CODE + "\nDone."})
    return out


INIT = """(() => {
  window.__t = { first: null, long: [], frames: [] };
  const M = %s;
  const seen = () => { const b = document.querySelectorAll('.bubble.assistant'); const l = b[b.length - 1]; return !!l && l.textContent.includes(M); };
  const mo = new MutationObserver(() => { if (window.__t.first === null && seen()) { window.__t.first = performance.now(); } if (window.__t.back === 0 && seen()) { window.__t.back = performance.now(); } });
  const start = () => mo.observe(document.documentElement, { childList: true, subtree: true, characterData: true });
  if (document.documentElement) start(); else document.addEventListener('DOMContentLoaded', start);
  window.__t.back = null;
  try { new PerformanceObserver((l) => { for (const e of l.getEntries()) window.__t.long.push(e.duration); }).observe({ entryTypes: ['longtask'] }); } catch (e) {}
  window.__frames = (on) => {
    if (!on) { window.__frameStop = true; return window.__t.frames; }
    window.__frameStop = false; window.__t.frames = []; window.__t.long = [];
    let last = performance.now();
    const tick = (now) => { window.__t.frames.push(now - last); last = now; if (!window.__frameStop) requestAnimationFrame(tick); };
    requestAnimationFrame(tick);
  };
  window.__frame2 = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r())));
})();""" % json.dumps(MARKER)


def build_perf(out=None):
    """The page with the render counter, built in `out` (a temporary directory when None); the directory is returned."""
    out = out or tempfile.mkdtemp(prefix="kagent-perf-dist-")
    subprocess.run(["npx", "vite", "build", "--mode", "perf", "--outDir", out, "--emptyOutDir", "--logLevel", "error"], cwd=f"{lib.ROOT}/web", check=True, timeout=300)
    return out


async def metrics(page):
    r = await page.send("Performance.getMetrics")
    return {m["name"]: m["value"] for m in r["metrics"]}


def busy(m):
    """Script, layout and style time in ms from the metrics of the protocol."""
    return (m["ScriptDuration"] + m["LayoutDuration"] + m["RecalcStyleDuration"]) * 1000


async def collect_garbage(page):
    await page.send("HeapProfiler.collectGarbage")
    await asyncio.sleep(0.2)
    await page.send("HeapProfiler.collectGarbage")


async def one_run(env):
    """One run of the scenario; the numbers as a dict."""
    page = env.page
    msgs = history()
    await env.open("dark", init=INIT, messages={"s1": msgs}, sessions={"s1": {"title": "Long conversation", "updatedAt": "2026-11-28T09:00:00Z"}})
    await page.until(f"(() => {{ const b = document.querySelectorAll('.bubble.assistant'); const l = b[b.length - 1]; return !!l && l.textContent.includes({json.dumps(MARKER)}); }})()", "the last message of the long conversation", seconds=30)
    await asyncio.sleep(1.0)
    for domain in ("Performance", "HeapProfiler"):
        await page.send(f"{domain}.enable")
    out = {}
    out["first_render_ms"] = round(await page.js("window.__t.first"), 1)
    out["dom_elements"] = await page.js("document.getElementsByTagName('*').length")
    out["dom_bubbles"] = await page.js("document.querySelectorAll('.bubble, .tool-card').length")
    out["at_bottom"] = await page.js("(() => { const m = document.querySelector('.messages'); return m.scrollHeight - m.scrollTop - m.clientHeight < 40; })()")
    await collect_garbage(page)
    heap0 = (await metrics(page))["JSHeapUsedSize"]
    emit = lambda ev: page.js("window.__emit(%s)" % json.dumps(dict(ev, sessionId="s1")))
    await emit({"type": "turnStarted", "turnId": "t1", "input": "go"})
    await emit({"type": "messageAppended", "message": {"role": "user", "content": "write the long answer"}})
    await asyncio.sleep(0.3)
    answer = long_answer()
    pieces = [answer[i:i + 20] for i in range(0, len(answer), 20)]
    await page.js("window.__renders = {}; window.__frames(true)")
    per = []
    for p in pieces:
        before = busy(await metrics(page))
        await emit({"type": "textDelta", "turnId": "t1", "text": p})
        await page.js("window.__frame2()")
        per.append(busy(await metrics(page)) - before)
        await asyncio.sleep(PIECE_MS / 1000)
    frames = await page.js("window.__frames(false)")
    renders = await page.js("window.__renders")
    longs = await page.js("window.__t.long")
    shown = await page.js("[...document.querySelectorAll('.bubble.assistant')].pop().textContent.length")
    out["streamed_text_shown"] = shown >= len(answer) - 400
    heap1 = (await metrics(page))["JSHeapUsedSize"]
    await emit({"type": "messageAppended", "message": {"role": "assistant", "content": answer}})
    await emit({"type": "turnFinished", "turnId": "t1", "status": "completed", "usage": {"inputTokens": 0, "outputTokens": 0}})
    await asyncio.sleep(0.8)
    await collect_garbage(page)
    heap2 = (await metrics(page))["JSHeapUsedSize"]
    out["piece_ms_median"] = round(statistics.median(per), 2)
    out["piece_ms_p95"] = round(sorted(per)[int(len(per) * 0.95)], 2)
    out["piece_ms_total"] = round(sum(per), 1)
    out["long_tasks_over_50ms"] = len([d for d in longs if d > 50])
    out["long_task_max_ms"] = round(max(longs), 1) if longs else 0
    out["frames_dropped"] = len([f for f in frames if f > 25])
    out["frames"] = len(frames)
    out["heap_before_mb"] = round(heap0 / 1e6, 1)
    out["heap_after_stream_mb"] = round(heap1 / 1e6, 1)
    out["heap_growth_after_gc_mb"] = round((heap2 - heap0) / 1e6, 1)
    out["renders_total"] = renders
    out["renders_per_piece"] = {k: round(v / len(pieces), 3) for k, v in renders.items()}
    out["dom_elements_after_stream"] = await page.js("document.getElementsByTagName('*').length")
    # The switch: to Alerts and back to the conversation (a click on its row in the sidebar).
    sw = await page.js("""(async () => {
      const t0 = performance.now();
      [...document.querySelectorAll('.sb-nav-item')].find(b => b.textContent.includes('Alerts')).click();
      await window.__frame2();
      const t1 = performance.now();
      window.__t.back = 0;
      [...document.querySelectorAll('.sb-item')].find(r => r.querySelector('.sb-title').textContent === 'Long conversation').querySelector('.sb-row-main').click();
      const end = performance.now() + 8000;
      while (!window.__t.back && performance.now() < end) await new Promise((r) => setTimeout(r, 4));
      await window.__frame2();
      return [t1 - t0, window.__t.back - t1, performance.now() - t1];
    })()""")
    out["switch_away_ms"] = round(sw[0], 1)
    out["switch_back_ms"] = round(sw[1], 1)
    out["switch_back_settled_ms"] = round(sw[2], 1)
    # The pictures of the history are placeholders on purpose: the mock has no bytes for them (404).
    out["errors"] = [e for e in page.errors if "recording" not in e and "/images/" not in e][:3]
    return out


KEYS = [("first_render_ms", "first render (ms)"), ("piece_ms_median", "script+layout per piece, median (ms)"), ("piece_ms_p95", "script+layout per piece, p95 (ms)"),
        ("piece_ms_total", "script+layout, whole stream (ms)"), ("long_tasks_over_50ms", "long tasks over 50 ms"), ("long_task_max_ms", "longest task (ms)"),
        ("frames_dropped", "frames over 25 ms"), ("heap_before_mb", "heap before (MB)"), ("heap_after_stream_mb", "heap after stream (MB)"),
        ("heap_growth_after_gc_mb", "heap growth after GC (MB)"), ("dom_elements", "DOM elements, conversation"), ("dom_elements_after_stream", "DOM elements, after stream"),
        ("switch_away_ms", "switch away (ms)"), ("switch_back_ms", "switch back, to the last message (ms)")]


def table(run):
    lines = [f"{label:46} {run[key]}" for key, label in KEYS]
    lines.append(f"{'renders per piece':46} " + ", ".join(f"{k} {v}" for k, v in sorted(run["renders_per_piece"].items())))
    return "\n".join(lines)


async def runs(dist, count=1):
    """`count` runs of the scenario against the build in `dist` (a fresh browser page each)."""
    lib.DIST = dist
    results = []
    async with lib.Env("kagent-perf", tempfile.gettempdir() + "/kagent-perf-shots") as env:
        for _ in range(count):
            results.append(await one_run(env))
    return results


def cleanup(dist, made):
    if made:
        shutil.rmtree(dist, ignore_errors=True)
    shutil.rmtree(tempfile.gettempdir() + "/kagent-perf-shots", ignore_errors=True)
