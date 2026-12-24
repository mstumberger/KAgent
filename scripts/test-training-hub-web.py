#!/usr/bin/env python3
"""Settings -> Training -> "Datasets from Hugging Face" (docs/specs/datasets.md section 12), in headless Chrome against a mocked API.

The routes are answered by training_hub_web_lib.py alone (picker_web_lib's `ROUTES` hook): the page never meets a Hub, a viewer or a dataset, and no
fixture is recorded (every one is "from documentation, not recorded"; the daemon's own routes are tested in Rust against a fake Hub). Checks: only the
field and the button before the press and no request; the preview (licence or "no licence", splits with rows and sizes, files with sizes, the first
file preselected, what is not offered and why, the first rows as text, the README as text); the licence tick before Download and the five keys of its
body; the source, the columns; a download that goes to Ready on the 2 s poll and the poll stopping; Cancel, Resume, Prepare and Remove (asks first, then
"left in place"); the gated sentence and no Download; the rate-limit sentence with its wait; a refusal said as it comes; hostile text from the Hub
(markup, a bidirectional control as an escape, a very long name) drawn as inert text; no horizontal scroll at 1200, 900 and 420 px. Dark and light.
Run from the repo root with KAGENT_DIST set to a build of web/ and the two port variables."""
import asyncio, json, os, shutil, sys, tempfile, time
import picker_web_lib as lib
import training_hub_web_lib as hub
from picker_web_lib import Env, calls, report
from library_web_lib import got

HASH = "&view=settings&section=training"
SHOTS = tempfile.gettempdir() + "/kagent-training-hub-shots"
CARD = "[...document.querySelectorAll('section.ui-card')].find(s => s.querySelector('h3')?.textContent === 'Datasets from Hugging Face')"
FIELD = "[aria-label=\"Dataset on Hugging Face\"]"
SET = "Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set"
DEAD = "<img src=x onerror=alert(1)>"


# The page's requests that are out and not answered yet. The browser holds a second read of the same list back behind the first, so under load
# a read the page issued before the item turned Ready can reach the mock after it: "no more requests" counts only from the moment none is out.
INFLIGHT = "(() => { window.__out = 0; const f = window.fetch; window.fetch = (...a) => { window.__out++; return f.apply(window, a).finally(() => { window.__out--; }); }; })();"


def hubcalls(prefix="POST /api/training/hub"):
    return [c for c in calls() if c.startswith(prefix)]


async def mock_until(cond, what, seconds=15):
    """Wait for a fact of the mock (a request it has received), as `page.until` waits for the page."""
    end = time.time() + seconds
    while not cond():
        if time.time() > end:
            raise RuntimeError(f"timeout: {what}")
        await asyncio.sleep(0.1)


async def open_page(env, theme, w=1200, h=820, items=None, progress=False):
    hub.reset(items)
    hub.S["progress"] = progress
    lib.STUB["settings"]["training"] = hub.overview()["settings"]
    await env.size(w, h)
    await env.open(theme, hash=HASH, init=INFLIGHT)
    await env.page.until(f"!!{CARD} && !!{CARD}.querySelector('{FIELD}')", "the Datasets from Hugging Face card")
    # The free space and the limits (the checks of the total, the 2 GB warning) come with the first read of the list: wait for its answer.
    await mock_until(lambda: hub.S["list_reads"] >= 1, "the first read of the list")
    await env.page.until("window.__out === 0", "the first read of the list answered")


async def look(page, repo):
    await page.js(f"(() => {{ const i = {CARD}.querySelector('{FIELD}'); {SET}.call(i, {json.dumps(repo)}); i.dispatchEvent(new Event('input', {{bubbles: true}})); }})()")
    await page.js(f"[...{CARD}.querySelectorAll('button')].find(b => b.textContent === 'Look at it').click()")


async def previewed(page, repo):
    await look(page, repo)
    await page.until(f"!!{CARD}.querySelector('[data-testid=hub-preview]')", f"the preview of {repo}")


def text(sel):
    return f"({CARD}.querySelector({json.dumps(sel)})?.textContent ?? '')"


async def fill(page, label, value):
    await page.js(f"(() => {{ const i = {CARD}.querySelector('[aria-label={json.dumps(label)}]'); {SET}.call(i, {json.dumps(value)}); i.dispatchEvent(new Event('input', {{bubbles: true}})); }})()")


def button(label):
    return f"[...{CARD}.querySelectorAll('button')].find(b => b.textContent === {json.dumps(label)})"


async def tick(page):
    await page.js(f"{CARD}.querySelector('[data-testid=hub-licence-tick] input').click()")


async def main():
    results = {}
    async with Env("kagent-traininghub", SHOTS) as env:
        page = env.page
        for theme in ("dark", "light"):
            t = f"{theme} 1200x820"

            # ---- before any press
            await open_page(env, theme)
            results[f"{t}: before the press only the field and Look at it, and no request to the Hub routes"] = await page.js(f"(() => {{ const c = {CARD}; return !!c.querySelector('{FIELD}') && c.querySelector('{FIELD}').placeholder === 'author/name' && !!c.querySelector('[data-testid=hub-items]') && !c.querySelector('[data-testid=hub-preview]') && ![...c.querySelectorAll('button')].some(b => b.textContent === 'Download'); }})()") and not hubcalls("POST /api/training/hub") and not hubcalls("DELETE")
            results[f"{t}: Look at it waits for text"] = await page.js(f"{button('Look at it')}.disabled")
            await page.shot(f"empty-{theme}")

            # ---- a dataset with a licence
            await previewed(page, "acme/rust-tasks")
            results[f"{t}: the preview asks the daemon once with the id, and nothing is downloaded"] = hubcalls() == ['POST /api/training/hub/preview {"repo": "acme/rust-tasks"}']
            results[f"{t}: the licence is the card's, and the sentence says KAgent checks none"] = await page.js(f"(() => {{ const l = {text('[data-testid=hub-licence]')}; return l.includes('Licence: mit') && l.includes('KAgent does not check a licence') && !l.includes('names no licence'); }})()")
            results[f"{t}: the dataset address is text, with a link only to the Hub's page for the id"] = await page.js(f"(() => {{ const a = {CARD}.querySelector('[data-testid=hub-url] a'); return !!a && a.href === 'https://huggingface.co/datasets/acme/rust-tasks' && a.rel.includes('noreferrer') && a.target === '_blank' && {CARD}.querySelectorAll('a').length === 1; }})()")
            results[f"{t}: the splits show rows and size, and the facts name the commit"] = await page.js(f"(() => {{ const s = {text('[data-testid=hub-splits]')}; const f = {text('[data-testid=hub-facts]')}; return s.includes('5,400') && s.includes('12.0 MB') && !s.includes('at least') && f.includes('a1b2c3d4a1b2') && f.includes('Rust tasks'); }})()")
            results[f"{t}: the files show sizes and only the first is chosen"] = await page.js(f"(() => {{ const f = [...{CARD}.querySelectorAll('[data-testid=hub-files] li')]; return f.length === 3 && f[0].textContent.includes('12.0 MB') && f[1].textContent.includes('3.0 GB') && f.map(x => x.querySelector('input').checked).join() === 'true,false,false'; }})()")
            results[f"{t}: what is not offered is counted, with its reasons: a program, a pickle"] = await page.js(f"(() => {{ const n = {text('[data-testid=hub-not-offered]')}; return n.includes('Not offered (3)') && n.includes('loader.py') && n.includes('never runs anything') && n.includes('never unpickles') && !{CARD}.querySelector('[data-path=\"loader.py\"]'); }})()")
            results[f"{t}: the first rows are text, a cut cell says so, an escape stays an escape"] = await page.js(f"(() => {{ const r = {text('[data-testid=hub-rows]')}; return r.includes('fn add(a: i32') && r.includes('[cut]') && r.includes('\\\\u{{202e}}') && r.includes('\\\\u{{0007}}') && r.includes('<script>alert(1)</script>'); }})()")
            results[f"{t}: hostile cells and the README make no element"] = await page.js(f"(() => {{ const c = {CARD}; return c.textContent.includes({json.dumps(DEAD)}) && !c.querySelector('img, script, b, i, iframe') && c.querySelector('[data-testid=hub-readme] pre').textContent.includes('<b>not bold</b>'); }})()")
            results[f"{t}: the README is collapsed"] = await page.js(f"!{CARD}.querySelector('[data-testid=hub-readme]').open")
            results[f"{t}: the total and the free space are said, and no 2 GB warning for 12 MB"] = await page.js(f"(() => {{ const x = {text('[data-testid=hub-total]')}; return x.includes('1 file') && x.includes('12.0 MB') && x.includes('40.0 GB') && x.includes('/home/me/models') && !{CARD}.querySelector('[data-testid=hub-warn]'); }})()")
            results[f"{t}: the mapping is the guess, as selects of the viewer's columns"] = await page.js(f"(() => {{ const m = {text('[data-testid=hub-mapping]')}; return m.includes('Instruction column') && m.includes('KAgent trains Rust tasks: rows need an instruction and a Rust solution; others are dropped.'); }})()")
            await page.shot(f"preview-{theme}")

            # ---- the licence tick
            results[f"{t}: Download waits for the owner's own tick"] = await page.js(f"{button('Download')}.disabled && {CARD}.querySelector('[data-testid=hub-licence-tick] input').checked === false")
            await tick(page)
            results[f"{t}: after the tick Download is on, and nothing was sent"] = await page.js(f"!{button('Download')}.disabled") and len(hubcalls()) == 1
            # the 3 GB file: the warning, then back
            await page.js(f"{CARD}.querySelectorAll('[data-testid=hub-files] input')[1].click()")
            await page.until(f"!!{CARD}.querySelector('[data-testid=hub-warn]')", "the warning")
            results[f"{t}: above 2 GB the card says a run takes 20 000 rows"] = await page.js(f"{text('[data-testid=hub-warn]')}.includes('20 000 rows') && {text('[data-testid=hub-total]')}.includes('3.0 GB') && {text('[data-testid=hub-total]')}.includes('2 files')")
            await page.js(f"{CARD}.querySelectorAll('[data-testid=hub-files] input')[1].click()")
            # the columns: tests none, explanation chosen
            await lib.dd_set(page, "[aria-label=\"Tests column\"]", "")
            await lib.dd_set(page, "[aria-label=\"Explanation column\"]", "explanation")
            await page.js(f"{button('Download')}.click()")
            await page.until(f"!!{CARD}.querySelector('[data-testid=hub-items] [data-key]')", "the item")
            body = {"previewId": "0123456789abcdef", "source": "repo", "files": ["data/train-00000.parquet"], "mapping": {"instruction": "instruction", "solution": "solution", "explanation": "explanation"}, "licenceRead": True}
            results[f"{t}: the body is exactly the five keys, with the files and the columns chosen"] = hubcalls()[-1] == "POST /api/training/hub/datasets " + json.dumps(body, sort_keys=True)
            results[f"{t}: the item shows its repo, commit, source, state and a bar per file"] = await page.js(f"(() => {{ const i = {CARD}.querySelector('[data-testid=hub-items] [data-key]'); return i.textContent.includes('acme/rust-tasks') && i.textContent.includes('a1b2c3d4a1b2') && i.textContent.includes('repository files') && i.textContent.includes('Downloading') && i.querySelectorAll('[role=progressbar]').length === 2 && i.textContent.includes('README.md'); }})()")
            await page.shot(f"downloading-{theme}")

            # ---- the poll: to Ready, then it stops
            hub.S["progress"] = True
            await page.until(f"{text('[data-testid=hub-items] [data-key]')}.includes('Ready')", "the item ready", 20)
            results[f"{t}: on the 2 s poll the item turns Ready with its rows, dropped, licence badge and note"] = await page.js(f"(() => {{ const i = {text('[data-testid=hub-items] [data-key]')}; return i.includes('1234 rows, 5 dropped') && i.includes('MIT') && i.includes('prepared the first 1234 rows (cut at the row budget)'); }})()")
            await page.shot(f"ready-{theme}")
            await page.until("window.__out === 0", "the reads that were already out answered")
            n = len(hubcalls("GET /api/training/hub/datasets"))
            await asyncio.sleep(5.2)  # "nothing happens": two polls of 2 s would fall in it
            results[f"{t}: once nothing is active the page asks no more (5 s)"] = len(hubcalls("GET /api/training/hub/datasets")) == n

            # ---- remove: asks first, names the folder, then says what was left in place
            await page.js(f"{button('Remove')}.click()")
            await page.until("!!document.querySelector('.ui-confirm')", "the confirmation")
            results[f"{t}: Remove asks first, names the folder, and sends nothing yet"] = await page.js("document.querySelector('.ui-confirm').textContent.includes('/home/me/models/kagent/datasets/acme/rust-tasks')") and not hubcalls("DELETE")
            await page.js("[...document.querySelectorAll('.ui-confirm button')].find(b => b.textContent === 'Cancel').click()")
            await page.until("!document.querySelector('.ui-confirm')", "the confirmation closed")
            results[f"{t}: Cancel in the confirmation sends nothing"] = not hubcalls("DELETE") and await page.js("!document.querySelector('.ui-confirm')")
            await page.js(f"{button('Remove')}.click()")
            await page.until("!!document.querySelector('.ui-confirm')", "the confirmation again")
            await page.js("document.querySelector('.ui-confirm button.danger').click()")
            await page.until(f"!!{CARD}.querySelector('[data-testid=hub-left]') && !{CARD}.querySelector('[data-key]')", "the left in place lines, and the item gone from the refreshed list")
            results[f"{t}: after Confirm the DELETE is sent once and what was left in place is listed as text"] = len(hubcalls("DELETE")) == 1 and await page.js(f"(() => {{ const l = {CARD}.querySelector('[data-testid=hub-left]'); return l.textContent.includes('notes-of-the-owner.txt') && l.textContent.includes({json.dumps(DEAD)}) && !l.querySelector('img') && !{CARD}.querySelector('[data-key]'); }})()")

            # ---- a second download from the converted Parquet; the source radio and the body
            await previewed(page, "acme/rust-tasks")
            await page.js(f"{CARD}.querySelectorAll('input[name=hub-source]')[1].click()")
            await page.until(f"{CARD}.querySelectorAll('[data-testid=hub-files] li').length === 1", "the converted files")
            results[f"{t}: Converted Parquet lists its own file and chooses it"] = await page.js(f"(() => {{ const f = {CARD}.querySelector('[data-testid=hub-files] li'); return f.textContent.includes('default/train/0000.parquet') && f.textContent.includes('11.0 MB') && f.querySelector('input').checked; }})()")
            await tick(page)
            hub.S["progress"] = False
            await page.js(f"{button('Download')}.click()")
            await page.until(f"{CARD}.querySelectorAll('[data-key]').length === 1", "the second item")
            results[f"{t}: the body names the source and the converted file"] = hubcalls()[-1].startswith('POST /api/training/hub/datasets {"files": ["default/train/0000.parquet"]') and '"source": "parquet"' in hubcalls()[-1]

            # ---- cancel
            await page.js(f"{button('Cancel')}.click()")
            await page.until(f"{text('[data-testid=hub-items] [data-key]')}.includes('Cancelled')", "cancelled")
            results[f"{t}: Cancel posts to the item's cancel route and the item says Cancelled"] = any(c.startswith("POST /api/training/hub/datasets/hd-") and c.endswith("/cancel") for c in hubcalls())

            # ---- a refused format, said as it comes; an expired preview
            await previewed(page, "acme/refuse")
            await tick(page)
            await page.js(f"{button('Download')}.click()")
            await page.until(f"!!{CARD}.querySelector('[data-testid=hub-download-error]')", "the refusal")
            results[f"{t}: a refusal of the daemon is shown in its own words"] = await page.js(f"{text('[data-testid=hub-download-error]')}.includes('is not offered: a program: KAgent never runs anything from a dataset')")
            await previewed(page, "acme/rust-tasks")
            hub.S["fixtures"]["acme/rust-tasks"]["previewId"] = "ffffffffffffffff"
            await tick(page)
            await page.js(f"{button('Download')}.click()")
            await page.until(f"{text('[data-testid=hub-download-error]')}.includes('expired')", "the expired preview")
            results[f"{t}: an expired preview says to look at it again"] = await page.js(f"{text('[data-testid=hub-download-error]')}.includes('this preview has expired: look at it again')")

            # ---- the rate limit, a missing dataset, a bad id, a Hub that cannot be reached
            await look(page, "limited/one")
            await page.until(f"!!{CARD}.querySelector('[data-testid=hub-error]')", "the rate limit")
            results[f"{t}: the rate limit says its wait, and no preview stays"] = await page.js(f"{text('[data-testid=hub-error]')}.includes('try again in 120 s') && !{CARD}.querySelector('[data-testid=hub-preview]')")
            await page.shot(f"limited-{theme}")
            for repo, said in (("missing/none", "or it is private (the Hub answers the same for both)"), ("not a dataset", "is not a dataset id (author/name)"), ("down/hub", "the Hub could not be reached")):
                await look(page, repo)
                await page.until(f"(() => {{ const e = {CARD}.querySelector('[data-testid=hub-error]'); return !!e && e.textContent.includes({json.dumps(said)}); }})()", f"the sentence for {repo}")
                results[f"{t}: {repo}: the daemon's sentence"] = True

            # ---- gated: the daemon's sentence first, and no Download
            await previewed(page, "acme/gated")
            results[f"{t}: a gated dataset shows the daemon's sentence first and offers no download"] = await page.js(f"(() => {{ const c = {CARD}; const p = c.querySelector('[data-testid=hub-preview]'); return p.firstElementChild.dataset.testid === 'hub-gated' && p.firstElementChild.textContent === {json.dumps(hub.GATED_TEXT)} && p.firstElementChild.getAttribute('role') === 'alert' && !c.querySelector('[data-testid=hub-choose]') && ![...c.querySelectorAll('button')].some(b => b.textContent === 'Download') && !c.querySelector('[data-testid=hub-licence-tick]'); }})()")
            await page.shot(f"gated-{theme}")

            # ---- no licence, partial sizes, a split picker
            await previewed(page, "acme/plain")
            results[f"{t}: no licence is said in words, and a partial size says at least"] = await page.js(f"(() => {{ const l = {text('[data-testid=hub-licence]')}; const s = {text('[data-testid=hub-splits]')}; return l.includes('The card names no licence.') && l.includes('KAgent does not check a licence') && s.includes('at least 5,400') && s.includes('at least 12.0 MB'); }})()")
            results[f"{t}: without converted Parquet there is no choice of source"] = await page.js(f"!{CARD}.querySelector('input[name=hub-source]')")
            await lib.dd_set(page, "[aria-label=\"Split to look at\"]", "1")
            await page.until(f"{text('[data-testid=hub-rows]')}.includes('a test row')", "the other split")
            results[f"{t}: another split asks the daemon for its rows and shows them"] = 'POST /api/training/hub/preview/rows {"config": "default", "previewId": "1111111111111111", "split": "test"}' in calls()
            await lib.dd_set(page, "[aria-label=\"Split to look at\"]", "2")
            await page.until(f"!!{CARD}.querySelector('[data-testid=hub-first-rows]') && {text('[data-testid=hub-first-rows]')}.includes('no rows for this split')", "the viewer's own answer")
            results[f"{t}: a split the viewer has no rows for says so and shows no table"] = await page.js(f"!{CARD}.querySelector('[data-testid=hub-rows]')")

            # ---- the viewer has no answer, or is still working: columns are typed
            await previewed(page, "acme/noviewer")
            results[f"{t}: a viewer without an answer says so as text, and the columns are typed"] = await page.js(f"(() => {{ const v = {CARD}.querySelector('[data-testid=hub-viewer-state]'); return v.dataset.state === 'none' && v.textContent.includes('no preview (<b>x</b>)') && !{CARD}.querySelector('b') && {CARD}.querySelector('input[aria-label=\"Instruction column\"]').value === 'instruction' && !{CARD}.querySelector('[data-testid=hub-first-rows]'); }})()")
            await previewed(page, "acme/pending")
            results[f"{t}: a viewer still working says when to try again"] = await page.js(f"{text('[data-testid=hub-viewer-state]')}.includes('Try again in 30 s')")

            # ---- the states of an item
            paused = hub.file_state("data/a.parquet", 100 * hub.MB, 40 * hub.MB, "paused")
            items = [hub.item(key="hd-00000001", state="downloading", files=[paused]),
                     hub.item(key="hd-00000002", state="needsPrepare", error="set up the training environment first: it reads Parquet", files=[hub.file_state("data/b.parquet", 10, 10, "done")]),
                     hub.item(key="hd-00000003", state="failed", error="the file did not match the Hub's git id and was deleted " + DEAD, files=[hub.file_state("data/c.parquet", 10, 4, "failed")]),
                     hub.item(key="hd-00000004", state="ready", rows=12, dropped=0, licence=None, files=[hub.file_state("data/d.parquet", 10, 10, "done")])]
            await open_page(env, theme, items=items)
            await page.until(f"{CARD}.querySelectorAll('[data-key]').length === 4", "four items")
            k = lambda key: f"{CARD}.querySelector('[data-key={key}]')"
            results[f"{t}: a paused file shows its bar, its state and Resume, which calls the downloads route"] = await page.js(f"(() => {{ const f = {k('hd-00000001')}; return f.textContent.includes('40.0 MB of 100.0 MB, paused') && f.querySelector('[role=progressbar]').getAttribute('aria-valuenow') === '40'; }})()")
            await page.js(f"[...{k('hd-00000001')}.querySelectorAll('button')].find(b => b.textContent === 'Resume').click()")
            await got(f"POST /api/local-models/downloads/{paused['downloadId']}/resume")
            results[f"{t}: Resume posts to the existing resume route"] = True
            results[f"{t}: a needs-prepare item says why and Prepare posts its route"] = await page.js(f"{k('hd-00000002')}.textContent.includes('it reads Parquet') && {k('hd-00000002')}.textContent.includes('Needs preparing')")
            await page.js(f"[...{k('hd-00000002')}.querySelectorAll('button')].find(b => b.textContent === 'Prepare').click()")
            await got("POST /api/training/hub/datasets/hd-00000002/prepare")
            results[f"{t}: Prepare posts to the item's prepare route"] = True
            results[f"{t}: a failed item shows its error as an alert, as text only"] = await page.js(f"(() => {{ const e = {k('hd-00000003')}.querySelector('[role=alert]'); return e.textContent.includes('did not match the Hub') && e.textContent.includes({json.dumps(DEAD)}) && !{CARD}.querySelector('img') && ![...{k('hd-00000003')}.querySelectorAll('button')].some(b => b.textContent === 'Prepare'); }})()")
            results[f"{t}: a ready item says its rows and, with no licence, that it is unknown"] = await page.js(f"{k('hd-00000004')}.textContent.includes('12 rows') && {k('hd-00000004')}.textContent.includes('unknown licence') && ![...{k('hd-00000004')}.querySelectorAll('button')].some(b => b.textContent === 'Cancel')")
            await page.shot(f"items-{theme}")

            # ---- hostile text from the Hub and the layout at three widths
            for w, h in ((1200, 820), (900, 800), (420, 800)):
                await open_page(env, theme, w, h, items=[hub.item(key="hd-00000009", repo="acme/" + "r" * 150, state="failed", error="e" * 400 + DEAD, files=[hub.file_state("d/" + "f" * 200 + ".parquet", 10, 4, "failed")])])
                await previewed(page, "acme/hostile")
                await page.js(f"{CARD}.querySelector('[data-testid=hub-readme] summary').click()")
                tt = f"{theme} {w}x{h}"
                results[f"{tt}: hostile names, licence, README, files and reasons are inert text: no image, script, bold or link from them"] = await page.js(f"(() => {{ const c = {CARD}; return c.textContent.includes({json.dumps(DEAD)}) && c.textContent.includes('javascript:alert(1)') && !c.querySelector('img, script, b, i, iframe, object') && c.querySelectorAll('a').length === 0 && c.querySelector('[data-testid=hub-url]').textContent.includes('https://evil.example/'); }})()")
                results[f"{tt}: a bidirectional control is shown as its escape"] = await page.js(f"{text('[data-testid=hub-not-offered]')}.includes('\\\\u{{202e}}')")
                results[f"{tt}: the hostile column name is a choice of text, not markup"] = await page.js(f"{CARD}.querySelectorAll('[aria-label=\"Instruction column\"]').length === 1 && !{CARD}.querySelector('img')")
                await page.shot(f"hostile-{theme}-{w}")
                results[f"{tt}: no horizontal scroll of the page or the card"] = await page.js(f"(() => {{ const c = {CARD}; return document.documentElement.scrollWidth <= window.innerWidth + 1 && c.scrollWidth <= c.clientWidth + 1 && document.querySelector('.ui-section-scroll').scrollWidth <= document.querySelector('.ui-section-scroll').clientWidth + 1; }})()")
                await page.js(f"{CARD}.querySelector('[data-testid=hub-licence-tick]').scrollIntoView()")
                await page.shot(f"hostile-below-{theme}-{w}")
            await env.size(1200, 820)

        # Only the refusals this suite asks for are logged by the browser as errors: every status line is of a Hub route.
        errors = [str(e) for e in page.errors if "favicon" not in str(e)]
        asked = [e for e in errors if "/api/training/hub/" in e and ("status of 4" in e or "status of 5" in e)]
        results["no page errors beyond the refusals the suite asks for"] = len(asked) == len(errors) and len(errors) > 0
        if len(asked) != len(errors):
            print("ERRORS", [e for e in errors if e not in asked][:5])
    if not os.environ.get("KAGENT_KEEP_SHOTS"):
        shutil.rmtree(SHOTS, ignore_errors=True)
    return report(results)


try:
    code = asyncio.run(main())
except RuntimeError:
    print("LAST CALLS", [c for c in lib.CALLS if "/hub/" in c][-5:])
    raise
sys.exit(code)
