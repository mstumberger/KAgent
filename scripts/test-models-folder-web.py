#!/usr/bin/env python3
"""The models folder card and the Move in headless Chrome against a REAL kagentd (models-folder.md section 9): the folder and its state,
a refused path, the states missing and changed with what the owner can do, the plan of a fake old-layout file, a plan that went stale,
Start and the result, the list of files that are not in the layout, Cancel when nothing runs, and a page at 900 px.

The daemon runs on a temporary KAGENT_HOME and a port of its own (never 7878, daemon_lib.guard), with HOME = <KAGENT_HOME>/home
(daemon_lib.test_env): its default `~/models` is inside the temporary folder. The models folder is `<KAGENT_HOME>/models-folder`
(daemon_lib.models_folder), allowed by the debug-only seam KAGENT_TEST_TEMP_MODELS (models-folder.md section 10); nothing is made in the
owner's home, the owner's `~/models` is never seen. No model is loaded, no network. Screenshots go to /tmp/kagent-models-folder-shots/. Run from
the repo root after a build of the current tree (KAGENT_DIST names a build elsewhere)."""
import asyncio, hashlib, json, os, shutil, sys, tempfile
import daemon_lib
from picker_web_lib import Env, daemon, report
from library_web_lib import HASH

SHOTS = tempfile.gettempdir() + "/kagent-models-folder-shots"
LONG = "Qwen3-Coder-30B-A3B-Instruct-UD-Q4_K_XL-with-a-very-long-name-that-must-wrap-and-not-break-the-page.gguf"


# Page side: the first status read after a Move was started is answered only when the daemon says that run is over, as a
# status read that is slow under load is. `__held` records what it was answered with, `__libraryReads` the reads after the start.
HOLD_STATUS = """
(() => {
  const real = window.fetch.bind(window);
  let id = null;
  window.__held = []; window.__libraryReads = 0;
  window.fetch = async (input, init) => {
    const url = String((input && input.url) || input), method = ((init && init.method) || 'GET').toUpperCase();
    if (method === 'POST' && url.endsWith('/folder/move')) { const res = await real(input, init); id = (await res.clone().json()).id; return res; }
    if (id && url.includes('/local-models/library')) window.__libraryReads++;
    if (id && !window.__held.length && url.includes('/folder/move/status')) {
      for (;;) {
        const res = await real(input, init), run = (await res.clone().json()).run;
        if (run && run.id === id && run.state !== 'running') { window.__held.push(run.state); return res; }
        await new Promise((r) => setTimeout(r, 50));
      }
    }
    return real(input, init);
  };
})();
"""


def js_click(text, scope="document"):
    return f"(() => {{ const b = [...{scope}.querySelectorAll('button')].find(x => x.textContent === {json.dumps(text)} && !x.disabled); if (b) b.click(); return !!b; }})()"


async def fill(page, label, value):
    await page.js(f"(() => {{ const i = document.querySelector('input[aria-label={json.dumps(label)}]'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, {json.dumps(value)}); i.dispatchEvent(new Event('input', {{bubbles: true}})); }})()")


async def press(page, text, scope="document", what=None):
    await page.until(f"[...{scope}.querySelectorAll('button')].some(x => x.textContent === {json.dumps(text)} && !x.disabled)", what or f"{text} enabled")
    await page.js(js_click(text, scope))


def record(data, path, content):
    """A download of KAgent's in the old layout: the file, and the row of shards.json that says it is KAgent's (a file is KAgent's only by a record)."""
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(content)
    st = os.stat(path)
    table = os.path.join(data, "models", "shards.json")
    os.makedirs(os.path.dirname(table), exist_ok=True)
    rows = json.load(open(table))["files"] if os.path.exists(table) else []
    rows.append({"path": path, "sha256": hashlib.sha256(content).hexdigest(), "sizeBytes": len(content), "modifiedNs": st.st_mtime_ns, "origin": "download"})
    with open(table, "w") as f:
        json.dump({"schemaVersion": 1, "files": rows}, f)


async def main():
    results = {}
    mf = None
    try:
        async with Env("kagent-mfolder", SHOTS) as env:
            page, data = env.page, f"{env.home}/data"
            mf = daemon_lib.models_folder(env.home)
            results["the models folder and the daemon's home are inside the temporary folder, never the owner's home"] = mf.startswith(os.path.realpath(env.home) + "/") and not mf.startswith(os.path.realpath(os.path.expanduser("~")) + "/")
            # The daemon is told the folder first, so nothing ever looks at the default folder in the home.
            code, body, _ = daemon("POST", "/api/local-models/folder", {"path": mf})
            assert code == 200, (code, body)
            old = os.path.join(mf, "acme", "Old-GGUF", LONG)

            async def open_page(theme="dark", w=1200, init=""):
                await env.size(w, 820)
                await env.open(theme, ready=".lm-folder", hash=HASH, init=init)

            def state():
                return page.js("document.querySelector('.lm-folder').dataset.state")

            async def card_text():
                return await page.js("document.querySelector('.lm-folder').closest('section').textContent")

            for theme in ("dark", "light"):
                await open_page(theme)
                t = f"{theme}/folder"
                results[f"{t}: the folder in use and its state are shown"] = (await page.js("document.querySelector('.lm-path code').textContent")) == mf and (await state()) == "ready"
                results[f"{t}: it says the folder is the owner's choice, not the default"] = "The folder you chose" in await card_text()
                results[f"{t}: Ready says what it means"] = "only in this folder" in await card_text()
                await page.shot(f"folder-{theme}-1200x820")

            # ---- a bad path: the daemon's refusal is shown as it comes, nothing changes
            await fill(page, "New models folder", "relative/models")
            results["a path that is not absolute leaves Save off and says why"] = await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Save folder').disabled") and "full path" in await card_text()
            await fill(page, "New models folder", "/usr/share/kagent-models")
            await press(page, "Save folder")
            await press(page, "Use this folder", what="the confirm")
            await page.until("!!document.querySelector('[data-folder-error]')", "the refusal")
            refusal = await page.js("document.querySelector('[data-folder-error]').textContent")
            results["a refused folder shows the daemon's sentence"] = len(refusal) > 10 and "usr" in refusal
            results["a refused folder changes nothing"] = (await page.js("document.querySelector('.lm-path code').textContent")) == mf
            await page.shot("refused-dark-1200x820")

            # ---- the disk is not there: missing, with what to do, then back
            os.rename(mf, mf + ".away")
            await press(page, "Refresh")
            await page.until("document.querySelector('.lm-folder')?.dataset.state === 'missing'", "state missing after Refresh")
            txt = await card_text()
            results["missing: the sentence says mount the disk and that nothing is loaded"] = "mount the disk" in txt and "nothing is downloaded" in txt
            results["missing: Check again is offered, Use the folder that is there now is not"] = "Check again" in txt and "Use the folder that is there now" not in txt
            results["missing: Move cannot be looked at"] = await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Look what would move').disabled")
            # The path, the state, what it means and the button stand under each other, inside the card.
            stacked = "(() => { const c = document.querySelector('.lm-folder .ui-row-control'), k = [...c.children].map(e => e.getBoundingClientRect()), b = c.getBoundingClientRect(); return k.length >= 4 && k.every((r, i) => (i === 0 || r.top >= k[i - 1].bottom - 1) && r.right <= b.right + 1) && document.querySelector('.settings-detail').scrollWidth <= document.querySelector('.settings-detail').clientWidth + 1; })()"
            for w, h in ((360, 640), (1200, 820)):
                await env.size(w, h)
                results[f"missing: {w}x{h}: the path, the state, the explanation and Check again stand under each other inside the card"] = await page.js(stacked)
                await page.js("document.querySelector('.lm-folder').scrollIntoView({block: 'start'})")
                await page.shot(f"missing-{w}")
            await page.shot("missing-dark-1200x820")
            os.rename(mf + ".away", mf)
            await press(page, "Check again")
            await page.until("document.querySelector('.lm-folder')?.dataset.state === 'ready'", "ready again after Check again")
            results["missing: Check again finds the folder when the disk is back"] = True

            # ---- another folder at the path: changed, and the owner's click
            os.rename(mf, mf + ".away")
            os.mkdir(mf)
            os.chmod(mf, 0o700)
            await press(page, "Refresh")
            await page.until("document.querySelector('.lm-folder')?.dataset.state === 'changed'", "state changed")
            txt = await card_text()
            results["changed: the sentence says it is not the folder that was chosen"] = "Not the folder you chose" in txt and "Use the folder that is there now" in txt
            await page.shot("changed-dark-1200x820")
            await press(page, "Use the folder that is there now")
            await press(page, "Use it", what="the confirm")
            await page.until("document.querySelector('.lm-folder')?.dataset.state === 'ready'", "ready after the owner's click")
            results["changed: the owner's click uses the folder that is there"] = True
            shutil.rmtree(mf + ".away", ignore_errors=True)

            # ---- Move: nothing to move, a plan, a plan gone stale, Start, the result
            await press(page, "Look what would move")
            await page.until("!!document.querySelector('[data-move-busy]')", "the busy sentence")
            results["move: nothing to move says so and Start is off"] = "nothing to move" in await page.js("document.querySelector('[data-move-busy]').textContent") and await page.js("[...document.querySelectorAll('button')].find(b => b.textContent === 'Start').disabled")

            record(data, old, b"GGUF-not-a-real-model")
            await press(page, "Refresh")
            await page.until("!!document.querySelector('[data-not-in-layout]')", "the old-layout list in the library")
            results["library: files outside the layout are listed as not loaded until moved"] = await page.js(f"(() => {{ const t = document.querySelector('[data-not-in-layout]').textContent; return t.includes({json.dumps(LONG)}) && t.includes('not loaded until you move them'); }})()")
            await press(page, "Look what would move")
            await page.until("document.querySelector('[data-move-count]')?.textContent === '1'", "the plan with one file")
            results["move: the plan lists the file with from, to, size and how"] = await page.js(f"(() => {{ const p = document.querySelector('.lm-move-plan'); const t = p.textContent; return p.querySelector('[data-move-count]').textContent === '1' && t.includes({json.dumps(LONG)}) && t.includes('kagent/hf/acme/Old-GGUF') && t.includes('rename') && t.includes('21 B'); }})()")
            results["move: Start is on for a plan with a file"] = await page.js("![...document.querySelectorAll('button')].find(b => b.textContent === 'Start').disabled")
            await page.shot("plan-dark-1200x820")

            # the list changes after it was shown: Start is a 409 with the daemon's sentence and Look again
            record(data, os.path.join(mf, "acme", "Other", "other.gguf"), b"GGUF-other")
            await press(page, "Start")
            await page.until("!!document.querySelector('[data-move-error]')", "the 409")
            results["move: a list that changed gives the daemon's sentence and Look again"] = "look again" in (await page.js("document.querySelector('[data-move-error]').textContent")).lower() and await page.js("[...document.querySelectorAll('button')].some(b => b.textContent === 'Look again')")
            await press(page, "Look again")
            await page.until("document.querySelector('[data-move-count]')?.textContent === '2'", "the new plan with two files")

            # a width of 900 px: nothing is wider than the window
            await open_page("dark", 900)
            await press(page, "Look what would move")
            await page.until("!!document.querySelector('.lm-move-plan')", "the plan at 900 px")
            results["900 px: no horizontal overflow with long names"] = await page.js("document.scrollingElement.scrollWidth <= window.innerWidth + 1 && document.querySelector('.lm-move').scrollWidth <= document.querySelector('.lm-move').clientWidth + 1")
            await page.shot("plan-dark-900x820")

            code, body, _ = daemon("POST", "/api/local-models/folder/move/cancel")
            results["cancel: with no Move running the daemon answers 409"] = code == 409 and b"no Move is running" in body

            await press(page, "Start")
            await page.until("document.querySelector('.lm-move-run')?.dataset.runState === 'done'", "the Move ends", seconds=30)
            res = await page.js("document.querySelector('[data-move-result]').textContent")
            results["move: the result says how many were moved and how many not"] = res.strip() == "2 moved, 0 not moved"
            results["move: the files are under kagent/ and gone from the old place"] = os.path.exists(os.path.join(mf, "kagent", "hf", "acme", "Old-GGUF", LONG)) and not os.path.exists(old) and os.path.exists(os.path.join(mf, "kagent", "hf", "acme", "Other", "other.gguf"))
            await page.until("!document.querySelector('[data-not-in-layout]')", "the library list is empty after the Move")
            results["move: the list of files outside the layout is gone after the Move"] = True
            await page.shot("moved-dark-900x820")

            # ---- a Move that is over before the page reads its status for the first time (a rename takes milliseconds)
            record(data, os.path.join(mf, "acme", "Late-GGUF", "late.gguf"), b"GGUF-late")
            await open_page("dark", init=HOLD_STATUS)
            await page.until("!!document.querySelector('[data-not-in-layout]')", "the old-layout list before the second Move")
            await press(page, "Look what would move")
            await page.until("document.querySelector('[data-move-count]')?.textContent === '1'", "the plan of the second Move")
            await press(page, "Start")
            # (the card shows the first Move as done from the start: the wait is for the held answer itself)
            await page.until("window.__held.length === 1", "the second Move ends", seconds=30)
            results["move over before its first status: that first answer already said done"] = await page.js("window.__held.join() === 'done'")
            await page.until("!document.querySelector('[data-not-in-layout]')", "the library is read again after a Move that ended before its first status")
            await asyncio.sleep(0.5)  # nothing to wait for: the time in which a second read would show
            results["move over before its first status: the library is read again, once"] = await page.js("window.__libraryReads === 1")

            # ---- the Disk page: Find duplicate model files, against the real daemon and real (small) files; the search removes nothing
            def snapshot():
                out = {}
                for d, _, fs in os.walk(mf):
                    out[d] = ("dir",)
                    for f in fs:
                        st = os.lstat(os.path.join(d, f))
                        out[os.path.join(d, f)] = (st.st_ino, st.st_nlink, st.st_size, st.st_mtime_ns)
                return out

            async def find(theme="dark"):
                await env.size(1200, 820)
                await env.open(theme, ready=".sys-tabs", hash="&view=system")
                await page.js("document.querySelector('.sys-tabs [data-tab=disk]').click()")
                await page.until("!!document.querySelector('.dp-find')", "the duplicates button")
                await page.js("document.querySelector('.dp-find').click()")
                # the daemon keeps the last result: wait until the click made the card forget it, then for the new one
                await page.until("!document.querySelector('.dp-summary') && !document.querySelector('.dp-skipped')", "the running search")
                await page.until("!!document.querySelector('.dp-summary') || !!document.querySelector('.dp-skipped')", "the duplicates result", seconds=30)

            dup_a, dup_b, dup_c = (os.path.join(mf, "other-prog", n) for n in ("dup-a.gguf", "dup-b.gguf", "dup-c.gguf"))
            os.makedirs(os.path.dirname(dup_a), exist_ok=True)
            for pth in (dup_a, dup_b):
                with open(pth, "wb") as f:
                    f.write(b"TWO-COPIES-OF-ONE-MODEL")
            before = snapshot()
            await find()
            results["dupes: two equal files are one group with both paths, tagged another program's, 23 B stored twice"] = await page.js(f"""(() => {{ const r = document.querySelector('.dp-result'); const t = r.textContent;
                return r.querySelectorAll('.dp-group').length === 1 && t.includes({json.dumps(dup_a)}) && t.includes({json.dumps(dup_b)}) && t.includes("another program's") && r.querySelector('.dp-summary').textContent.includes('23 B stored twice'); }})()""")
            results["dupes: the files are the same after the search (names, inodes, sizes, times)"] = snapshot() == before
            results["dupes: the card says KAgent removes nothing and has no remove button"] = await page.js("document.querySelector('.dp').textContent.includes('KAgent removes nothing here') && ![...document.querySelectorAll('.dp button')].some(b => /remove|delete|trash|link/i.test(b.textContent))")
            await page.shot("dupes-dark-1200x820")
            # one file, two names: not wasted space
            os.remove(dup_b)
            os.link(dup_a, dup_c)
            await find("light")
            results["dupes: two names of one file are shown apart as one file, and nothing is counted as stored twice"] = await page.js("document.querySelector('.dp-summary').textContent.includes('No duplicate model files found') && document.querySelector('.dp-linked').textContent.includes('One file, several names') && !document.querySelector('.dp-group:not(.dp-linked .dp-group)')")
            # the disk is away: the root is skipped with its reason, nothing is searched
            os.rename(mf, mf + ".away")
            await find()
            results["dupes: a folder that is not there is reported as not searched, with the reason"] = await page.js("document.querySelector('.dp-skipped').textContent.includes('Not searched') && document.querySelector('.dp-skipped').textContent.includes('not available')")
            os.rename(mf + ".away", mf)
    finally:
        # Inside the temporary KAGENT_HOME (Env removes it too); a renamed folder sits next to it there.
        if mf:
            shutil.rmtree(mf, ignore_errors=True)
            shutil.rmtree(mf + ".away", ignore_errors=True)
    return report(results)


sys.exit(asyncio.run(main()))
