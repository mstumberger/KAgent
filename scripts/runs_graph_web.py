"""A run drawn (docs/specs/diagrams.md section 10): the plan as a graph in the Plan tab and the time of the run in the Overview. First the two pure
functions without a browser (scripts/runs-graph/main.ts), then the page against a mock run. scripts/test-runs-web.py imports this; alone:
python3 scripts/runs_graph_web.py (the ports and KAGENT_DIST as for that suite)."""
import asyncio, datetime, json, os, re, shutil, subprocess, sys, tempfile

import picker_web_lib as lib
from picker_web_lib import set_run
from runs_web_lib import ALL, CFG, HASH, P1, TXT, run, task, updated

NOW = datetime.datetime.now(datetime.timezone.utc)


def ago(seconds):
    return (NOW - datetime.timedelta(seconds=seconds)).strftime("%Y-%m-%dT%H:%M:%SZ")


def pure(results, root):
    """The checks of main.ts as entries of `results`."""
    out = tempfile.mkdtemp(prefix=".rn-graph.", dir=f"{root}/web")
    try:
        subprocess.run([f"{root}/web/node_modules/.bin/vite", "build", "--ssr", f"{root}/scripts/runs-graph/main.ts", "--outDir", out, "--emptyOutDir", "--logLevel", "error"],
                       cwd=f"{root}/web", check=True, timeout=120)
        entry = next(f for f in os.listdir(out) if f.startswith("main."))
        said = subprocess.run(["node", f"{out}/{entry}"], capture_output=True, text=True, timeout=120)
        checks = 0
        for line in said.stdout.splitlines():
            if line.startswith(("PASS ", "FAIL ")):
                checks += 1
                results[line[5:]] = line.startswith("PASS ")
        results["run drawn: the checks ran to the end"] = said.returncode == 0 and checks >= 20
        if said.returncode:
            print(said.stderr[-3000:])
    finally:
        shutil.rmtree(out, ignore_errors=True)


def attempt(n, start, end=None, outcome=None):
    return {"n": n, "startedAt": start, "endedAt": end, "worker": "subagent:implementer", "model": None, "auto": False, "outcome": outcome, "transient": False, "reason": "",
            "usage": {"requests": None, "inputTokens": None, "outputTokens": None, "cost": None, "seconds": 0, "unreportedRequests": 0, "unpricedRequests": 0, "refused": 0}}


def worker(session):
    return {"role": "implementer", "session": session, "round": 1, "startedAt": ago(4000), "endedAt": None}


HOSTILE = '<img src=x onerror="window.__pwned=1"></svg>'
TASKS = [
    task("T1", "Focus core", "done", round=1, startedAt=ago(4600), endedAt=ago(4000), workers=[worker("w1")], changedFiles=["a.rs"], attempts=[attempt(1, ago(4600), ago(4000), "done")]),
    task("T2", "Overlay click", "implementing", dependsOn=["T1"], round=2, startedAt=ago(4000), workers=[worker("w3")], files=["b.rs"],
         attempts=[attempt(1, ago(4000), ago(3000), "failed"), attempt(2, ago(3000))]),
    task("T3", "Docs", "waiting", dependsOn=["T2", "T3", "nothing"]),
    task("T4", HOSTILE, "failed", dependsOn=["T1"], startedAt=ago(3900), endedAt=ago(3800)),
    task("T5", "Ask me", "needs_owner", dependsOn=["T1"], startedAt=ago(3900), attempts=[attempt(1, ago(3900))]),
    task("T6", "Dropped", "dropped", dependsOn=["T3"]),
]
G1 = run("run_eeee1", "Draw the run", "working", P1, TASKS)
G2 = run("run_eeee2", "Approve the graph", "awaiting_approval", P1, [task("T1", "One", "waiting"), task("T2", "Two", "waiting", dependsOn=["T1"])])
G3 = run("run_eeee3", "Too many", "working", P1, [task(f"T{i}", f"Task {i}", "waiting") for i in range(41)])
G4 = run("run_eeee4", "Over", "stopped", P1, [task("T1", "Left open", "stopped", startedAt=ago(4600), attempts=[attempt(1, ago(4600))]),
                                              task("T2", "No end", "implementing", startedAt=ago(4500), attempts=[attempt(1, ago(4500))]),
                                              task("T3", "Bad", "done", startedAt="not a time", endedAt=ago(10))], updatedAt=ago(1000))
G5 = run("run_eeee5", "Very long", "done", P1, [task(f"T{i}", f"Task {i}", "done", startedAt=ago(5000 - i), endedAt=ago(4000 - i), attempts=[attempt(1, ago(5000 - i), ago(4000 - i), "done")]) for i in range(101)])
CFG_G = dict(CFG, runs=[G1, G2, G3, G4, G5], run_children={}, run_diffs={}, details={})

# The page's 30 s timers, counted.
TIMERS = """(() => { const set = window.setInterval, clear = window.clearInterval; window.__every = new Map();
  window.setInterval = (f, ms, ...a) => { const id = set(f, ms, ...a); if (ms === 30000) window.__every.set(id, f); return id; };
  window.clearInterval = (id) => { window.__every.delete(id); clear(id); }; })();"""

NODES = ".rn-graph [data-node]"
NODE = lambda i: f".rn-graph [data-node={i}]"
SWITCH = lambda word: f"[...document.querySelectorAll('.rn-views button')].find(b => b.textContent === '{word}')"


async def tab(page, name):
    await page.js(f"[...document.querySelectorAll('[role=tab]')].find(b => b.textContent === '{name}').click()")


async def both(page, name):
    """A screenshot in each theme: the theme is `data-theme` on the root, the rest is CSS."""
    for theme in lib.THEMES:
        await page.js(f"document.documentElement.dataset.theme = '{theme}'")
        await page.shot(f"{name}-{theme}")
    await page.js("document.documentElement.dataset.theme = 'dark'")


async def pick(page, i):
    """An SVG element has no click(): the event is sent to it."""
    await page.until(f"!!document.querySelector('{NODE(i)}')", i)
    await page.js(f"document.querySelector('{NODE(i)}').dispatchEvent(new MouseEvent('click', {{bubbles: true}}))")


async def open_run(env, rid, name="Plan"):
    page = env.page
    await page.click_when(f".rn-run[data-run={rid}]", rid, drawn=False)
    await page.until(f"document.querySelector('.rn-run-head h2')?.textContent === {json.dumps({r['id']: r['title'] for r in CFG_G['runs']}[rid])}", rid)
    await tab(page, name)


async def graph(page):
    await page.js(f"{SWITCH('Graph')}.click()")
    await page.until("!!document.querySelector('.rn-graph svg.dg-flow, .rn-graph-large')", "the graph")


async def graph_page(env, results, theme):
    page = env.page
    t = f"{theme} 1200x820"
    await env.size(1200, 820)
    await env.open(theme, hash=HASH, init=TIMERS, **CFG_G)
    await page.until("document.querySelectorAll('.rn-run').length === 5", "the five runs")
    errors = len(page.errors)
    await open_run(env, "run_eeee1")
    await page.until("!!document.querySelector('.rn-table')", "the table")
    results[f"{t}: graph: the table is the default, with a switch over it"] = await page.js("!document.querySelector('.rn-graph') && document.querySelectorAll('.rn-views button[aria-pressed]').length === 2 && " + SWITCH("Table") + ".getAttribute('aria-pressed') === 'true'")
    # The switch by keyboard.
    await page.js(f"{SWITCH('Table')}.focus()")
    await page.key("Tab", "Tab", 9)
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("!!document.querySelector('.rn-graph svg.dg-flow')", "the graph by keyboard")
    results[f"{t}: graph: the switch works by keyboard and replaces the table"] = await page.js("!document.querySelector('.rn-table') && " + SWITCH("Graph") + ".getAttribute('aria-pressed') === 'true'")
    nodes = await page.js(ALL(NODES, "n => [n.dataset.node, n.getAttribute('aria-label'), n.getAttribute('class')]"))
    results[f"{t}: graph: a node per task, with its id, title, state and round in its name"] = [n[0] for n in nodes] == ["T1", "T2", "T3", "T4", "T5", "T6"] and nodes[1][1] == "T2 Overlay click, implementing, round 2, step"
    results[f"{t}: graph: each node's class says its kind and tone"] = [n[2].replace("dg-node ", "") for n in nodes] == ["dg-n-ok", "dg-n-step dg-t-active", "dg-n-wait", "dg-n-fail", "dg-n-step dg-t-attention", "dg-n-step dg-t-off"]
    said = (await page.js("document.querySelector('.rn-graph svg.dg-flow desc').textContent")).split("\n")[6:]
    results[f"{t}: graph: the edges run from the task needed first, unknown and own ids skipped"] = await page.js("document.querySelectorAll('.rn-graph [data-edge]').length") == 5 and [s.split(" to ")[0] for s in said] == ["T1 Focus core", "T2 Overlay click", "T1 Focus core", "T1 Focus core", "T3 Docs"]
    borders = await page.js(ALL(".rn-graph .dg-shape", "s => getComputedStyle(s).strokeWidth + ' ' + getComputedStyle(s).strokeDasharray"))
    results[f"{t}: graph: a task at work, one that needs the owner and one left are drawn apart"] = len({borders[i] for i in (1, 2, 4, 5)}) == 4
    results[f"{t}: graph: it opens with every task in sight"] = await page.js("(() => { const b = document.querySelector('.rn-graph .dg-pan').getBoundingClientRect(); return [...document.querySelectorAll('.rn-graph .dg-shape')].every(s => { const r = s.getBoundingClientRect(); return r.left >= b.left && r.right <= b.right; }); })()")
    results[f"{t}: graph: the badge says live"] = await page.js(TXT(".rn-graph .dg-badge")) == "live"
    texts = await page.js("({img: document.querySelectorAll('.rn-graph img, .rn-graph script').length, pwned: window.__pwned === undefined, shown: document.querySelector('.rn-graph [data-node=T4]').textContent})")
    results[f"{t}: graph: a hostile title is shown as text and runs nothing"] = texts["img"] == 0 and texts["pwned"] and "<img" in texts["shown"]
    await both(page, "graph")
    # Choosing: the line below and its buttons.
    await pick(page, "T3")
    await page.until("!!document.querySelector('.rn-chosen')", "the chosen task")
    results[f"{t}: graph: the line names the chosen task, without buttons it has no use for"] = await page.js(ALL(".rn-chosen button")) == [] and await page.js(TXT(".rn-chosen")) == "T3 Docs waiting"
    await pick(page, "T3")
    await page.until("!document.querySelector('.rn-chosen')", "cleared by the same node")
    # By keyboard: the first node holds the Tab stop, arrows move, Enter chooses, Escape clears.
    await page.js("document.querySelector('.rn-graph [data-node][tabindex=\"0\"]').focus()")
    await page.key("ArrowDown", "ArrowDown", 40)
    moved = await page.js("document.activeElement.dataset.node")
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("!!document.querySelector('.rn-chosen')", "chosen by keyboard")
    by_key = await page.js("document.querySelector('.rn-chosen').dataset.chosenTask")
    await page.key("Escape", "Escape", 27)
    await page.until("!document.querySelector('.rn-chosen')", "Escape")
    results[f"{t}: graph: arrows, Enter and Escape choose and clear"] = moved not in (None, "T1") and by_key == moved
    # An update in place keeps choice, zoom and scroll.
    await pick(page, "T2")
    await page.until("!!document.querySelector('.rn-chosen button')", "T2 chosen")
    results[f"{t}: graph: a task with a worker and files has both buttons"] = await page.js(ALL(".rn-chosen button")) == ["Open worker", "Changes"]
    await both(page, "graph-chosen")
    for _ in range(5):
        await page.js("document.querySelector('.rn-graph [aria-label=\"Zoom in\"]').click()")
        await asyncio.sleep(0.05)
    await page.js("(() => { const b = document.querySelector('.rn-graph .dg-pan'); b.scrollLeft = 40; b.scrollTop = 120; })()")
    state = "(() => { const b = document.querySelector('.rn-graph .dg-pan'); return [document.querySelector('.rn-graph .dg-scale').textContent, b.scrollLeft, b.scrollTop]; })()"
    before = await page.js(state)
    laid = "performance.getEntriesByName('dg-flow-layout').length"
    count = await page.js(laid)
    set_run("run_eeee1", {"report": "nothing drawn changed", "updatedAt": ago(1)})
    await updated(page, "run_eeee1")
    await asyncio.sleep(0.4)
    results[f"{t}: graph: an update that changes nothing drawn makes no new layout"] = await page.js(laid) == count
    set_run("run_eeee1", tasks={"T2": {"state": "in_review"}, "T3": {"state": "implementing"}})
    await updated(page, "run_eeee1")
    await page.until("document.querySelector('.rn-graph [data-node=T3]').classList.contains('dg-t-active')", "the new states")
    after = await page.js(state)
    kept = await page.js("({chosen: document.querySelector('.rn-graph [data-node=T2]').getAttribute('aria-pressed'), line: document.querySelector('.rn-chosen').textContent})")
    results[f"{t}: graph: an update keeps the choice and its line says the new state"] = kept["chosen"] == "true" and "in review" in kept["line"]
    results[f"{t}: graph: an update keeps the zoom and the scroll ({before} {after})"] = before == after and before[1] > 0 and before[2] > 0
    # A chosen task that is gone is cleared without an error.
    set_run("run_eeee1", {"tasks": [x for x in TASKS if x["id"] != "T2"]})
    await updated(page, "run_eeee1")
    await page.until("document.querySelectorAll('.rn-graph [data-node]').length === 5", "T2 gone")
    results[f"{t}: graph: a chosen task that is gone is cleared"] = await page.js("!document.querySelector('.rn-chosen') && !document.querySelector('.rn-graph [data-chosen]') && !document.querySelector('.rn-graph [data-dim]')") and len(page.errors) == errors
    set_run("run_eeee1", {"tasks": TASKS})
    await updated(page, "run_eeee1")
    await page.until("document.querySelectorAll('.rn-graph [data-node]').length === 6", "T2 back")
    # The two buttons.
    await pick(page, "T2")
    await page.click_text_when(".rn-chosen", "button", "Changes", "Changes of T2")
    await page.until("[...document.querySelectorAll('[role=tab][aria-selected=true]')].some(b => b.textContent === 'Changes T2')", "the changes tab")
    results[f"{t}: graph: Changes opens the task's changes"] = True
    await tab(page, "Plan")
    await page.until("!!document.querySelector('.rn-graph svg.dg-flow')", "the graph again")
    await pick(page, "T2")
    await page.click_text_when(".rn-chosen", "button", "Open worker", "the worker of T2")
    await page.until("[...document.querySelectorAll('[role=tab][aria-selected=true]')].some(b => b.textContent === 'Worker T2')", "the worker tab")
    results[f"{t}: graph: Open worker opens the task's worker"] = True
    await tab(page, "Plan")
    # Full size and Save are the frame's.
    await page.until("!!document.querySelector('.rn-graph svg.dg-flow')", "the graph once more")
    await page.click_text_when(".rn-graph", "button", "Save as SVG", "Save as SVG")
    await page.click_text_when(".rn-graph", "button", "Full size", "Full size")
    await page.until("!!document.querySelector('.dg-full svg.dg-flow')", "full size")
    await page.key("Escape", "Escape", 27)
    results[f"{t}: graph: Full size opens and closes, and saving does not fail"] = await page.js("!document.querySelector('.dg-full') && !document.querySelector('.dg-failed')")
    # Both themes and the narrow width.
    await lib.in_themes(page, results, f"{t}: graph: the page does not scroll sideways", "document.documentElement.scrollWidth <= innerWidth")
    await env.size(700, 820)
    await page.js("window.dispatchEvent(new Event('resize'))")
    await asyncio.sleep(0.3)
    await lib.in_themes(page, results, f"{theme} 700x820: graph: the page does not scroll sideways", "document.documentElement.scrollWidth <= innerWidth && document.querySelector('.rn-graph .dg').getBoundingClientRect().right <= innerWidth")
    await both(page, "graph-narrow")
    await env.size(1200, 820)
    # The choice of view outlives a reload.
    await page.send("Page.reload")
    await asyncio.sleep(0.5)
    await page.until("!!document.querySelector('.rn-run[data-run=run_eeee2]')", "the page again")
    await open_run(env, "run_eeee2")
    await page.until("!!document.querySelector('.rn-graph svg.dg-flow, .rn-table')", "the plan after a reload")
    results[f"{t}: graph: the switch is kept after a reload"] = await page.js("!!document.querySelector('.rn-graph svg.dg-flow') && !document.querySelector('.rn-table')")
    results[f"{t}: graph: while the plan waits, the approval card and the graph are both there"] = await page.js("!!document.querySelector('.rn-approval') && document.querySelectorAll('.rn-graph [data-node]').length === 2 && document.querySelectorAll('.rn-graph [data-edge]').length === 1")
    await both(page, "graph-approval")
    await open_run(env, "run_eeee3")
    await page.until("!!document.querySelector('.rn-graph-large')", "41 tasks")
    results[f"{t}: graph: 41 tasks are not drawn, and a sentence says so"] = await page.js(TXT(".rn-graph-large")) == "This plan is too large to draw; use the table." and await page.js("!document.querySelector('.rn-plan svg.dg-flow')")
    await page.js(f"{SWITCH('Table')}.click()")
    results[f"{t}: graph: Table brings the table back"] = await page.js("document.querySelectorAll('.rn-table tbody tr').length === 41")


ROWS = ".rn-time svg[role=img] g[data-status]"
ROW = "g => g.dataset.status + '|' + g.querySelector('title').textContent"
TOTAL = "document.querySelector('.rn-time .dg-total').textContent"


async def time_page(env, results, theme):
    page = env.page
    t = f"{theme} 1200x820"
    await env.size(1200, 820)
    await env.open(theme, hash=HASH, init=TIMERS, **CFG_G)
    await page.until("document.querySelectorAll('.rn-run').length === 5", "the five runs")
    errors = len(page.errors)
    # The app has its own 30 s timers: what counts is what the section adds.
    await asyncio.sleep(0.3)
    base = await page.js("window.__every.size")
    await open_run(env, "run_eeee1", "Overview")
    await page.until("!!document.querySelector('.rn-time svg[role=img]')", "the time of the run")
    results[f"{t}: time: the section stands after the steps"] = await page.js("document.querySelector('.rn-time').previousElementSibling.className === 'rn-steps'")
    rows = await page.js(ALL(ROWS, ROW))
    names = [re.split(r": (?:ok|failed|cancelled|not over yet), start ", r.split("|")[1])[0] for r in rows]
    results[f"{t}: time: a row per started task with its attempts"] = names == ["T1 Focus core", "attempt 1: done, implementer", "T2 Overlay click", "attempt 1: failed, implementer", "attempt 2, implementer", "T4 <img src=x onerror=\"window.__pwned=1\"></svg>", "T5 Ask me (needs you)", "attempt 1, implementer"]
    results[f"{t}: time: open spans run, ended ones say how"] = [r.split("|")[0] for r in rows] == ["ok", "ok", "running", "error", "running", "error", "running", "running"]
    axis = await page.js(ALL(".rn-time .dg-tick-label"))
    results[f"{t}: time: the axis and the total are in hours and minutes"] = axis[0] == "0 s" and all(re.fullmatch(r"\d+ (s|min|h)( \d+ (s|min))?", a) for a in axis) and any(a.endswith(" h") or " h " in a for a in axis) and (await page.js(TOTAL)).startswith("total at least 1 h 1")
    hostile = await page.js("({img: document.querySelectorAll('.rn-time img, .rn-time script').length, pwned: window.__pwned === undefined})")
    results[f"{t}: time: a hostile title is text"] = hostile["img"] == 0 and hostile["pwned"]
    results[f"{t}: time: the badge says live, and one 30 s timer runs"] = await page.js(TXT(".rn-time .dg-badge")) == "live" and await page.js("window.__every.size") == base + 1
    before = await page.js(TOTAL)
    await page.js("(() => { const real = Date.now; Date.now = () => real() + 3600000; window.__every.forEach(f => f()); })()")
    await asyncio.sleep(0.2)
    results[f"{t}: time: the timer moves the open bars on"] = await page.js(TOTAL) != before and (await page.js(TOTAL)).startswith("total at least 2 h 1")
    await both(page, "time")
    await lib.in_themes(page, results, f"{t}: time: the page does not scroll sideways", "document.documentElement.scrollWidth <= innerWidth")
    await env.size(700, 820)
    await page.js("window.dispatchEvent(new Event('resize'))")
    await asyncio.sleep(0.3)
    await lib.in_themes(page, results, f"{theme} 700x820: time: the page does not scroll sideways", "document.documentElement.scrollWidth <= innerWidth && document.querySelector('.rn-time .dg').getBoundingClientRect().right <= innerWidth")
    await page.js("document.querySelector('.rn-time').scrollIntoView()")
    await both(page, "time-narrow")
    await env.size(1200, 820)
    # Over: no running bar, no timer.
    await open_run(env, "run_eeee4", "Overview")
    await page.until("document.querySelector('.rn-run-head h2').textContent === 'Over' && !!document.querySelector('.rn-time svg[role=img]')", "the stopped run")
    rows = await page.js(ALL(ROWS, ROW))
    results[f"{t}: time: over, a span without an end is cancelled and a broken time is left out"] = len(rows) == 4 and all(r.startswith("cancelled|") for r in rows) and not any("T3" in r for r in rows)
    results[f"{t}: time: over, the badge says measured and no timer runs"] = await page.js(TXT(".rn-time .dg-badge")) == "measured" and await page.js("window.__every.size") == base
    await both(page, "time-over")
    await open_run(env, "run_eeee5", "Overview")
    await page.until("!!document.querySelector('.rn-time-note')", "over 200 spans")
    results[f"{t}: time: over 200 spans the tasks only, with a line that says so"] = await page.js(f"document.querySelectorAll('{ROWS}').length") == 101 and await page.js(TXT(".rn-time-note")) == "Too many to draw with their attempts: the tasks only."
    await open_run(env, "run_eeee2", "Overview")
    await page.until("document.querySelector('.rn-run-head h2').textContent === 'Approve the graph' && !!document.querySelector('.rn-steps')", "a run that has not started")
    await asyncio.sleep(0.3)
    results[f"{t}: time: no started task, no section"] = await page.js("!document.querySelector('.rn-time')")
    results[f"{t}: time: no error in the page"] = len(page.errors) == errors


async def graph_checks(env, results, theme):
    pure(results, lib.ROOT)
    await graph_page(env, results, theme)
    await time_page(env, results, theme)


async def main():
    results = {}
    async with lib.Env("kagent-runs-graph", tempfile.gettempdir() + "/kagent-v003-runs-graph-shots", settle=True) as env:
        await graph_checks(env, results, "dark")
    return lib.report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
