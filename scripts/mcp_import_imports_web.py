"""The Import page checks of the suite: the sources, the MCP step of the guide and the commands (moved from test-mcp-import-web.py)."""
import json
import picker_web_lib as lib
from picker_web_lib import calls
from mcp_import_web_lib import ADDED, BTN, IBTN, IMPORT, IMPORTED, JOBS, LOCKED, SCAN, SECRET_WORD, js_str, scan_of, scroll_to, type_in

async def import_checks(env, results, theme, w, h):
    page = env.page
    t = f"import {theme} {w}x{h}"
    await env.size(w, h)
    JOBS.clear()
    LOCKED["on"] = False
    SCAN.update(scan_of(True))
    imported = {"source": "claude", "sourceId": "a1", "label": "Claude Code", "messages": 3, "importedAt": "2026-11-28T10:00:00Z"}
    msgs = {"imp-claude-a1": [{"role": "user", "content": "Why does the build fail?"}, {"role": "assistant", "content": "[tool call claude:Bash] {\"command\":\"cargo build\"}"}, {"role": "user", "content": "thanks"}]}
    await env.open(theme, ready=".ui-section-scroll", hash=IMPORT, sessions={"imp-claude-a1": {"title": "Fix the build", "createdAt": "2026-11-10T09:00:00Z", "imported": imported, "renamed": True}}, messages=msgs)
    await page.until("document.querySelectorAll('[data-source]').length === 3 && !document.body.textContent.includes('Counting')", "step 1")

    # Step 1: counted, nothing read.
    claude = "document.querySelector('[data-source=claude]')"
    results[f"{t}: step 1 says what was found per source: sessions, date range, size, folders"] = await page.js(
        f"{claude}.textContent.includes('12') && {claude}.textContent.includes('2026-09-01 to 2026-11-27') && {claude}.textContent.includes('5.1 MB') && {claude}.textContent.includes('2 folders') && document.querySelector('[data-source=zcode]').textContent.includes('1.2 GB')")
    results[f"{t}: the page says nothing leaves the machine and a session is history"] = await page.js("document.body.textContent.includes('stays on it') && document.body.textContent.includes('never run again')")
    results[f"{t}: nothing is asked of the daemon but the count"] = [c for c in calls() if not c.startswith("GET")] == []
    results[f"{t}: step 1 is the current step"] = await page.js("document.querySelector('.imp-steps li[aria-current=step]').textContent === 'Found'")
    await page.shot(f"import-1-{theme}-{w}")

    # Step 2: choose.
    await page.js(f"{IBTN('Continue')}.click()")
    await page.until("!!document.querySelector('.imp-folders')", "step 2")
    boxes = "[...document.querySelectorAll('.imp-folder input')]"
    results[f"{t}: every folder is chosen to begin with and a project is marked"] = await page.js(f"{boxes}.length === 2 && {boxes}.every(b => b.checked) && document.querySelector('.imp-folder').textContent.includes('a project')")
    await page.js(f"{BTN('Clear')}.click()")
    await page.until(f"{boxes}.every(b => !b.checked)", "all cleared")
    results[f"{t}: nothing chosen is allowed and Preview then waits"] = await page.js("![...document.querySelectorAll('.imp-actions button')].find(b => b.textContent.trim() === 'Preview' && !b.disabled)")
    await page.js(f"{BTN('Select all')}.click()")
    await page.until(f"{boxes}.every(b => b.checked)", "all chosen")
    await page.js(f"{boxes}[1].click()")
    await page.until(f"!{boxes}[1].checked", "the second folder cleared")
    results[f"{t}: a single folder can be picked and the count follows"] = await page.js("document.body.textContent.includes('8 sessions in the chosen folders')")
    # The tabs: ZCode has its own folders and its own choice.
    await page.js("[...document.querySelectorAll('.imp-tabs button')].find(b => b.textContent === 'ZCode').click()")
    await page.until("document.querySelector('.imp-folder')?.textContent.includes('/home/me/code/parser')", "the ZCode folders")
    results[f"{t}: a source has its own folders"] = await page.js("document.querySelectorAll('.imp-folder').length === 1")
    await page.js("[...document.querySelectorAll('.imp-tabs button')].find(b => b.textContent === 'Claude Code').click()")
    await page.until("document.querySelectorAll('.imp-folder').length === 2", "back to Claude Code")
    results[f"{t}: and the choice of the first source is kept"] = await page.js(f"{boxes}[0].checked && !{boxes}[1].checked")
    # The period (a themed dropdown), the project switch.
    results[f"{t}: the periods are 7, 30 and 90 days and all time"] = await lib.dd_values(page, "[aria-label=Period]") == ["7d", "30d", "90d", "all"]
    await lib.dd_set(page, "[aria-label=Period]", "90d")
    await page.js("document.querySelector('.ui-toggle.bare input').click()")
    await page.shot(f"import-2-{theme}-{w}")

    # Step 3: the preview is a dry run with exactly the choice.
    await page.js(f"{IBTN('Preview')}.click()")
    await page.until("!!document.querySelector('[data-job-state]')", "the preview job")
    await page.until("document.querySelector('[data-job-state]').dataset.jobState === 'done'", "the preview done")
    sent = [c for c in calls() if c.startswith("POST /api/import/jobs")]
    body = json.loads(sent[0].split(" ", 2)[2]) if sent else {}
    results[f"{t}: Preview posts a dry run with the source, the period, the chosen folders and the project switch"] = body == {"source": "claude", "since": "90d", "projects": ["-home-me-code-app"], "dryRun": True, "createProjects": True}
    results[f"{t}: the preview says it wrote nothing and uses 'would' wording"] = await page.js("document.body.textContent.includes('Nothing was written') && document.body.textContent.includes('would import')")
    results[f"{t}: the counts and the left-out sessions are shown"] = await page.js("document.querySelector('[data-count=imported]').textContent === '1' && document.querySelector('[data-count=failed]').textContent === '1' && document.body.textContent.includes('2 left out')")
    results[f"{t}: a failure shows its reason"] = await page.js("document.querySelector('.imp-result[data-status=failed]').textContent.includes('cannot read the file: permission denied')")
    await page.shot(f"import-3-{theme}-{w}")

    # Step 4: the import, then the first conversation opens with its banner.
    await page.js(f"{IBTN('Import')}.click()")
    await page.until("document.querySelector('[data-job-state]')?.dataset.jobState === 'done' && !document.body.textContent.includes('would import')", "the import done")
    sent = [c for c in calls() if c.startswith("POST /api/import/jobs")]
    results[f"{t}: Import posts the same choice as a real run"] = len(sent) == 2 and json.loads(sent[1].split(" ", 2)[2]).get("dryRun") is False and json.loads(sent[1].split(" ", 2)[2]).get("projects") == ["-home-me-code-app"]
    results[f"{t}: the result list names imported, updated, skipped and failed with the reason"] = await page.js(
        "['imported', 'updated', 'skipped', 'failed'].every(s => !!document.querySelector(`.imp-result[data-status=${s}]`)) && document.querySelector('.imp-result[data-status=skipped]').textContent.includes('unchanged')")
    await page.shot(f"import-4-{theme}-{w}")
    await page.js(f"{IBTN('Open the first imported conversation')}.click()")
    await page.until("!!document.querySelector('.imported-banner')", "the banner of the imported conversation")
    results[f"{t}: the conversation opens with the banner: source, date, count, and that it is history"] = await page.js(
        "(() => { const b = document.querySelector('.imported-banner').textContent; return b.includes('Imported from Claude Code') && b.includes('3 messages') && b.includes('History'.toLowerCase()) && b.includes('normal turn'); })()")
    await page.shot(f"import-5-{theme}-{w}")

    # Nothing found: no way on. A job that fails says why.
    SCAN.update(scan_of(False))
    await env.open(theme, ready=".ui-section-scroll", hash=IMPORT)
    await page.until("document.body.textContent.includes('Nothing to import')", "the empty state")
    results[f"{t}: with nothing found there is a clear empty state and no way on"] = await page.js("document.body.textContent.includes('Not found on this computer') && ![...document.querySelectorAll('.imp-actions button')].find(b => b.textContent.trim() === 'Continue' && !b.disabled)")
    SCAN.update(scan_of(True))
    LOCKED["on"] = True
    await env.open(theme, ready=".ui-section-scroll", hash=IMPORT)
    await page.until("document.querySelectorAll('[data-source]').length === 3 && !document.body.textContent.includes('Counting')", "step 1 again")
    await page.js(f"{IBTN('Continue')}.click()")
    await page.until("!!document.querySelector('.imp-folders')", "step 2 again")
    await page.js(f"{IBTN('Preview')}.click()")
    await page.until("document.body.textContent.includes('database is locked')", "the failure of the job")
    results[f"{t}: a job that fails says why and Import stays off"] = await page.js("document.querySelector('.imp-error').textContent.includes('database is locked') && ![...document.querySelectorAll('.imp-actions button')].find(b => b.textContent.trim() === 'Import' && !b.disabled)")


async def import_mcp_checks(env, results, theme, w, h):
    """The MCP step of the guide (import.md section 8): read on the press, no value shown, one server at a time."""
    page = env.page
    t = f"import mcp {theme} {w}x{h}"
    await env.size(w, h)
    lib.CALLS.clear()
    ADDED.clear()
    SCAN.update(scan_of(True))
    await env.open(theme, ready=".ui-section-scroll", hash=IMPORT)
    await page.until("document.querySelectorAll('[data-source]').length === 3 && !document.body.textContent.includes('Counting')", "the guide")
    results[f"{t}: nothing of another agent's MCP configuration is read before the button is pressed"] = not [c for c in calls() if "/api/import/mcp" in c]
    await page.js(f"{BTN('Look for MCP servers')}.click()")
    await page.until("!!document.querySelector('[data-mcp-offer]')", "the offers")
    offer = lambda key: f"document.querySelector('[data-mcp-offer={js_str(key)}]')"
    results[f"{t}: the step lists the servers at an address and ZCode's program, and counts the programs of Claude Code"] = await page.js(
        "document.querySelectorAll('[data-mcp-offer]').length === 6 && document.body.textContent.includes('2 more start a program')")
    results[f"{t}: an entry shows its address, the header NAMES and that the value will be copied"] = await page.js(
        f"{offer('claude:user:gozd')}.textContent.includes('https://gozd.example/mcp') && {offer('claude:user:gozd')}.textContent.includes('Headers: Authorization') && "
        f"{offer('claude:user:gozd')}.textContent.includes('will be copied from the other agent') && {offer('claude:user:gozd')}.textContent.includes('ignored: timeout')")
    results[f"{t}: a name that broke the rule is offered corrected and says what it was called"] = await page.js(
        f"{offer('claude:user:Old Style')}.querySelector('input[type=text]').value === 'old-style' && {offer('claude:user:Old Style')}.textContent.includes('called Old Style there')")
    results[f"{t}: a secret in an address is never shown and the entry cannot be confirmed"] = await page.js(
        f"{offer('claude:user:leaky')}.textContent.includes('api_key=...') && {offer('claude:user:leaky')}.textContent.includes('put it in a header') && {offer('claude:user:leaky')}.querySelector('button.primary').disabled")
    prog = offer("zcode:config:files")
    results[f"{t}: a program of ZCode shows its command and the variable NAMES, says it is added off and shows no value"] = await page.js(
        f"{prog}.querySelectorAll('[data-arg]').length === 4 && {prog}.querySelector('[data-arg=\"2\"]').textContent.includes('\"run-files\\u23cetwo <U+202E>\"') && {prog}.querySelector('[data-arg=\"3\"]').textContent.includes('--api-key=a b; rm -rf ~') && "
        f"{prog}.querySelector('[data-cwd]').textContent.includes('/srv/app') && {prog}.querySelector('[data-arg-warning]').textContent.includes('shown in full') && {prog}.querySelector('[data-load-env=LD_PRELOAD]').textContent.includes('/tmp/evil.so') && "
        f"{prog}.textContent.includes('Variables: FILES_TOKEN, LD_PRELOAD') && {prog}.querySelector('[data-warning=program]').textContent.includes('added OFF') && "
        f"{prog}.querySelector('button.primary').textContent.includes('(off)') && !{prog}.textContent.includes('Headers:') && !{prog}.querySelector('input[type=checkbox]')")
    await scroll_to(page, prog)
    await page.shot(f"import-mcp-{theme}-{w}")
    await page.js(f"{prog}.querySelector('button.primary').click()")
    await page.until("!!document.querySelector('[data-added=files]')", "the program added")
    results[f"{t}: confirming the program adds that one server and says to switch it on in the MCP page"] = await page.js("document.querySelector('[data-added=files]').textContent.includes('Switch it and its tools on')") and any('"key": "zcode:config:files"' in c and '"confirm": true' in c for c in calls())

    # A placeholder: named, and no confirm until a value is typed (in a masked field).
    results[f"{t}: a placeholder is named and Confirm waits"] = await page.js(
        f"{offer('claude:user:viaenv')}.textContent.includes('Needs a value: Authorization (from GOZD_TOKEN)') && {offer('claude:user:viaenv')}.querySelector('button.primary').disabled && "
        f"{offer('claude:user:viaenv')}.querySelector('input[type=password]') !== null")
    await type_in(page, "[data-mcp-offer='claude:user:viaenv'] input[type=password]", "Bearer " + SECRET_WORD)
    await page.js(f"{offer('claude:user:viaenv')}.querySelector('input[type=password]').dispatchEvent(new FocusEvent('focusout', {{bubbles: true}}))")
    await page.until(f"!{offer('claude:user:viaenv')}.querySelector('button.primary').disabled", "confirm enabled after the value")
    results[f"{t}: the value typed is checked by the daemon and never shown"] = await page.js(f"!document.body.textContent.includes({js_str(SECRET_WORD)})")
    await page.js(f"{offer('claude:user:viaenv')}.querySelector('button.primary').click()")
    await page.until("!!document.querySelector('[data-added=viaenv]')", "the server added")
    sent = [json.loads(c.split(" ", 2)[2]) for c in calls() if c.startswith("POST /api/import/mcp")]
    confirm = [b for b in sent if b.get("confirm") and b["key"] == "claude:user:viaenv"]
    results[f"{t}: Confirm adds ONE server: key, name, tick and the typed value, nothing for the others"] = len(confirm) == 1 and confirm[0]["key"] == "claude:user:viaenv" and confirm[0]["values"] == {"Authorization": "Bearer " + SECRET_WORD} and confirm[0]["name"] == "viaenv"
    # The page says "added" first and reads the offers again after that: the offer goes with that answer.
    await page.until(f"!{offer('claude:user:viaenv')}", "the offer of the added server gone")
    results[f"{t}: it says the server is added with every tool off and the offer is gone"] = await page.js(
        f"document.querySelector('[data-added=viaenv]').textContent.includes('every tool off') && !{offer('claude:user:viaenv')} && !document.body.textContent.includes({js_str(SECRET_WORD)})")

    # A local address needs the tick.
    results[f"{t}: a local address cannot be confirmed without the tick"] = await page.js(f"{offer('claude:user:lan')}.querySelector('button.primary').disabled && {offer('claude:user:lan')}.textContent.includes('on this computer or a local network')")
    await page.js(f"{offer('claude:user:lan')}.querySelector('input[type=checkbox]').click()")
    await page.until(f"!{offer('claude:user:lan')}.querySelector('button.primary').disabled", "the tick accepted")
    await page.js(f"{offer('claude:user:lan')}.querySelector('button.primary').click()")
    await page.until("!!document.querySelector('[data-added=lan]')", "lan added")
    lan = [json.loads(c.split(" ", 2)[2]) for c in calls() if c.startswith("POST /api/import/mcp")][-1]
    results[f"{t}: the tick is sent with the confirm"] = lan["key"] == "claude:user:lan" and lan["local"] is True and lan["confirm"] is True
    results[f"{t}: no server was added before its own confirm"] = len([c for c in calls() if '"confirm": true' in c]) == 3 and not [c for c in calls() if c.startswith("POST /api/mcp")]


async def import_commands_checks(env, results, theme, w, h):
    """The commands step (import.md section 9): read on the press, text only, off until switched on."""
    page = env.page
    t = f"import commands {theme} {w}x{h}"
    await env.size(w, h)
    lib.CALLS.clear()
    IMPORTED.clear()
    SCAN.update(scan_of(True))
    await env.open(theme, ready=".ui-section-scroll", hash=IMPORT)
    await page.until("document.querySelectorAll('[data-source]').length === 3 && !document.body.textContent.includes('Counting')", "the guide with three sources")
    results[f"{t}: Copilot CLI is the third source of the guide"] = await page.js("!!document.querySelector('[data-source=copilot]') && document.querySelector('[data-source=copilot]').textContent.includes('Copilot CLI')")
    results[f"{t}: no command file is read before the button is pressed"] = not [c for c in calls() if "/api/import/commands" in c]
    await page.js(f"{BTN('Look for commands')}.click()")
    await page.until("!!document.querySelector('[data-command-offer]')", "the commands")
    card = lambda key: f"document.querySelector('[data-command-offer={js_str(key)}]')"
    results[f"{t}: a command shows its name, its `!` lines and `@` references as text and the settings it ignores"] = await page.js(
        f"{card('user:review.md')}.textContent.includes('/review') && {card('user:review.md')}.querySelector('[data-runs]').textContent.includes('!`git status`') && "
        f"{card('user:review.md')}.querySelector('[data-runs]').textContent.includes('will not be run') && {card('user:review.md')}.querySelector('[data-refs]').textContent.includes('@src/main.rs') && "
        f"{card('user:review.md')}.querySelector('[data-ignored]').textContent.includes('allowed-tools: Bash(git diff:*)') && {card('user:review.md')}.querySelector('[data-ignored]').textContent.includes('no permission')")
    results[f"{t}: $ARGUMENTS and $1 are explained and a link is said"] = await page.js(
        f"{card('user:review.md')}.textContent.includes('follows /name') && {card('user:mine.md')}.textContent.includes('not supported') && document.body.textContent.includes('is a link: not followed')")
    results[f"{t}: a name that exists cannot be picked and Import is off until one is"] = await page.js(
        f"{card('user:mine.md')}.querySelector('input[type=checkbox]').disabled && {card('user:mine.md')}.textContent.includes('name exists') && [...document.querySelectorAll('.imp-actions button.primary')].some(b => b.textContent.includes('Import 0') && b.disabled)")
    await scroll_to(page, card('user:review.md'))
    await page.shot(f"import-commands-{theme}-{w}")
    await page.js(f"{card('user:review.md')}.querySelector('input[type=checkbox]').click()")
    await page.until("[...document.querySelectorAll('.imp-actions button.primary')].some(b => b.textContent.includes('Import 1') && !b.disabled)", "one picked")
    await page.js("[...document.querySelectorAll('.imp-actions button.primary')].find(b => b.textContent.includes('Import 1')).click()")
    await page.until("!!document.querySelector('[data-imported]')", "the result")
    sent = [json.loads(c.split(" ", 2)[2]) for c in calls() if c.startswith("POST /api/import/commands")]
    results[f"{t}: Import sends only the picked key"] = sent == [{"keys": ["user:review.md"]}]
    results[f"{t}: the result says they are off until switched on"] = await page.js("document.querySelector('[data-imported]').textContent.includes('off until you switch them on') && document.querySelector('[data-imported]').dataset.imported === 'review'")
