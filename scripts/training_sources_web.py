"""The sources of a training run in the web page (docs/specs/training.md section 18.7), a part of test-training-web.py.

The mock answers the preview of a folder of the owner's code and the datasets on disk; nothing is read from this machine. Checks: the code folder with
its check, its refusal and its counts; the datasets with their licences; the confirmation for a teacher that is not on this machine (hosted, or on the network), tied to that teacher; the summary's "The teacher would
see"; Start's config; the Settings card of the sources; a run's Sources block."""
import asyncio, json
import picker_web_lib as lib
from picker_web_lib import calls

APP = "/home/me/src/app"
DATASETS = [
    {"id": "ds-0a1b2c3d", "name": "tasks.jsonl", "path": "/home/me/data/tasks.jsonl", "files": [{"rel": "tasks.jsonl", "sha256": "ab" * 32}], "rows": 480, "sha256": "ab" * 32, "licence": "MIT", "licenceFrom": "file:LICENSE", "origin": "disk", "addedAt": "2026-12-19T10:00:00Z"},
    {"id": "ds-99887766", "name": "scraped", "path": "/home/me/data/scraped", "files": [{"rel": "a.jsonl", "sha256": "cd" * 32}], "rows": 1200, "sha256": "cd" * 32, "licence": None, "licenceFrom": None, "origin": "disk", "addedAt": "2026-12-19T11:00:00Z"},
]
LICENCES = [{"id": "MIT", "name": "MIT License"}, {"id": "Apache-2.0", "name": "Apache License 2.0"}, {"id": "CC0-1.0", "name": "Creative Commons Zero v1.0 Universal"}]
S = {"datasets": []}


def bad(message):
    return 400, {"error": {"code": "invalid_input", "message": message}}


def refused_on_purpose(error):
    """The browser logs every 400 it is answered; the two this module asks for in each theme (a protected folder, a .csv dataset) are not page
    errors. The suite counts them: exactly two per theme."""
    return "status of 400 (Bad Request)" in error and error.rstrip().endswith(("/api/training/code/preview", "/api/training/datasets"))


def reset():
    S["datasets"] = [dict(d) for d in DATASETS]


def route(method, path, body):
    if path == "/api/training/code/preview" and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body, sort_keys=True)}")
        folder = body.get("folder", "")
        if folder == APP:
            return 200, {"folder": APP, "tracked": 12, "usable": 10, "files": [f"src/m{i}.rs" for i in range(10)], "leftOut": {"name": 1, "ignored": 0, "link": 0, "unreadable": 0, "size": 1, "binary": 0, "secret": 1}}
        return bad(f"the folder {folder} is a protected place (KAgent's own data, credentials, keys): it is never a source")
    if path == "/api/training/datasets" and method == "GET":
        return 200, {"datasets": S["datasets"], "licences": LICENCES}
    if path == "/api/training/datasets" and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body, sort_keys=True)}")
        p = body.get("path", "")
        if not p.endswith((".jsonl", ".json")):
            return bad(f"only .jsonl and .json files are read (one JSON object per line, or an array of objects); {p.rsplit('/', 1)[-1]} is not one")
        d = {"id": "ds-12345678", "name": p.rsplit("/", 1)[-1], "path": p, "files": [{"rel": p.rsplit("/", 1)[-1], "sha256": "ef" * 32}], "rows": 30, "sha256": "ef" * 32, "licence": body.get("licence"), "licenceFrom": "owner" if body.get("licence") else None, "origin": "disk", "addedAt": "2026-12-20T09:00:00Z"}
        S["datasets"].append(d)
        return 201, {"dataset": d}
    return None


def set_input(label, value):
    return f"(() => {{ const i = document.querySelector('[aria-label=\"{label}\"]'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, {json.dumps(value)}); i.dispatchEvent(new Event('input', {{bubbles: true}})); }})()"


def button(text):
    """The button with this text, inside the steps of a new run when they are open (the settings page has its own Back)."""
    return f"[...(document.querySelector('[data-testid=new-run]') || document).querySelectorAll('button')].find(b => b.textContent === {json.dumps(text)})"


async def new_run(env, results, theme, open_page, pick, started):
    page = env.page
    t = f"{theme} sources"
    await open_page(env, theme, envs="ready")
    reset()
    await page.js(f"{button('New run')}.click()")
    await page.until("!!document.querySelector('[data-testid=code-source]') && !!document.querySelector('[data-testid=datasets]')", "the sources")
    results[f"{t}: the first step has a code folder field and Check folder waits for a path"] = await page.js(f"!!document.querySelector('[aria-label=\"Code folder\"]') && {button('Check folder')}.disabled")
    await page.js(set_input("Code folder", "/home/me/.ssh"))
    before = len(calls())
    await page.js(f"{button('Check folder')}.click()")
    await page.until("!!document.querySelector('[data-testid=code-error]')", "the refusal")
    results[f"{t}: a protected folder is refused with the daemon's sentence and nothing is added"] = await page.js("document.querySelector('[data-testid=code-error]').textContent.includes('is a protected place') && !document.querySelector('[data-testid=code-folders]')")
    await page.js(set_input("Code folder", APP))
    await page.js(f"{button('Check folder')}.click()")
    await page.until("!!document.querySelector('[data-testid=code-preview]')", "the preview")
    results[f"{t}: Check folder shows how many files can be used and what was left out, by reason"] = await page.js("document.querySelector('[data-testid=code-preview]').textContent.includes('10 of 12 tracked .rs files can be used; left out: 1 name, 1 size, 1 secret.')")
    results[f"{t}: each check posts the folder once, and nothing else"] = [c for c in calls()[before:]] == [f'POST /api/training/code/preview {{"folder": "/home/me/.ssh"}}', f'POST /api/training/code/preview {{"folder": "{APP}"}}']
    await page.js(f"{button('Add folder')}.click()")
    await page.until("!!document.querySelector('[data-testid=code-folders]')", "the folder list")
    results[f"{t}: the folder is added and the share starts at 20 %"] = await page.js(f"document.querySelector('[data-testid=code-folders]').textContent.includes('{APP}') && document.querySelector('[aria-label=\"Share of the prompts\"]').value === '20'")
    results[f"{t}: no teacher chosen yet: no confirmation is asked on this step"] = await page.js("!document.querySelector('[data-testid=code-confirm]')")
    results[f"{t}: a dataset with a licence shows it, one without says unknown licence in the warning style"] = await page.js("(() => { const r = id => document.querySelector(`[data-testid=datasets] [data-id=${id}]`); return r('ds-0a1b2c3d').textContent.includes('MIT') && r('ds-99887766').querySelector('.ui-warn').textContent.includes('unknown licence'); })()")
    await page.js("document.querySelector('[aria-label=\"Use tasks.jsonl\"]').click()")
    await page.until("!!document.querySelector('[aria-label=\"Rows of tasks.jsonl\"]')", "the rows field")
    results[f"{t}: a dataset in use has its number of rows, 1000 at first"] = await page.js("document.querySelector('[aria-label=\"Rows of tasks.jsonl\"]').value === '1000'")
    await page.js(set_input("Dataset path", "/home/me/data/t.csv"))
    await page.js(f"{button('Add dataset')}.click()")
    await page.until("!!document.querySelector('[data-testid=dataset-error]')", "the dataset refusal")
    results[f"{t}: a file that is not .jsonl or .json is refused in the daemon's words"] = await page.js("document.querySelector('[data-testid=dataset-error]').textContent.includes('only .jsonl and .json files are read')")
    await page.js(set_input("Dataset path", "/home/me/data/mine.jsonl"))
    await lib.dd_set(page, "button[aria-label=Licence]", "CC0-1.0")
    before = len(calls())
    await page.js(f"{button('Add dataset')}.click()")
    await page.until("!!document.querySelector('[data-testid=datasets] [data-id=ds-12345678]')", "the new dataset")
    results[f"{t}: Add dataset posts the path and the licence the owner chose, and lists it"] = calls()[before:] == ['POST /api/training/datasets {"licence": "CC0-1.0", "path": "/home/me/data/mine.jsonl"}'] and await page.js("document.querySelector('[data-testid=datasets] [data-id=ds-12345678]').textContent.includes('CC0-1.0')")
    await page.shot(f"sources-{theme}")
    await page.js(f"{button('Next')}.click()")
    await pick(page, "anthropic::claude-opus-4-6")
    await page.until("!!document.querySelector('[data-testid=code-confirm]')", "the confirmation")
    results[f"{t}: a hosted teacher asks to confirm each folder, naming the teacher and that it leaves this machine"] = await page.js(f"(() => {{ const c = document.querySelector('[data-testid=code-confirm]'); return c.textContent.includes('Send excerpts of {APP} to claude-opus-4-6 (it leaves this machine)') && !c.querySelector('input').checked; }})()")
    await page.js(set_input("Dollar cap", "5"))
    for _ in range(3):
        await page.js(f"{button('Next')}.click()")
        await asyncio.sleep(0.2)
    await page.until("!!document.querySelector('[data-testid=estimate]') && document.querySelector('[data-testid=estimate]').textContent.includes('about')", "the summary")
    results[f"{t}: unconfirmed, the summary says what is missing and Start is off"] = await page.js(f"[...document.querySelectorAll('[data-testid=problem]')].some(p => p.textContent.includes('confirm each folder of your code')) && {button('Start')}.disabled")
    results[f"{t}: the summary says what a hosted teacher would see, and the dataset with its licence"] = await page.js(f"document.querySelector('[data-testid=leaves]').textContent === 'The teacher would see: {APP} (it is not on this machine)' && document.querySelector('[data-testid=summary-datasets]').textContent.includes('tasks.jsonl, 1000 rows, MIT')")
    await page.shot(f"sources-summary-{theme}")
    for _ in range(6):
        if await page.js("!!document.querySelector('[data-testid=code-confirm] input')"):
            break
        await page.js(f"{button('Back')}.click()")
        await asyncio.sleep(0.3)
    await page.until("!!document.querySelector('[data-testid=code-confirm] input')", "the teacher step")
    await page.js("document.querySelector('[data-testid=code-confirm] input').click()")
    await pick(page, "lanbox::qwen3:32b")
    await page.until("!!document.querySelector('[data-testid=code-confirm]') && document.querySelector('[data-testid=code-confirm]').textContent.includes('another machine')", "the network teacher's confirmation")
    results[f"{t}: a teacher on the network is not this machine: the confirmation names it as another machine, and the tick for the first teacher is gone"] = await page.js(f"(() => {{ const c = document.querySelector('[data-testid=code-confirm]'); return c.textContent.includes('Send excerpts of {APP} to qwen3:32b, another machine on your network (it leaves this machine)') && !c.querySelector('input').checked; }})()")
    await pick(page, "anthropic::claude-opus-4-6")
    await page.until("!!document.querySelector('[data-testid=code-confirm]') && document.querySelector('[data-testid=code-confirm]').textContent.includes('claude-opus-4-6')", "the hosted teacher's confirmation")
    results[f"{t}: back to the first teacher, the folder must be confirmed again"] = await page.js("!document.querySelector('[data-testid=code-confirm] input').checked")
    await page.js("document.querySelector('[data-testid=code-confirm] input').click()")
    for _ in range(3):
        await page.js(f"{button('Next')}.click()")
        await asyncio.sleep(0.2)
    await page.until(f"!!document.querySelector('[data-testid=summary]') && !{button('Start')}.disabled", "Start on")
    results[f"{t}: confirmed, Start is on"] = True
    before = len(calls())
    await page.js(f"{button('Start')}.click()")
    await page.until("!!document.querySelector('[data-testid=run-page]')", "the run page")
    body = started()[-1] if started() else {}
    results[f"{t}: Start posts the sources, the confirmed folder, the share and the dataset with its rows"] = body.get("sources") == ["taxonomy", "code", "dataset"] and body.get("code") == [{"folder": APP, "sendToTeacher": "anthropic::claude-opus-4-6"}] and body.get("codeShare") == 20 and body.get("datasets") == [{"id": "ds-0a1b2c3d", "max": 1000}]
    # A local teacher: nothing to confirm, nothing leaves.
    await open_page(env, theme, envs="ready", default_teacher="ollama::qwen3:8b")
    reset()
    await page.js(f"{button('New run')}.click()")
    await page.until("!!document.querySelector('[aria-label=\"Code folder\"]')", "the sources")
    await page.js(set_input("Code folder", APP))
    await page.js(f"{button('Check folder')}.click()")
    await page.until("!!document.querySelector('[data-testid=code-preview]')", "the preview")
    await page.js(f"{button('Add folder')}.click()")
    for _ in range(4):
        await page.js(f"{button('Next')}.click()")
        await asyncio.sleep(0.2)
    await page.until("!!document.querySelector('[data-testid=leaves]')", "the summary")
    results[f"{t}: with a local teacher nothing is asked and the summary says nothing leaves this machine"] = await page.js("!document.querySelector('[data-testid=code-confirm]') && document.querySelector('[data-testid=leaves]').textContent === 'Nothing leaves this machine'")


async def settings_card(env, results, theme, open_page):
    page = env.page
    t = f"{theme} sources settings"
    await open_page(env, theme)
    await page.until("!!document.querySelector('[aria-label=\"Largest file of your code\"]')", "the Sources card")
    results[f"{t}: the card shows the largest file, 64 KB, and datasets without a licence off"] = await page.js("document.querySelector('[aria-label=\"Largest file of your code\"]').value === '64' && ![...document.querySelectorAll('.ui-toggle')].find(l => l.textContent.includes('without a known licence')).querySelector('input').checked")
    await page.js(set_input("Largest file of your code", "128"))
    await page.until(f"!{button('Save size')}.disabled", "Save size on")
    before = len(calls())
    await page.js(f"{button('Save size')}.click()")
    await asyncio.sleep(0.5)
    results[f"{t}: Save size puts only the size, in the training section"] = calls()[before:] == ['PUT /api/settings {"training": {"maxFileKb": 128}}']
    before = len(calls())
    await page.js("[...document.querySelectorAll('.ui-toggle')].find(l => l.textContent.includes('without a known licence')).querySelector('input').click()")
    await asyncio.sleep(0.5)
    results[f"{t}: the switch puts only allowUnknownLicence"] = calls()[before:] == ['PUT /api/settings {"training": {"allowUnknownLicence": true}}']


RUN_SOURCES = {"code": [{"folder": APP, "tracked": 12, "files": 10, "leftOut": {"name": 1, "ignored": 0, "link": 0, "unreadable": 0, "size": 1, "binary": 0, "secret": 1}, "sentTo": "Anthropic / claude-opus-4-6"}],
               "datasets": [{"id": "ds-99887766", "name": "scraped", "path": "/home/me/data/scraped", "sha256": "cd" * 32, "rows": 1200, "licence": None, "licenceFrom": None}]}


async def run_block(env, results, theme, open_run, run):
    page = env.page
    t = f"{theme} run sources"
    await open_run(run, sources=RUN_SOURCES)
    await page.until("!!document.querySelector('[data-testid=run-sources]')", "the Sources block")
    results[f"{t}: a run's Sources block says per folder what was used, what was left out and where it went"] = await page.js(f"document.querySelector('[data-testid=run-sources]').textContent.includes('{APP}') && document.querySelector('[data-testid=run-sources]').textContent.includes('10 of 12 .rs files used; left out: 1 name, 1 size, 1 secret; excerpts sent to Anthropic / claude-opus-4-6')")
    results[f"{t}: a dataset of the run without a licence is marked in the warning style"] = await page.js("[...document.querySelectorAll('[data-testid=run-sources] li')].find(l => l.textContent.includes('scraped')).querySelector('.ui-warn').textContent === 'unknown licence'")
    await open_run(run)
    results[f"{t}: a run without sources has no Sources block"] = await page.js("!document.querySelector('[data-testid=run-sources]')")
