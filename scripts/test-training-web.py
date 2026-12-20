#!/usr/bin/env python3
"""Settings -> Training (docs/specs/training.md section 15), in headless Chrome against a mocked API.

The mock and the page driver are picker_web_lib.py; this suite adds the `/api/training` routes to it (its `ROUTES` hook), so no daemon is asked and nothing is
trained, fetched or executed. Checks: the machine card (the sandbox, the toolchain, the environment and its one click, the night window), the list of runs, the
steps of a new run (the teacher with the terms line for a hosted one only, the budget, the students filtered by the card, the name, when, the summary with its
estimate and its refusals), Start, a run's page (live counts and reasons, the loss curve, Pause, Resume, Cancel, the before and after table, the offer, "Use this model
for..."), and the first-use path "Try the pipeline"; the sources of a run (training_sources_web.py). Dark and light at 1200x820, and 700x500; screenshots go to /tmp/kagent-v003-training-web-shots/. Run from the repo
root with KAGENT_DIST set to a build of web/ (`npx vite build --outDir <dir>`) and the two port variables."""
import tempfile
import asyncio, copy, json, re, sys, urllib.parse
import picker_web_lib as lib
import training_sources_web as tsw
from picker_web_lib import Env, calls, report

HASH = "&view=settings&section=training"
MODELS = [lib.model("anthropic", "Anthropic", "claude-opus-4-6", [], True), lib.model("gemini", "Google Gemini", "models/gemini-3.8-flash", [], True),
          lib.model("ollama", "Ollama", "qwen3:8b", local=True), lib.model("lanbox", "Lan box", "qwen3:32b", local=True)]
STUDENTS = [
    {"student": {"id": "qwen2.5-coder-1.5b", "name": "Qwen2.5 Coder 1.5B Instruct", "params": "1.5B", "needMb": 3000, "downloadGb": 1.5, "ggufGb": 1.1, "ollama": "qwen2.5-coder:1.5b", "tiny": True, "note": "Small: for trying the pipeline."}, "fit": "fits", "offered": True, "fitNote": ""},
    {"student": {"id": "qwen2.5-coder-7b", "name": "Qwen2.5 Coder 7B Instruct", "params": "7B", "needMb": 7800, "downloadGb": 5.5, "ggufGb": 4.7, "ollama": "qwen2.5-coder:7b", "tiny": False, "note": "The first choice."}, "fit": "fits", "offered": True, "fitNote": ""},
    {"student": {"id": "qwen2.5-coder-14b", "name": "Qwen2.5 Coder 14B Instruct", "params": "14B", "needMb": 11300, "downloadGb": 9.5, "ggufGb": 9.0, "ollama": "qwen2.5-coder:14b", "tiny": False, "note": "Strongest."}, "fit": "tight", "offered": True, "fitNote": "tight on 12 GB: nothing else may use the card"},
    {"student": {"id": "huge-70b", "name": "A 70B base", "params": "70B", "needMb": 48000, "downloadGb": 40, "ggufGb": 40, "ollama": "x:70b", "tiny": False, "note": ""}, "fit": "tooBig", "offered": False, "fitNote": "needs about 48000 MB, the card has 12288 MB"},
]
COUNTS = dict(requests=0, generated=0, dropped={}, accepted=0, rejected=0, skipped=0, rejections={}, train=0, heldout=0, trainAccepted=0, heldoutAccepted=0, evaluated=0, toEvaluate=0)
CONFIG = {"name": "rust-coder", "language": "rust", "sources": ["taxonomy"], "teacher": "ollama::qwen3:8b", "budget": {"samples": 300, "maxUsd": None, "maxRequests": None, "requestsPerMinute": 30, "concurrency": 2},
          "student": "qwen2.5-coder-7b", "when": "window", "seed": 1, "tryPipeline": False}
EVAL = {"heldout": {"n": 24, "base": 6, "trained": 12, "baseRate": 25.0, "trainedRate": 50.0, "changePoints": 25.0,
                    "perConcept": [{"concept": "lifetimes", "n": 8, "base": 2, "trained": 5}, {"concept": "channels", "n": 8, "base": 2, "trained": 4}, {"concept": "parsing", "n": 8, "base": 2, "trained": 3}]},
        "general": {"n": 12, "base": 9, "trained": 9, "baseRate": 75.0, "trainedRate": 75.0, "changePoints": 0.0}, "rule": {"minTasks": 20, "marginPoints": 5, "generalTolerancePoints": 10},
        "offer": {"offered": True, "reasons": ["it passed 12 of 24 held-out tasks, the base 6 (+25.0 points); the general tasks went from 9 to 9 of 12"]}, "baseModel": "qwen2.5-coder:7b"}
S = {}


def summary(i, label, state, **kw):
    r = dict(id=i, name=label.rsplit("-v", 1)[0], version=1, label=label, state=state, stage=None, pause=None, error=None, teacher="ollama::qwen3:8b", student="qwen2.5-coder-7b", tryPipeline=False,
             counts=dict(COUNTS), spend={"usd": 0.0, "unpriced": 0}, createdAt="2026-11-29T10:00:00Z", updatedAt="2026-11-29T10:05:00Z", model=None, going=state in ("generating", "validating", "training", "evaluating"))
    r.update(kw)
    return r


def view(r, **kw):
    v = dict(r, config=dict(CONFIG, name=r["name"]), train={"step": 0, "total": 0, "loss": None, "checkpoint": None}, loss=[], eval=None, log=["12:00:01 started"],
             files=[{"name": "config.json", "bytes": 480, "dir": False}, {"name": "samples.jsonl", "bytes": 120000, "dir": False}, {"name": "checkpoints", "bytes": 4096, "dir": True}], topRejections=[], topDropped=[])
    v.update(kw)
    return v


def reset(runs=None, sandbox=True, envs="none", default_teacher=""):
    S.clear()
    S.update(runs={r["id"]: copy.deepcopy(r) for r in (runs or [])}, sandbox=sandbox, env=envs, env_reads=0, started=[])
    lib.STUB["settings"]["training"] = {"defaultTeacher": default_teacher, "windowFrom": "23:00", "windowTo": "07:00", "requireClippy": True, "maxFileKb": 64, "allowUnknownLicence": False}


def overview():
    ok = S["sandbox"]
    s = S["env"]
    if s == "running":
        S["env_reads"] += 1
        if S["env_reads"] >= 3:
            S["env"] = s = "ready"
    cfg = lib.STUB["settings"]["training"]
    return {"settings": cfg, "window": {"from": cfg["windowFrom"], "to": cfg["windowTo"]},
            "validator": {"available": ok, "sandbox": {"mechanism": "bwrap" if ok else None, "scope": ok, "tried": [], "missing": None if ok else "No way to cut the network was found. Install `bubblewrap` (`bwrap`) or allow unprivileged user namespaces; KAgent will not run model-written code without it."},
                          "cargo": {"path": "/home/me/.rustup/toolchains/stable/bin/cargo", "clippy": False}, "cargoMissing": None, "requireClippy": True},
            "taxonomy": {"language": "rust", "label": "Rust", "concepts": [{"id": f"c{i}", "name": f"concept {i}", "group": "core"} for i in range(24)], "taskTypes": [{"id": t, "testable": True} for t in "abcdef"], "difficulties": ["easy", "medium", "hard"], "domains": 18},
            "students": STUDENTS,
            "env": {"state": s, "packages": ["unsloth", "trl", "peft"], "from": ["pypi.org", "files.pythonhosted.org"], "sizeGb": 8, "error": None, "tail": ["Collecting unsloth"] if s == "running" else [], "needs": "Python 3 with venv and pip. The GGUF export also needs a C compiler and cmake."},
            "card": {"loaded": [], "vramTotalMb": 12288, "vramFreeMb": 11000, "now": "2026-11-29T14:00:00+01:00", "inWindow": False},
            "runs": sorted(S["runs"].values(), key=lambda r: r["id"], reverse=True), "going": next((r["id"] for r in S["runs"].values() if r["going"]), None)}


def route(method, path, body):
    if not path.startswith(("/api/training", "/api/agents", "/api/settings")):
        return None
    if path == "/api/agents" and method == "GET":
        return 200, {"agents": [{"name": "explore", "builtIn": True}, {"name": "rustacean", "builtIn": False}]}
    if path == "/api/settings" and method == "PUT" and "training" in (body or {}):
        lib.CALLS.append(f"PUT /api/settings {json.dumps(body, sort_keys=True)}")
        lib.STUB["settings"]["training"].update(body["training"])
        return 200, lib.STUB["settings"]
    if path == "/api/training" and method == "GET":
        return 200, overview()
    if path == "/api/training/teacher":
        ref = urllib.parse.parse_qs(lib.QUERY["v"])["ref"][0]
        # `lanbox` is on this network (local for the price and the terms) but not on this machine (training.md section 18.3).
        local, priced = ref.startswith(("ollama::", "lanbox::")), not ref.startswith("gemini::")
        terms = None if local else "Some providers' terms forbid training a model on their model's output. Check this provider's terms: it is for you to decide, and KAgent does not block it."
        return 200, {"teacher": {"modelRef": ref, "name": ref.split("::")[1], "tools": not local, "local": local, "onThisMachine": ref.startswith("ollama::")}, "priced": priced or local, "terms": terms}
    if path == "/api/training/estimate" and method == "POST":
        c = body["config"]
        b = c["budget"]
        hosted_unpriced = c["teacher"].startswith("gemini::")
        problems = []
        if not c["teacher"].startswith("ollama::") and b["maxUsd"] is None and b["maxRequests"] is None:
            problems.append("a hosted teacher needs a cap: dollars (when its price is listed) or requests")
        if hosted_unpriced and b["maxUsd"] is not None:
            problems.append("this teacher has no listed price, so a dollar cap cannot be kept: give a cap on requests instead")
        cost = 0.0 if c["teacher"].startswith("ollama::") else None if hosted_unpriced else round(b["samples"] * 0.014, 2)
        lib.CALLS.append(f"POST /api/training/estimate {json.dumps(c['budget'], sort_keys=True)}")
        return 200, {"estimate": {"requests": int(b["samples"] * 1.2), "costUsd": cost, "minutes": {"generate": 30, "validate": 10, "train": 95, "evaluate": 15, "total": 150}, "diskGb": 11.4, "notes": ["The numbers are rough: the budget is what holds."]},
                     "problems": problems, "terms": None if c["teacher"].startswith("ollama::") else "Some providers' terms forbid training a model on their model's output."}
    if path == "/api/training/runs" and method == "POST":
        lib.CALLS.append(f"POST /api/training/runs {json.dumps(body['config'], sort_keys=True)}")
        S["started"].append(body["config"])
        r = summary("r-20261129-150000-aaaa", f"{body['config']['name']}-v1", "generating", stage="generating", tryPipeline=body["config"]["tryPipeline"])
        S["runs"][r["id"]] = r
        return 201, {"run": view(r)}
    m = re.match(r"/api/training/runs/([^/]+)(?:/(\w+))?$", path)
    if m:
        rid, action = m.groups()
        r = S["runs"].get(rid)
        if not r:
            return 404, {"error": {"code": "not_found", "message": f"no run {rid}"}}
        if action is None and method == "GET":
            return 200, {"run": view(r, **S.get("extra", {}).get(rid, {}))}
        if action is None and method == "DELETE":
            lib.CALLS.append(f"DELETE {path}")
            del S["runs"][rid]
            return 204, {}
        lib.CALLS.append(f"{method} {path} {json.dumps(body, sort_keys=True)}")
        if action == "pause":
            r.update(state="paused", going=False, pause={"kind": "owner", "message": "paused by you"})
        if action == "resume":
            r.update(state="generating", going=True, pause=None, error=None)
        if action == "cancel":
            r.update(state="cancelled", going=False, pause=None)
        if action == "use":
            return 200, {"job": body["job"], "model": "ollama::kagent/rust-coder-v1", "name": "kagent/rust-coder-v1"}
        return 202, {"run": view(r)}
    if path == "/api/training/env/setup":
        lib.CALLS.append(f"{method} {path}")
        S["env"], S["env_reads"] = ("running", 0) if method == "POST" else ("none", 0)
        return 202, {"env": overview()["env"]}
    return None


lib.ROUTES.append(route)
lib.ROUTES.append(tsw.route)
LIVE = summary("r-20261129-140000-bbbb", "rust-coder-v1", "generating", stage="generating", counts=dict(COUNTS, requests=52, generated=40, accepted=0, dropped={"duplicate": 3, "not-json": 2}), spend={"usd": 0.42, "unpriced": 0})
TRAINING = summary("r-20261129-130000-cccc", "rust-coder-v2", "training", stage="training", counts=dict(COUNTS, requests=380, generated=300, accepted=214, rejected=70, skipped=0, rejections={"error[E0425]: cannot find value": 31, "needs a dependency: serde": 22, "test failed: tests::edge": 12, "timed out (tests)": 5}, trainAccepted=180, heldoutAccepted=34))
PAUSED_BUDGET = summary("r-20261129-120000-dddd", "rust-coder-v3", "paused", stage="generating", pause={"kind": "budget-dollars", "message": "the cap of $5.00 would be crossed (spent $4.9100)"}, counts=dict(COUNTS, requests=210, generated=190), spend={"usd": 4.91, "unpriced": 0})
WAITING = summary("r-20261129-110000-eeee", "rust-coder-v4", "paused", stage="training", pause={"kind": "window", "message": "waiting for the night window (23:00 to 07:00)"}, going=True)
DONE = summary("r-20261129-100000-ffff", "rust-coder-v5", "done", counts=dict(COUNTS, requests=380, generated=300, accepted=214, rejected=70, trainAccepted=180, heldoutAccepted=34), model={"dir": "/m/trained/rust-coder-v5", "gguf": "/m/trained/rust-coder-v5/rust-coder-v5.gguf", "ollamaName": "kagent/rust-coder-v5", "offered": True, "reasons": EVAL["offer"]["reasons"]})
FAILED = summary("r-20261129-090000-gggg", "rust-coder-v6", "failed", stage="training", error="only 7 samples of the train concepts passed the checks: at least 20 are needed to train on")
LOSS = [{"step": i, "loss": round(3.0 / (1 + i / 6), 3)} for i in range(1, 41)]


async def pick(page, ref):
    await page.js("document.querySelector('[aria-label=Teacher]').click()")
    await page.until("!!document.querySelector('.mc')", "the chooser")
    await page.js(f"document.querySelector('.mc-provider[data-provider={ref.split('::')[0]}]').click()")
    try:
        await page.js(f"document.querySelector('.mc-model[data-ref={json.dumps(ref)}]').click()")
    except RuntimeError:
        print("CHOOSER:", await page.js("document.querySelector('.mc') ? document.querySelector('.mc').innerText.slice(0, 600) : 'no chooser'"), file=sys.stderr)
        raise
    await asyncio.sleep(0.4)


async def open_page(env, theme, w=1200, h=820, **kw):
    reset(**kw)
    await env.size(w, h)
    await env.open(theme, hash=HASH, models=MODELS)
    await env.page.until("document.querySelector('.settings') && document.querySelector('.settings').dataset.section === 'training' && !!document.querySelector('[data-testid=sandbox]')", "the Training page")


async def machine(env, results, theme):
    page = env.page
    t = f"{theme} 1200x820"
    await open_page(env, theme)
    results[f"{t}: the page is Settings -> Training"] = await page.js("document.querySelector('.ui-section-head h2').textContent === 'Training'")
    results[f"{t}: the sandbox says which mechanism cuts the network"] = await page.js("document.querySelector('[data-testid=sandbox]').textContent.includes('bwrap')")
    results[f"{t}: the toolchain says cargo is found and that clippy is missing and what follows"] = await page.js("(() => { const t = document.querySelector('[data-testid=toolchain]').textContent; return t.includes('cargo found') && t.includes('no clippy: samples are skipped'); })()")
    results[f"{t}: the environment is not set up and the button says what it is, with what will be fetched"] = await page.js("(() => { const e = document.querySelector('[data-testid=env]'); const r = e.closest('.ui-row').textContent; return e.textContent.includes('not set up') && !!e.querySelector('button') && e.querySelector('button').textContent === 'Set up the training environment' && r.includes('pypi.org') && r.includes('8 GB') && r.includes('no root'); })()")
    results[f"{t}: no run yet: an empty state names Try the pipeline"] = await page.js("document.querySelector('.ui-empty').textContent.includes('No runs yet') && document.querySelector('.ui-empty').textContent.includes('Try the pipeline')")
    results[f"{t}: the window is 23:00 to 07:00 and Save window waits for a change"] = await page.js("document.querySelector('[aria-label=\"Window from\"]').value === '23:00' && document.querySelector('[aria-label=\"Window to\"]').value === '07:00' && [...document.querySelectorAll('button')].find(b => b.textContent === 'Save window').disabled")
    await page.shot(f"machine-{theme}")
    before = len(calls())
    await page.js("(() => { const i = document.querySelector('[aria-label=\"Window from\"]'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, '22:30'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await page.until("![...document.querySelectorAll('button')].find(b => b.textContent === 'Save window').disabled", "the save button")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Save window').click()")
    await asyncio.sleep(0.5)
    results[f"{t}: Save window puts only the two times, in the training section"] = calls()[before:] == ['PUT /api/settings {"training": {"windowFrom": "22:30", "windowTo": "07:00"}}']
    # The one click: the environment
    before = len(calls())
    await page.js("document.querySelector('[data-testid=env] button').click()")
    await page.until("document.querySelector('[data-testid=env]').textContent.includes('running')", "the setup running")
    results[f"{t}: the click posts the setup once; the page shows it running with the output"] = calls()[before:] == ["POST /api/training/env/setup"] and await page.js("document.querySelector('[aria-label=\"Setup output\"]').textContent.includes('Collecting unsloth')")
    await page.until("document.querySelector('[data-testid=env]').textContent.includes('ready')", "the environment ready", 15)
    results[f"{t}: when pip is done the page says ready and the button is gone"] = await page.js("!document.querySelector('[data-testid=env] button')")
    # No sandbox
    await open_page(env, theme, sandbox=False)
    results[f"{t}: without a sandbox the page says what is missing and that it will not run code without it"] = await page.js("(() => { const s = document.querySelector('[data-testid=sandbox]').textContent; return s.includes('none') && s.includes('bubblewrap') && s.includes('will not run model-written code'); })()")
    await page.shot(f"no-sandbox-{theme}")


async def runs_list(env, results, theme):
    page = env.page
    t = f"{theme} runs"
    await open_page(env, theme, runs=[LIVE, TRAINING, PAUSED_BUDGET, WAITING, DONE, FAILED])
    await page.until("document.querySelectorAll('.tr-runs li').length === 6", "six runs")
    results[f"{t}: runs are listed newest first with state and counts"] = await page.js("[...document.querySelectorAll('.tr-runs li')].map(l => l.dataset.id.slice(-4)).join() === 'bbbb,cccc,dddd,eeee,ffff,gggg' && document.querySelector('[data-id$=cccc]').textContent.includes('300 samples, 214 accepted, 70 rejected')")
    results[f"{t}: the states are said in words: waiting for the night, paused at its cap"] = await page.js("document.querySelector('[data-id$=eeee]').textContent.includes('waiting for the night') && document.querySelector('[data-id$=dddd]').textContent.includes('paused at its cap')")
    results[f"{t}: a finished run says whether its model was offered"] = await page.js("document.querySelector('[data-id$=ffff]').textContent.includes('offered')")
    await page.shot(f"runs-{theme}")


async def new_run(env, results, theme):
    page = env.page
    t = f"{theme} new run"
    await open_page(env, theme, envs="ready")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'New run').click()")
    await page.until("!!document.querySelector('[data-testid=new-run]')", "the steps")
    results[f"{t}: five steps, the first is Area and sources with the shipped taxonomy"] = await page.js("[...document.querySelectorAll('.tr-steps li')].length === 5 && document.querySelector('.tr-steps li.on').textContent.includes('Area and sources') && document.body.textContent.includes('24 concepts') && !!document.querySelector('[aria-label=\"Code folder\"]')")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Next').click()")
    await page.until("!!document.querySelector('[aria-label=Teacher]')", "the teacher step")
    results[f"{t}: Next waits for a teacher"] = await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Next').disabled")
    await pick(page, "anthropic::claude-opus-4-6")
    results[f"{t}: a hosted teacher shows the terms in one sentence and says it is hosted"] = await page.js("(() => { const x = document.querySelector('[data-testid=terms]'); return !!x && x.textContent.includes('terms forbid training') && x.textContent.includes('for you to decide') && document.querySelector('[data-testid=teacher-info]').textContent.includes('hosted'); })()")
    await page.shot(f"teacher-hosted-{theme}")
    await pick(page, "ollama::qwen3:8b")
    results[f"{t}: a local teacher shows no terms line"] = await page.js("!document.querySelector('[data-testid=terms]') && document.querySelector('[data-testid=teacher-info]').textContent.includes('local')")
    await pick(page, "gemini::models/gemini-3.8-flash")
    results[f"{t}: a teacher with no listed price says so and its dollar cap is off"] = await page.js("document.querySelector('[data-testid=teacher-info]').textContent.includes('no listed price') && document.querySelector('[aria-label=\"Dollar cap\"]').disabled")
    await pick(page, "anthropic::claude-opus-4-6")
    await page.js("(() => { const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; const i = document.querySelector('[aria-label=\"Dollar cap\"]'); set.call(i, '5'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Next').click()")
    await page.until("!!document.querySelector('[role=radiogroup]')", "the student step")
    results[f"{t}: the students come from the card: tight is marked, too big is disabled with its reason"] = await page.js("(() => { const r = id => [...document.querySelectorAll('.tr-student')].find(e => e.dataset.id === id); return r('qwen2.5-coder-7b').dataset.fit === 'fits' && r('qwen2.5-coder-14b').textContent.includes('tight on 12 GB') && r('huge-70b').querySelector('input').disabled && r('huge-70b').textContent.includes('the card has 12288 MB'); })()")
    results[f"{t}: the 7B is chosen first"] = await page.js("[...document.querySelectorAll('.tr-student')].find(e => e.dataset.id === 'qwen2.5-coder-7b').querySelector('input').checked")
    await page.js("(() => { const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; const i = document.querySelector('[aria-label=\"Name of the new model\"]'); set.call(i, 'Bad Name'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    results[f"{t}: a bad name is refused in words and Next waits"] = await page.js("document.querySelector('.ui-inline-bad').textContent.includes('lower case') && [...document.querySelectorAll('button')].find(b => b.textContent === 'Next').disabled")
    await page.js("(() => { const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; const i = document.querySelector('[aria-label=\"Name of the new model\"]'); set.call(i, 'rust-coder-9b'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await page.shot(f"students-{theme}")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Next').click()")
    await page.until("!!document.querySelector('input[name=when]')", "the when step")
    results[f"{t}: when: the night window is the default and says its hours"] = await page.js("document.querySelector('input[name=when]:checked').parentElement.textContent.includes('23:00 to 07:00')")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Next').click()")
    await page.until("!!document.querySelector('[data-testid=estimate]') && document.querySelector('[data-testid=estimate]').textContent.includes('about')", "the summary")
    results[f"{t}: the summary says the estimated time, cost and disk, and the terms again"] = await page.js("(() => { const e = document.querySelector('[data-testid=estimate]').textContent; return e.includes('2 h 30 min') && e.includes('$4.20') && e.includes('11.4 GB'); })()")
    results[f"{t}: Start is on and nothing was posted yet"] = await page.js("!([...document.querySelectorAll('button')].find(b => b.textContent === 'Start').disabled)") and not any(c.startswith("POST /api/training/runs") for c in calls())
    await page.shot(f"summary-{theme}")
    before = len(calls())
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Start').click()")
    await page.until("!!document.querySelector('[data-testid=run-page]')", "the run page")
    posted = [c for c in calls()[before:] if c.startswith("POST /api/training/runs ")]
    body = json.loads(posted[0].split(" ", 2)[2]) if posted else {}
    results[f"{t}: Start posts the config once and opens the run"] = len(posted) == 1 and body.get("teacher") == "anthropic::claude-opus-4-6" and body["budget"]["maxUsd"] == 5 and body["student"] == "qwen2.5-coder-7b" and body["name"] == "rust-coder-9b" and body["when"] == "window" and not body["tryPipeline"]
    # A hosted teacher with no cap: the summary refuses
    await open_page(env, theme, envs="ready")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'New run').click()")
    await page.until("!!document.querySelector('[data-testid=new-run]')", "the steps")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Next').click()")
    await pick(page, "anthropic::claude-opus-4-6")
    for _ in range(3):
        await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Next').click()")
        await asyncio.sleep(0.2)
    await page.until("!!document.querySelector('[data-testid=problem]')", "the refusal")
    results[f"{t}: a hosted teacher with no cap is refused in the summary and Start is off"] = await page.js("document.querySelector('[data-testid=problem]').textContent.includes('needs a cap') && [...document.querySelectorAll('button')].find(b => b.textContent === 'Start').disabled")
    await page.shot(f"refused-{theme}")


async def try_pipeline(env, results, theme):
    page = env.page
    t = f"{theme} try"
    await open_page(env, theme, envs="ready", default_teacher="ollama::qwen3:8b")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Try the pipeline').click()")
    await page.until("!!document.querySelector('[data-testid=summary]') && document.querySelector('[data-testid=estimate]').textContent.includes('about')", "the summary")
    results[f"{t}: Try the pipeline opens at the summary with the tiny config and the default teacher"] = await page.js("(() => { const s = document.querySelector('[data-testid=summary]').textContent; return s.includes('pipeline-test') && s.includes('never offered') && s.includes('Samples20') && s.includes('Qwen2.5 Coder 1.5B') && s.includes('qwen3:8b'); })()")
    before = len(calls())
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Start').click()")
    await page.until("!!document.querySelector('[data-testid=run-page]')", "the run")
    posted = json.loads([c for c in calls()[before:] if c.startswith("POST /api/training/runs ")][0].split(" ", 2)[2])
    results[f"{t}: it starts a run of 20 samples with the smallest base, now, marked as a try"] = posted["tryPipeline"] and posted["budget"]["samples"] == 20 and posted["student"] == "qwen2.5-coder-1.5b" and posted["when"] == "now"
    await open_page(env, theme, envs="ready")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Try the pipeline').click()")
    await page.until("!!document.querySelector('[aria-label=Teacher]')", "the teacher step")
    results[f"{t}: with no default teacher it asks for one first, at the teacher step"] = await page.js("document.querySelector('.tr-steps li.on').textContent.includes('Teacher and budget')")


async def run_pages(env, results, theme):
    page = env.page
    t = f"{theme} run"

    async def open_run(r, **extra):
        await open_page(env, theme, runs=[r])
        S["extra"] = {r["id"]: extra}
        await page.js(f"document.querySelector('[data-id={r['id']}] button').click()")
        await page.until("!!document.querySelector('[data-testid=run-page]')", "the run page")
        await asyncio.sleep(0.3)

    await open_run(LIVE, topRejections=[], topDropped=[{"reason": "duplicate", "count": 3}, {"reason": "not-json", "count": 2}])
    results[f"{t}: a generating run shows live counts, the spend against its cap, and Pause"] = await page.js("(() => { const c = document.querySelector('[data-testid=counts]').textContent; return c.includes('Generated40 of 300') && c.includes('Spent$0.42') && !!([...document.querySelectorAll('button')].find(b => b.textContent === 'Pause')) && ![...document.querySelectorAll('button')].find(b => b.textContent === 'Resume'); })()")
    results[f"{t}: the dropped answers are counted with their reasons"] = await page.js("document.querySelector('[data-testid=reasons]').textContent.includes('3 duplicate') && document.querySelector('[data-testid=reasons]').textContent.includes('2 not-json')")
    before = len(calls())
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Pause').click()")
    await asyncio.sleep(0.5)
    results[f"{t}: Pause posts once and the run shows paused by you with Resume"] = any(c.startswith("POST /api/training/runs/r-20261129-140000-bbbb/pause") for c in calls()[before:]) and await page.js("document.querySelector('[data-testid=pause]').textContent.includes('paused by you') && !!([...document.querySelectorAll('button')].find(b => b.textContent === 'Resume'))")
    await page.shot(f"run-generating-{theme}")

    await open_run(TRAINING, train={"step": 40, "total": 120, "loss": 0.514, "checkpoint": "/x/checkpoint-40"}, loss=LOSS,
                   topRejections=[{"reason": "error[E0425]: cannot find value", "count": 31}, {"reason": "needs a dependency: serde", "count": 22}, {"reason": "test failed: tests::edge", "count": 12}])
    results[f"{t}: a training run shows its steps, the loss curve as SVG with a point per step, and the top rejection reasons"] = await page.js("(() => { const svg = document.querySelector('svg.tr-curve'); return !!svg && svg.dataset.points === '40' && svg.querySelectorAll('path.tr-line').length === 1 && document.querySelector('progress').value === 40 && document.body.textContent.includes('Step 40 of 120') && document.querySelector('[data-testid=reasons]').textContent.includes('31 error[E0425]') && document.querySelector('[data-testid=reasons]').textContent.includes('22 needs a dependency: serde'); })()")
    results[f"{t}: the curve has a label for a screen reader"] = await page.js("document.querySelector('svg.tr-curve').getAttribute('aria-label').startsWith('Training loss')")
    await page.shot(f"run-training-{theme}")

    await open_run(PAUSED_BUDGET)
    results[f"{t}: a run at its cap says why, offers Resume and no Pause"] = await page.js("document.querySelector('[data-testid=pause]').textContent.includes('would be crossed') && !!([...document.querySelectorAll('button')].find(b => b.textContent === 'Resume')) && ![...document.querySelectorAll('button')].find(b => b.textContent === 'Pause')")
    before = len(calls())
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Resume').click()")
    await asyncio.sleep(0.5)
    results[f"{t}: Resume posts once"] = [c for c in calls()[before:] if "/resume" in c] == ["POST /api/training/runs/r-20261129-120000-dddd/resume {}"]

    await open_run(WAITING)
    results[f"{t}: a run waiting for the night has Pause but no Resume: it goes on by itself"] = await page.js("document.querySelector('[data-testid=pause]').textContent.includes('night window') && !!([...document.querySelectorAll('button')].find(b => b.textContent === 'Pause')) && ![...document.querySelectorAll('button')].find(b => b.textContent === 'Resume')")

    await open_run(FAILED)
    results[f"{t}: a failed run shows its error and can be resumed or removed"] = await page.js("document.querySelector('[data-testid=run-error]').textContent.includes('only 7 samples') && !!([...document.querySelectorAll('button')].find(b => b.textContent === 'Resume')) && !!([...document.querySelectorAll('button')].find(b => b.textContent === 'Remove'))")

    await open_run(DONE, eval=EVAL, train={"step": 120, "total": 120, "loss": 0.31, "checkpoint": None}, loss=LOSS)
    results[f"{t}: a finished run shows the before and after table per concept and for the general tasks"] = await page.js("(() => { const t = document.querySelector('[data-testid=before-after]').textContent; return t.includes('lifetimes') && t.includes('channels') && t.includes('25.0 %') && t.includes('50.0 % (+25.0 points)') && t.includes('General tasks') && t.includes('75.0 %'); })()")
    results[f"{t}: the offer is said with its numbers and its rule"] = await page.js("(() => { const o = document.querySelector('[data-testid=offer]').textContent; return o.includes('Offered.') && o.includes('at least 20 held-out tasks') && o.includes('5 points better'); })()")
    results[f"{t}: the files are listed and the model's file is named"] = await page.js("document.querySelector('[data-testid=files]').textContent.includes('samples.jsonl') && document.querySelector('[data-testid=model-files]').textContent.endsWith('rust-coder-v5.gguf')")
    await page.shot(f"run-done-{theme}")
    results[f"{t}: Use this model offers the fast model and the owner's subagent profiles, not the built-in one"] = ",".join(await lib.dd_values(page, "button[aria-label=Job]")) == "fast,subagent:rustacean"
    before = len(calls())
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Use this model').click()")
    await page.until("!!document.querySelector('[role=status]') && document.body.textContent.includes('is now used for the fast model')", "the result")
    results[f"{t}: Use this model posts the job the owner chose, once"] = [c for c in calls()[before:] if "/use" in c] == ['POST /api/training/runs/r-20261129-100000-ffff/use {"job": "fast"}']
    # Cancel and Remove ask first.
    await open_run(LIVE)
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Cancel').click()")
    await page.until("!!document.querySelector('[role=alertdialog]')", "the confirm")
    before = len(calls())
    await page.js("[...document.querySelectorAll('[role=alertdialog] button')].find(b => b.textContent === 'Cancel').click()")
    await asyncio.sleep(0.3)
    results[f"{t}: Cancel asks first, and No sends nothing"] = calls()[before:] == [] and await page.js("!document.querySelector('[role=alertdialog]')")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Cancel').click()")
    await page.until("!!document.querySelector('[role=alertdialog]')", "the confirm")
    await page.js("[...document.querySelectorAll('[role=alertdialog] button')].find(b => b.textContent === 'Cancel the run').click()")
    await asyncio.sleep(0.5)
    results[f"{t}: confirmed, it cancels once"] = [c.split(" ")[:2] for c in calls()[before:] if "/cancel" in c] == [["POST", "/api/training/runs/r-20261129-140000-bbbb/cancel"]]


async def sources_pages(env, results, theme):
    async def open_run(r, **extra):
        await open_page(env, theme, runs=[r])
        S["extra"] = {r["id"]: extra}
        await env.page.js(f"document.querySelector('[data-id={r['id']}] button').click()")
        await env.page.until("!!document.querySelector('[data-testid=run-page]')", "the run page")
        await asyncio.sleep(0.3)

    await tsw.new_run(env, results, theme, open_page, pick, lambda: S["started"])
    await tsw.settings_card(env, results, theme, open_page)
    await tsw.run_block(env, results, theme, open_run, DONE)


async def narrow(env, results, theme):
    page = env.page
    t = f"{theme} 700x500"
    await open_page(env, theme, 700, 500, runs=[TRAINING, DONE])
    await page.until("document.querySelectorAll('.tr-runs li').length === 2", "the runs")
    results[f"{t}: no horizontal scroll on the list"] = await page.js("document.documentElement.scrollWidth <= window.innerWidth + 1 && document.querySelector('.ui-section-scroll').scrollWidth <= document.querySelector('.ui-section-scroll').clientWidth + 1")
    await page.js("document.querySelector('[data-id$=ffff] button').click()")
    await page.until("!!document.querySelector('[data-testid=run-page]')", "the run")
    S["extra"] = {DONE["id"]: {"eval": EVAL, "loss": LOSS, "train": {"step": 40, "total": 120, "loss": 0.5, "checkpoint": None}}}
    await asyncio.sleep(2.5)
    results[f"{t}: no horizontal scroll on a run's page with the table and the curve"] = await page.js("document.querySelector('.ui-section-scroll').scrollWidth <= document.querySelector('.ui-section-scroll').clientWidth + 1")
    await page.shot(f"run-narrow-{theme}")
    await env.size(1200, 820)


async def main():
    results = {}
    async with Env("kagent-training", tempfile.gettempdir() + "/kagent-v003-training-web-shots") as env:
        for theme in ("dark", "light"):
            await machine(env, results, theme)
            await runs_list(env, results, theme)
            await new_run(env, results, theme)
            await try_pipeline(env, results, theme)
            await run_pages(env, results, theme)
            await sources_pages(env, results, theme)
            await narrow(env, results, theme)
        errors = [str(e) for e in env.page.errors if "favicon" not in str(e)]
        asked = [e for e in errors if tsw.refused_on_purpose(e)]
        # Exactly the two refusals the sources checks ask for in each theme (a protected folder, a .csv dataset), and nothing else.
        results["no page errors"] = len(errors) == len(asked) == 2 * 2
    return report(results)


sys.exit(asyncio.run(main()))
