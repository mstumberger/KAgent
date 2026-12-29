#!/usr/bin/env python3
"""Coding agents (coders.md; S35, S36 and W4): Settings -> Coding agents (the tools found, the shipped profiles, the owner's profiles and their editor), a coder run's card and its session, and the coder worker on the
board, in headless Chrome against the mocked API.

The mock and the page driver are picker_web_lib.py; this suite adds `GET /api/coders` and `POST /api/coders/test` to it (its `ROUTES`
hook). The window's event stream is its FAKE_WS, so a check feeds the page the events the daemon would send (`window.__emit`).
Dark and light at 1200x820, and 700x500 for the settings page; screenshots go to /tmp/kagent-v003-coders-shots/. Run from the repo
root with KAGENT_DIST set to a build of web/ (`npx vite build --outDir <dir>`). No real tool is started: everything is the mock's."""
import tempfile
import asyncio, json, sys
import picker_web_lib as lib
import coders_history_web as history
import coders_review_web as review
from picker_web_lib import Env, calls, report

HASH = "&view=settings&section=coders"
LIMITS = "&view=settings&section=coder-limits"
REVIEW = "&view=settings&section=coder-review"
NOW = "2026-11-28T10:00:00Z"
PROFILES = [{"name": f"{t}-{m}", "description": f"{label}: {what}.", "builtIn": True, "source": "builtin", "tool": t, "mode": m, "model": "", "flags": [], "env": [], "skipPermissions": False}
            for t, label in (("claude", "Claude Code"), ("agy", "Antigravity"), ("opencode", "OpenCode"), ("codex", "Codex"))
            for m, what in (("plan", "reads the project and answers; changes nothing"), ("edit", "edits files in the project folder and runs its tests and builds"))]
OWNER = [{"name": "codex-careful", "description": "Codex, with a model of mine.", "builtIn": False, "source": "owner", "tool": "codex", "mode": "edit", "model": "gpt-5.1", "flags": [{"flag": "--ephemeral"}], "env": ["RUST_LOG"], "skipPermissions": False},
         {"name": "codex-used", "description": "Named by a workflow.", "builtIn": False, "source": "owner", "tool": "codex", "mode": "plan", "model": "", "flags": [], "env": [], "skipPermissions": False}]
EFFORT = ["low", "medium", "high", "xhigh", "max"]
TABLES = {"claude": {"flags": [{"flag": "--effort", "values": EFFORT}, {"flag": "--strict-mcp-config", "values": []}], "env": []},
          "agy": {"flags": [{"flag": "--effort", "values": EFFORT}], "env": []},
          "opencode": {"flags": [], "env": []},
          "codex": {"flags": [{"flag": "--skip-git-repo-check", "values": []}, {"flag": "--ephemeral", "values": []}], "env": ["CODEX_CA_CERTIFICATE", "RUST_LOG"]}}
SENTENCE = "I understand this tool can do anything I can"
TOOLS = [
    {"tool": "claude", "label": "Claude Code", "state": "installed", "installed": True, "path": "/home/me/.local/bin/claude", "version": "2.1.332 (Claude Code)", "installLink": "https://docs.claude.com/en/docs/claude-code/setup", "reason": None},
    {"tool": "agy", "label": "Antigravity", "state": "not_installed", "installed": False, "path": None, "version": None, "installLink": "https://antigravity.google", "reason": None},
    {"tool": "opencode", "label": "OpenCode", "state": "not_supported", "installed": False, "path": "/usr/bin/opencode", "version": "0.1.0", "installLink": "https://opencode.ai", "reason": "its help does not print --format"},
    {"tool": "codex", "label": "Codex", "state": "installed", "installed": True, "path": "/home/me/.local/bin/codex", "version": "codex-cli 0.1.0", "installLink": "https://github.com/openai/codex", "reason": None},
]
# The index of coders.md section 7.1 as the daemon gives it (titles are the tools' text, redacted; one tries to be markup).
STATE = {"terminal": [], "puts": [], "profile_calls": [], "invalid": [{"file": "typo.json", "reason": "unknown field `flagz`"}], "test": {"tool": "claude", "installed": True, "version": "2.1.332 (Claude Code)", "ok": True, "seconds": 7, "reply": "OK"}}


def route(method, path, body):
    if (answer := history.route(method, path, body, STATE)) is not None:
        return answer
    if path == "/api/coders" and method == "GET":
        return 200, {"tools": TOOLS, "profiles": PROFILES + OWNER, "invalid": STATE["invalid"], "tables": TABLES, "skipSentence": SENTENCE, "running": [], "defaultProfile": "claude-edit", "timeoutMin": 60}
    if path.startswith("/api/coders/") and method in ("PUT", "DELETE") and path != "/api/coders/test":
        name = path.rsplit("/", 1)[1]
        STATE["profile_calls"].append((method, name, body))
        if name == "codex-used":
            return 409, {"error": {"code": "conflict", "message": f"{name} was not " + ("deleted" if method == "DELETE" else "renamed") + ": it is used by the own workflow mine; change those first"}, "usedBy": [{"kind": "workflow", "where": "the own workflow mine"}]}
        if method == "DELETE":
            return 200, {"deleted": name}
        return 200, {"name": (body or {}).get("rename") or name, "builtIn": False, "source": "owner", **{k: v for k, v in (body or {}).items() if k not in ("rename", "confirmSkip")}}
    if path == "/api/desk/queue" or (path in ("/api/desk/pause", "/api/desk/resume") and method == "POST"):
        if method == "POST":
            lib.CALLS.append(f"POST {path}")
            STATE["paused"] = path.endswith("pause")
        paused = STATE.get("paused", False)
        return 200, {"paused": paused, "why": "you pressed Pause" if paused else "", "goes": [], "unsaved": None,
                     "items": [{"key": "KA-3", "title": "Add a parser test <img src=x>", "state": "queued", "position": 1, "reason": "10 plans today are used", "at": "2026-12-28T09:00:00Z", "notBefore": None, "tries": 0}]}
    if path == "/api/settings" and method == "PUT" and "desk" in (body or {}):
        STATE["puts"].append(body["desk"])
        lib.merge(lib.STUB["settings"], body)
        return 200, lib.STUB["settings"]
    if path == "/api/settings" and method == "PUT" and "coders" in (body or {}):
        STATE["puts"].append(body["coders"])
        lib.merge(lib.STUB["settings"], body)
        return 200, lib.STUB["settings"]
    if path == "/api/coders/test" and method == "POST":
        lib.CALLS.append(f"POST {path} {json.dumps(body)}")
        if not body.get("run"):
            return 200, {"tool": body["tool"], "installed": True, "path": "/home/me/.local/bin/claude", "version": "2.1.332 (Claude Code)", "state": "installed"}
        return 200, STATE["test"]
    return None


lib.ROUTES.append(route)


async def goto(page, section, ready):
    """Open another settings page inside the loaded window, as a click in the menu does."""
    await page.js(f"history.pushState(null, '', '/settings/{section}'); window.dispatchEvent(new PopStateEvent('popstate'))")
    await page.until(f"document.querySelector('.settings')?.dataset.section === '{section}' && {ready}", f"the page {section}")


async def settings_checks(env, results, theme):
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    lib.STUB["settings"].pop("coders", None)
    STATE["puts"].clear()
    await env.open(theme, hash=HASH)
    await page.until("!!document.querySelector('.cd-tool[data-tool=codex]')", "the tools")
    states = await page.js("[...document.querySelectorAll('.cd-tool')].map(e => e.dataset.tool + ':' + e.dataset.state)")
    results[f"{t}: each tool is listed with its state, Codex among them with its version"] = states == ["claude:installed", "agy:not_installed", "opencode:not_supported", "codex:installed"] and await page.js("document.querySelector('.cd-tool[data-tool=codex] [data-fact=version]').textContent") == "codex-cli 0.1.0"
    results[f"{t}: an installed tool shows its version and path"] = await page.js("(() => { const e = document.querySelector('.cd-tool[data-tool=claude]'); return [e.querySelector('[data-fact=version]').textContent, e.querySelector('[data-fact=path]').textContent]; })()") == ["2.1.332 (Claude Code)", "/home/me/.local/bin/claude"]
    link = await page.js("(() => { const a = document.querySelector('.cd-tool[data-tool=agy] [data-fact=link]'); return [a.href, a.rel, a.target]; })()")
    results[f"{t}: a tool that is not installed shows the link to install it, and KAgent never installs it"] = link[0] == "https://antigravity.google/" and "noopener" in link[1] and "never installs" in await page.js("document.querySelector('.cd-tool[data-tool=agy]').textContent")
    results[f"{t}: a version that is not supported says which option is missing"] = "its help does not print --format" in await page.js("document.querySelector('.cd-tool[data-tool=opencode] [data-fact=reason]').textContent")
    results[f"{t}: only an installed tool has Check and Test"] = await page.js("[...document.querySelectorAll('.cd-tool')].map(e => e.querySelectorAll('.cd-test button').length)") == [2, 0, 0, 2]
    profiles = await page.js("[...document.querySelectorAll('.cd-profiles tbody tr')].map(r => r.dataset.profile)")
    results[f"{t}: the shipped profiles are listed (plan and edit of each tool), then the owner's"] = profiles == [p["name"] for p in PROFILES + OWNER]
    text = (await page.js("document.querySelector('main, .settings-page, body').innerText")).lower()
    results[f"{t}: no control on the page skips a tool's permission checks"] = not any(w in text for w in ("dangerously", "skip permission", "bypass"))
    await page.shot(f"settings-{theme}")
    # Check and Test
    await page.click_when("button[aria-label=\"Check Claude Code\"]", "button[aria-label=\"Check Claude Code\"]")
    await page.until("!!document.querySelector('.cd-result')", "the check")
    shown = await page.js("document.querySelector('.cd-result').textContent")
    results[f"{t}: Check posts the probe (run false) and shows what it found"] = 'POST /api/coders/test {"tool": "claude", "run": false}' in calls() and "2.1.332" in shown
    STATE["test"] = {"tool": "claude", "installed": True, "ok": False, "seconds": 2, "error": "the tool exited at once: Error: not logged in"}
    await page.click_when("button[aria-label=\"Test Claude Code\"]", "button[aria-label=\"Test Claude Code\"]")
    await page.until("!!document.querySelector('.cd-result[data-ok=false]')", "the failing test")
    results[f"{t}: Test posts run true; a failure says which step failed and why"] = 'POST /api/coders/test {"tool": "claude", "run": true}' in calls() and "not logged in" in await page.js("document.querySelector('.cd-result').textContent")
    STATE["test"] = {"tool": "claude", "installed": True, "version": "2.1.332 (Claude Code)", "ok": True, "seconds": 7, "reply": "OK"}
    await page.click_when("button[aria-label=\"Test Claude Code\"]", "button[aria-label=\"Test Claude Code\"]")
    await page.until("!!document.querySelector('.cd-result[data-ok=true]')", "the passing test")
    results[f"{t}: a passing Test shows the answer and its time"] = "It answered" in await page.js("document.querySelector('.cd-result').textContent") and "7 s" in await page.js("document.querySelector('.cd-result').textContent")
    # the limits
    await goto(page, "coder-limits", "!!document.querySelector('input[aria-label=\"Time limit in minutes\"]')")
    save = "[...document.querySelectorAll('form.ui-form button')].find(b => b.textContent === 'Save')"
    results[f"{t}: Save is off until something changes"] = await page.js(f"{save}.disabled")
    await page.js("(() => { const i = document.querySelector('input[aria-label=\"Time limit in minutes\"]'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, '5000'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    results[f"{t}: a time limit out of range keeps Save off and says so"] = await page.js(f"{save}.disabled") and "whole numbers" in await page.js("document.querySelector('.ui-inline-bad').textContent")
    await page.js("(() => { const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; let i = document.querySelector('input[aria-label=\"Time limit in minutes\"]'); set.call(i, '90'); i.dispatchEvent(new Event('input', {bubbles: true})); i = document.querySelector('input[aria-label=\"Claude Code binary\"]'); set.call(i, 'claude'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    results[f"{t}: a binary that is not an absolute path keeps Save off"] = await page.js(f"{save}.disabled")
    await page.js("(() => { const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; const i = document.querySelector('input[aria-label=\"Claude Code binary\"]'); set.call(i, '/opt/claude'); i.dispatchEvent(new Event('input', {bubbles: true})); })()")
    await page.until(f"!{save}.disabled", "Save is on")
    await page.js(f"{save}.click()")
    await asyncio.sleep(0.5)
    sent = STATE["puts"][-1] if STATE["puts"] else {}
    results[f"{t}: Save puts the section (limit, cap, default profile, binaries)"] = sent.get("timeoutMin") == 90 and sent.get("claudeBinary") == "/opt/claude" and sent.get("launchesPerMinute") == 6 and sent.get("defaultProfile") == "claude-edit" and sent.get("codexBinary") == ""
    await page.shot(f"settings-saved-{theme}")


SET = "(sel, v) => { const i = document.querySelector(sel); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, v); i.dispatchEvent(new Event('input', {bubbles: true})); }"


async def fill(page, sel, value):
    await page.js(f"({SET})({json.dumps(sel)}, {json.dumps(value)})")


async def profile_checks(env, results, theme):
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    STATE["profile_calls"].clear()
    await env.open(theme, hash=HASH)
    await page.until("!!document.querySelector('.cd-profiles tbody tr')", "the profiles")
    acts = await page.js("Object.fromEntries([...document.querySelectorAll('.cd-profiles tbody tr')].map(r => [r.dataset.profile, [...r.querySelectorAll('.cd-actions button')].map(b => b.textContent)]))")
    results[f"{t}: a shipped profile can only be duplicated, the owner's can be edited, duplicated and deleted"] = acts["claude-edit"] == ["Duplicate"] and acts["codex-careful"] == ["Edit", "Duplicate", "Delete"]
    results[f"{t}: the owner's profiles are marked and a file that is not valid is listed with its reason"] = await page.js("document.querySelector('tr[data-profile=codex-careful] .ui-badge').textContent") == "yours" and "unknown field `flagz`" in await page.js("document.querySelector('[data-invalid=\"typo.json\"]').textContent")
    # duplicate a shipped profile
    await page.click_when("button[aria-label=\"Duplicate claude-edit\"]", "button[aria-label=\"Duplicate claude-edit\"]")
    await page.until("!!document.querySelector('form.cd-editor')", "the editor")
    form = await page.js("(() => { const f = document.querySelector('form.cd-editor'); return [f.querySelector('input[aria-label=\"Profile name\"]').value, f.querySelector('input[name=cd-tool]:checked').value, f.querySelector('input[name=cd-mode]:checked').value, f.querySelector('input[aria-label=\"Profile description\"]').value.startsWith('Claude Code'), !f.querySelector('button.primary').disabled]; })()")
    results[f"{t}: Duplicate fills the form with the shipped profile under a new name"] = form == ["claude-edit-copy", "claude", "edit", True, True]
    await page.shot(f"editor-copy-{theme}")
    await page.click_text_when("form.cd-editor", "button", "Cancel", "the Cancel button")
    await page.until("!document.querySelector('form.cd-editor')", "the editor closes")
    # new profile: only the fixed parts of each tool can be chosen
    await page.click_text_when("", "button", "New profile", "the New profile button")
    await page.until("!!document.querySelector('form.cd-editor')", "the new form")
    fixed = await page.js("(() => { const f = document.querySelector('form.cd-editor'); return [[...f.querySelectorAll('[data-fixed=flags] input')].map(i => i.dataset.flag + ':' + i.type), [...f.querySelectorAll('[data-fixed=env] input')].map(i => i.dataset.env + ':' + i.type), f.querySelectorAll('[data-fixed] input[type=text]').length]; })()")
    results[f"{t}: for Codex the flags and the environment names are the fixed table, as checkboxes, with no text box"] = fixed == [["--skip-git-repo-check:checkbox", "--ephemeral:checkbox"], ["CODEX_CA_CERTIFICATE:checkbox", "RUST_LOG:checkbox"], 0]
    await page.click_when("form.cd-editor input[name=cd-tool][value=claude]", "form.cd-editor input[name=cd-tool][value=claude]")
    claude = await page.js("[...document.querySelectorAll('form.cd-editor [data-fixed=flags] input')].map(i => i.dataset.flag + ':' + i.type + ':' + i.value)")
    results[f"{t}: for Claude Code the effort is one of five listed values and there is no environment name"] = claude[:2] == ["--effort:radio:", "--effort:radio:low"] and claude[-1] == "--strict-mcp-config:checkbox:on" and "None." in await page.js("document.querySelector('form.cd-editor [data-fixed=env]').textContent")
    await page.click_when("form.cd-editor input[name=cd-tool][value=opencode]", "form.cd-editor input[name=cd-tool][value=opencode]")
    results[f"{t}: OpenCode has no flag a profile may carry"] = "None: this tool has no flag" in await page.js("document.querySelector('form.cd-editor [data-fixed=flags]').textContent")
    await page.click_when("form.cd-editor input[name=cd-tool][value=codex]", "form.cd-editor input[name=cd-tool][value=codex]")
    # validation and save
    save = "document.querySelector('form.cd-editor button.primary')"
    await fill(page, "form.cd-editor input[aria-label='Profile name']", "Bad Name")
    await fill(page, "form.cd-editor input[aria-label='Profile description']", "Careful Codex")
    results[f"{t}: a name that is not lower case letters, digits and hyphens keeps Save off and says so"] = await page.js(f"{save}.disabled") and "lower case" in await page.js("document.querySelector('form.cd-editor .ui-inline-bad').textContent")
    await fill(page, "form.cd-editor input[aria-label='Profile name']", "codex-new")
    await fill(page, "form.cd-editor input[aria-label='Profile model']", "-c")
    results[f"{t}: a model that could be read as a flag keeps Save off"] = await page.js(f"{save}.disabled")
    await fill(page, "form.cd-editor input[aria-label='Profile model']", "gpt-5.1")
    await page.click_when("form.cd-editor input[data-flag=\"--ephemeral\"]", "form.cd-editor input[data-flag=\"--ephemeral\"]")
    await page.click_when("form.cd-editor input[data-env=RUST_LOG]", "form.cd-editor input[data-env=RUST_LOG]")
    await page.click_when("form.cd-editor input[name=cd-mode][value=plan]", "form.cd-editor input[name=cd-mode][value=plan]")
    results[f"{t}: skipping the tool's checks is off in plan mode"] = await page.js("document.querySelector('form.cd-editor input[data-skip=on]').disabled")
    await page.click_when("form.cd-editor input[name=cd-mode][value=edit]", "form.cd-editor input[name=cd-mode][value=edit]")
    await page.shot(f"editor-new-{theme}")
    await page.js(f"{save}.click()")
    await page.until("!document.querySelector('form.cd-editor')", "saved")
    sent = [c for c in STATE["profile_calls"] if c[0] == "PUT"]
    results[f"{t}: Save puts the profile with the chosen fixed parts and nothing else"] = sent and sent[-1] == ("PUT", "codex-new", {"description": "Careful Codex", "tool": "codex", "mode": "edit", "model": "gpt-5.1", "flags": [{"flag": "--ephemeral"}], "env": ["RUST_LOG"], "skipPermissions": False})
    # skipping the checks needs the sentence
    await page.click_text_when("", "button", "New profile", "the New profile button")
    await page.until("!!document.querySelector('form.cd-editor')", "the form for skip")
    await fill(page, "form.cd-editor input[aria-label='Profile name']", "codex-yolo")
    await fill(page, "form.cd-editor input[aria-label='Profile description']", "No checks")
    await page.click_when("form.cd-editor input[data-skip=on]", "form.cd-editor input[data-skip=on]")
    results[f"{t}: skipping the checks shows the sentence to type and keeps Save off until it is typed"] = SENTENCE in await page.js("document.querySelector('form.cd-editor .cd-skip').textContent") and await page.js(f"{save}.disabled")
    await fill(page, "form.cd-editor input[aria-label='Confirmation sentence']", SENTENCE)
    await page.until(f"!{save}.disabled", "the sentence is typed")
    await page.js(f"{save}.click()")
    await page.until("!document.querySelector('form.cd-editor')", "saved with skip")
    last = [c for c in STATE["profile_calls"] if c[0] == "PUT"][-1]
    results[f"{t}: the skip profile is put with its confirmation sentence"] = last[1] == "codex-yolo" and last[2]["skipPermissions"] is True and last[2]["confirmSkip"] == SENTENCE
    # edit and rename; a rename the daemon refuses shows where the profile is used
    await page.click_when("button[aria-label=\"Edit codex-used\"]", "button[aria-label=\"Edit codex-used\"]")
    await page.until("!!document.querySelector('form.cd-editor')", "the edit form")
    await fill(page, "form.cd-editor input[aria-label='Profile name']", "codex-renamed")
    await page.js(f"{save}.click()")
    await page.until("!!document.querySelector('[data-error=profile]')", "the refusal")
    results[f"{t}: a rename that is refused says where the profile is used, and the form stays open"] = "used by the own workflow mine" in await page.js("document.querySelector('[data-error=profile]').textContent") and await page.js("!!document.querySelector('form.cd-editor')")
    await page.shot(f"editor-refused-{theme}")
    results[f"{t}: the rename was put under the old name with the new one in rename"] = [c for c in STATE["profile_calls"] if c[1] == "codex-used"][-1][2]["rename"] == "codex-renamed"
    await page.click_text_when("form.cd-editor", "button", "Cancel", "the Cancel button")
    # delete: two clicks; one the daemon refuses
    await page.click_when("button[aria-label=\"Delete codex-used\"]", "button[aria-label=\"Delete codex-used\"]")
    armed = await page.js("document.querySelector('button[aria-label=\"Delete codex-used\"]').textContent")
    await page.click_when("button[aria-label=\"Delete codex-used\"]", "button[aria-label=\"Delete codex-used\"]")
    await page.until("!!document.querySelector('[data-error=delete]')", "the delete refusal")
    results[f"{t}: Delete asks twice, and a profile that is used is refused with where"] = armed == "Really delete" and "used by the own workflow mine" in await page.js("document.querySelector('[data-error=delete]').textContent")
    n = len([c for c in STATE["profile_calls"] if c[0] == "DELETE"])
    await page.click_when("button[aria-label=\"Delete codex-careful\"]", "button[aria-label=\"Delete codex-careful\"]")
    await page.click_when("button[aria-label=\"Delete codex-careful\"]", "button[aria-label=\"Delete codex-careful\"]")
    await asyncio.sleep(0.4)
    results[f"{t}: Delete of a profile nothing names is sent"] = len([c for c in STATE["profile_calls"] if c[0] == "DELETE"]) == n + 1 and STATE["profile_calls"][-1][:2] == ("DELETE", "codex-careful")
    results[f"{t}: no Delete or Edit exists for a shipped profile"] = await page.js("document.querySelectorAll('tr[data-source=builtin] button[aria-label^=Delete], tr[data-source=builtin] button[aria-label^=Edit]').length") == 0


async def narrow_checks(env, results, theme):
    page = env.page
    t = f"700x500 {theme}"
    await env.size(700, 500)
    await env.open(theme, hash=HASH)
    await page.until("!!document.querySelector('.cd-tool[data-tool=codex]')", "the tools at 700x500")
    await lib.in_themes(page, results, f"{t}: the page does not scroll sideways", "document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"settings-narrow-{theme}")
    await page.click_text_when("", "button", "New profile", "the New profile button")
    await page.until("!!document.querySelector('form.cd-editor')", "the editor at 700x500")
    await lib.in_themes(page, results, f"{t}: the editor does not scroll sideways either", "document.documentElement.scrollWidth <= innerWidth && document.querySelector('form.cd-editor').scrollWidth <= document.querySelector('form.cd-editor').clientWidth + 1")
    await page.shot(f"editor-narrow-{theme}")


async def research_checks(env, results, theme):
    """Machine research (coders.md section 14): the switch and the day's cap, the owner's only; dark and light at 1200 and 360 px."""
    page = env.page
    for w, h in ((1200, 820), (360, 740)):
        t = f"{w}x{h} {theme} research"
        await env.size(w, h)
        lib.STUB["settings"].pop("coders", None)
        STATE["puts"].clear()
        await env.open(theme, hash=REVIEW)
        await page.until("!!document.querySelector('.cd-research')", "the research card")
        card = "document.querySelector('.cd-research').closest('section, .ui-group, .group-card') || document.querySelector('.cd-research')"
        text = await page.js(f"({card}).textContent")
        results[f"{t}: the card says it reads through KAgent's read-only tools, changes nothing, and that its reads go to Anthropic"] = all(s in text for s in ("read-only tools", "changes nothing", "goes to Anthropic", "each with your card"))
        results[f"{t}: research is on and 10 a day by default"] = await page.js("document.querySelector('.cd-research').dataset.on === 'true' && document.querySelector('input[aria-label=\"Research runs a day\"]').value === '10'")
        await lib.in_themes(page, results, f"{t}: the page does not scroll sideways", "document.documentElement.scrollWidth <= innerWidth")
        await page.js("document.querySelector('.cd-research').scrollIntoView({block: 'center'})")
        await page.shot(f"research-{theme}-{w}")
        await page.js(f"({SET})('input[aria-label=\"Research runs a day\"]', '0')")
        results[f"{t}: a cap out of range keeps its Save off"] = await page.js("document.querySelector('button[aria-label=\"Save research runs a day\"]').disabled")
        await page.js(f"({SET})('input[aria-label=\"Research runs a day\"]', '3')")
        await page.until("!document.querySelector('button[aria-label=\"Save research runs a day\"]').disabled", "Save is on")
        await page.click_when("button[aria-label=\"Save research runs a day\"]", "button[aria-label=\"Save research runs a day\"]")
        await asyncio.sleep(0.4)
        results[f"{t}: Save puts researchPerDay in the coders section"] = bool(STATE["puts"]) and STATE["puts"][-1].get("researchPerDay") == 3
        await page.click_when(".cd-research [role=switch], .cd-research input[type=checkbox], .cd-research button[aria-label=\"Machine research\"]", ".cd-research [role=switch], .cd-research input[type=checkbox], .cd-research button[aria-label=\"Machine research\"]")
        await asyncio.sleep(0.4)
        results[f"{t}: the switch puts research false"] = any(p.get("research") is False for p in STATE["puts"])
        await goto(page, "ticket-plans", "!!document.querySelector('input[aria-label=\"Model for plans\"]')")
        # A name of this pass's own: the stand-in keeps what an earlier pass saved, and a name already saved leaves Save off.
        named = f"opus-{theme}-{w}"
        await page.js(f"({SET})('input[aria-label=\"Model for plans\"]', '{named}')")
        await page.until("!document.querySelector('button[aria-label=\"Save the models\"]').disabled", "Save the models is on")
        await page.click_when("button[aria-label=\"Save the models\"]", "button[aria-label=\"Save the models\"]")
        await asyncio.sleep(0.4)
        results[f"{t}: Save puts the model for plans in the desk section"] = STATE["puts"][-1] == {"planModel": named}
        STATE["paused"] = False
        queue = "document.querySelector('.desk-queue')"
        await page.until(f"!!{queue}?.querySelector('li')", "the queue")
        results[f"{t}: the queue lists what waits and why, the title as text"] = await page.js(f"{queue}.querySelector('li').textContent") == "KA-3 Add a parser test <img src=x> (queued: 10 plans today are used)" and not await page.js(f"!!{queue}.querySelector('img')")
        button = f"{queue}.querySelector('button')"
        await page.js(f"{button}.focus()")
        await page.key("Enter", "Enter", 13, text="\r")
        await page.until(f"{button}.textContent === 'Resume'", "paused")
        results[f"{t}: Pause pauses and the card says why"] = "POST /api/desk/pause" in lib.CALLS and "Paused: you pressed Pause" in await page.js(f"{queue}.textContent")
        await page.js(f"{button}.click()")
        await page.until(f"{button}.textContent === 'Pause'", "running again")
        results[f"{t}: Resume starts the queue again"] = "POST /api/desk/resume" in lib.CALLS
        results[f"{t}: the queue does not make the page scroll sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth")


COMMAND = {"id": "u1", "role": "user", "content": "use Claude Code to add a unit test for the parser"}
CALL = {"id": "a1", "role": "assistant", "content": "", "toolCalls": [{"id": "call1", "name": "coder_run", "input": {"description": "Add a parser test", "prompt": "add a test"}}]}
RESULT = {"id": "t1", "role": "tool", "toolCallId": "call1", "toolName": "coder_run", "content": json.dumps({"agentId": "c1", "status": "running", "title": "Add a parser test", "profile": "claude-edit"})}
SESSIONS = {"s1": {"title": "Parser tests", "updatedAt": "2026-11-28T09:00:00Z"},
            "c1": {"title": "Add a parser test", "updatedAt": "2026-11-28T07:00:00Z", "origin": "subagent", "parent": "s1", "coder": {"tool": "claude", "sessionId": None, "profile": "claude-edit", "project": "/home/me/code/kagent"}}}
MESSAGES = {"s1": [COMMAND, CALL, RESULT], "c1": [{"id": "m1", "role": "user", "content": "Your job:\nadd a test"}, {"id": "m2", "role": "assistant", "content": "I will read the parser first."}]}
DETAIL = {"c1": {"child": {"id": "c1", "title": "Add a parser test", "profile": "claude-edit", "status": "running", "startedAt": NOW, "tool": "claude"}, "job": "Add a parser test", "todo": [], "transcript": []}}


def child(status="running", **kw):
    return {"id": "c1", "title": "Add a parser test", "profile": "claude-edit", "tool": "claude", "startedAt": NOW, "status": status, **kw}


async def emit(page, ev):
    await page.js(f"window.__emit({json.dumps(ev)})")
    await asyncio.sleep(0.15)


async def card_checks(env, results, theme):
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    await env.open(theme, sessions=SESSIONS, messages=MESSAGES, details=json.loads(json.dumps(DETAIL)))
    await emit(page, {"type": "subagentUpdated", "sessionId": "s1", "child": child(), "status": "running"})
    await page.until("!!document.querySelector('.agent-card[data-child=c1]')", "the card")
    results[f"{t}: a coder_run call shows a card with its profile and says it is a coding agent"] = await page.js("(() => { const c = document.querySelector('.agent-card[data-child=c1]'); return [c.querySelector('.agent-profile').textContent, !!c.querySelector('.agent-tool')]; })()") == ["claude-edit", True]
    await emit(page, {"type": "subagentUpdated", "sessionId": "s1", "status": "running", "child": child(lastAction={"tool": "Edit", "summary": "Edit: src/parser.rs", "status": "running", "at": NOW}, files=[{"path": "/p/src/parser.rs", "changed": True}, {"path": "/p/src/lib.rs", "changed": False}], tail=["I will read the parser first.", "Now adding the test."])})
    await page.until("!!document.querySelector('.agent-card[data-child=c1] .coder-tail li')", "the live part")
    live = await page.js("(() => { const c = document.querySelector('.agent-card[data-child=c1] .coder-live'); return [c.querySelector('.agent-doing').textContent, c.querySelector('.coder-files').textContent, [...c.querySelectorAll('.coder-tail li')].map(l => l.textContent)]; })()")
    results[f"{t}: a running coder shows its current action, the files it touched and the tail of its messages"] = live == ["Doing: Edit: src/parser.rs", "2 files: edited parser.rs, read lib.rs", ["I will read the parser first.", "Now adding the test."]]
    await page.shot(f"card-running-{theme}")
    await emit(page, {"type": "subagentUpdated", "sessionId": "s1", "status": "running", "child": child(lastAction={"tool": "Bash", "summary": "Bash: cargo test", "status": "running", "at": NOW}, tail=["Now adding the test.", "Running the tests."])})
    await page.until("document.querySelector('.agent-card[data-child=c1] .agent-doing').textContent.includes('cargo test')", "the card follows the stream")
    results[f"{t}: the card follows subagentUpdated (action and tail move on)"] = await page.js("[...document.querySelectorAll('.agent-card[data-child=c1] .coder-tail li')].map(l => l.textContent)") == ["Now adding the test.", "Running the tests."]
    # Stop on the card
    await page.click_when(".agent-card[data-child=c1] button.agent-stop", ".agent-card[data-child=c1] button.agent-stop")
    await asyncio.sleep(0.3)
    results[f"{t}: Stop on the card posts the stop of the run"] = "POST /api/sessions/s1/subagents/c1/stop" in calls()
    # the end
    await emit(page, {"type": "subagentUpdated", "sessionId": "s1", "status": "done", "child": child("done", endedAt="2026-11-28T10:01:00Z")})
    await page.until("document.querySelector('.agent-card[data-child=c1]').dataset.status === 'done'", "done")
    results[f"{t}: when it ended the live part and Stop are gone"] = await page.js("!document.querySelector('.agent-card[data-child=c1] .coder-live') && !document.querySelector('.agent-card[data-child=c1] button.agent-stop')")
    await page.shot(f"card-done-{theme}")
    # the session of the run: read-only, and the box under the transcript says a coder cannot be told
    await page.click_when(".agent-card[data-child=c1] .agent-open", ".agent-card[data-child=c1] .agent-open")
    await asyncio.sleep(0.5)
    await env.open(theme, sessions=SESSIONS, messages=MESSAGES, details=json.loads(json.dumps(DETAIL)), hash="")
    await page.js("window.location.hash = window.location.hash + '&session=c1'")


async def pane_checks(env, results, theme):
    page = env.page
    t = f"1200x820 {theme}"
    await env.open(theme, sessions=SESSIONS, messages=MESSAGES, details=json.loads(json.dumps(DETAIL)))
    await emit(page, {"type": "subagentUpdated", "sessionId": "s1", "status": "running", "child": child(lastAction={"tool": "Edit", "summary": "Edit: src/parser.rs", "status": "running", "at": NOW}, tail=["Now adding the test."])})
    await page.until("!!document.querySelector('.work-capsule')", "the capsule")
    await page.click(".work-capsule")
    await page.until("!!document.querySelector('.agent-row[data-child=c1]')", "the row")
    results[f"{t}: the Agents section shows the tail of a running coder under its line"] = await page.js("[...document.querySelectorAll('.agent-row[data-child=c1] .coder-tail li')].map(l => l.textContent)") == ["Now adding the test."]
    await page.click_when(".agent-row[data-child=c1] .work-line-main", ".agent-row[data-child=c1] .work-line-main")
    await page.until("!!document.querySelector('form.worker-tell')", "the worker pane")
    off = await page.js("(() => { const t = document.querySelector('form.worker-tell textarea'); return [t.disabled, t.placeholder, [...document.querySelectorAll('form.worker-tell button')].every(b => b.disabled)]; })()")
    results[f"{t}: a coding agent cannot be told or interrupted: the box is off and says why"] = off[0] is True and "cannot be told something while it works" in off[1] and off[2] is True
    await page.shot(f"worker-pane-{theme}")


def board_state():
    task = {"id": "T1", "title": "Add the test", "description": "d", "doneWhen": ["it passes"], "dependsOn": [], "files": [], "ticket": None, "kaTicket": None, "state": "implementing", "round": 1, "extraRounds": 0, "accepted": False,
            "error": "", "rounds": [], "workers": [{"role": "implementer", "session": "cw1", "round": 1, "startedAt": NOW, "endedAt": None}], "progress": [], "changedFiles": [], "startedAt": NOW, "endedAt": None}
    steps = [{"id": "build", "role": "implementer", "worker": {"kind": "coder", "profile": "claude-edit"}, "model": None, "gate": None},
             {"id": "review", "role": "reviewer", "worker": {"kind": "subagent", "profile": "reviewer"}, "model": None, "gate": None},
             {"id": "wrap", "role": "orchestrator", "worker": None, "model": None, "gate": None}]
    run = {"id": "run_cc1", "title": "Add a parser test", "workflow": "implement-review-coder", "project": "/home/me/code/kagent", "state": "working", "reason": "", "ticket": None, "goal": "Add a parser test", "originSession": None,
           "definition": {"name": "implement-review-coder", "description": "d", "steps": steps}, "runSession": "rs1", "planSummary": "One task.", "tasks": [task], "questions": [], "messages": [], "plannerSession": None, "rejections": 0, "report": "",
           "createdAt": NOW, "updatedAt": NOW}
    return run


async def board_checks(env, results, theme):
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    wf = [{"name": "implement-review-coder", "description": "Claude Code implements, a subagent reviews.", "shipped": True, "steps": board_state()["definition"]["steps"]}]
    children = {"rs1": [{"id": "cw1", "title": "Implement T1: Add the test", "profile": "claude-edit", "tool": "claude", "status": "running", "startedAt": NOW,
                         "lastAction": {"tool": "Edit", "summary": "Edit: src/parser.rs", "status": "running", "at": NOW}, "files": [{"path": "/p/src/parser.rs", "changed": True}], "tail": ["Reading the parser."]}]}
    await env.open(theme, runs=[board_state()], workflows=wf, run_children=children, hash="&view=runs")
    await page.until("!!document.querySelector('.rn-tree button, .rn-left button')", "the board")
    await page.js("(document.querySelector('.rn-run, .rn-left [data-run]') || document.querySelector('.rn-left button')).click()")
    await page.until("!!document.querySelector('.rn-worker[data-coder=claude]')", "the coder worker card")
    card = await page.js("(() => { const w = document.querySelector('.rn-worker[data-coder=claude]'); return [w.querySelector('.rn-agent-title').textContent, w.querySelector('.rn-agent-word').textContent, w.querySelector('.agent-doing').textContent, w.querySelector('.coder-files').textContent, [...w.querySelectorAll('.coder-tail li')].map(l => l.textContent)]; })()")
    results[f"{t}: the board's worker card of a coder shows its tool, current action, files and the tail of its messages"] = card == ["Implement T1", "claude", "Doing: Edit: src/parser.rs", "1 file: edited parser.rs", ["Reading the parser."]]
    await emit(page, {"type": "subagentUpdated", "sessionId": "rs1", "status": "running", "child": {"id": "cw1", "title": "Implement T1: Add the test", "profile": "claude-edit", "tool": "claude", "status": "running", "startedAt": NOW,
                      "lastAction": {"tool": "Bash", "summary": "Bash: cargo test", "status": "running", "at": NOW}, "files": [{"path": "/p/src/parser.rs", "changed": True}], "tail": ["Reading the parser.", "Running the tests."]}})
    await page.until("document.querySelector('.rn-worker .agent-doing').textContent.includes('cargo test')", "the card follows the stream")
    results[f"{t}: the worker card follows the stream (a new action and a longer tail)"] = await page.js("[...document.querySelectorAll('.rn-worker .coder-tail li')].map(l => l.textContent)") == ["Reading the parser.", "Running the tests."]
    await page.shot(f"board-coder-{theme}")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent.trim() === 'Stop run').click()")
    await asyncio.sleep(0.4)
    results[f"{t}: Stop on the run is posted (the coder ends with it)"] = any(c.startswith("POST /api/runs/run_cc1/stop") for c in calls())


async def main():
    results = {}
    async with Env("kagent-coders", tempfile.gettempdir() + "/kagent-v003-coders-shots", settle=True) as env:
        # Once, in the dark theme: what depends on the theme is measured in both by lib.in_themes (factory.md section 11.6).
        await settings_checks(env, results, "dark")
        await profile_checks(env, results, "dark")
        await narrow_checks(env, results, "dark")
        await research_checks(env, results, "dark")
        await history.history_checks(env, results, "dark", LIMITS, STATE)
        await history.header_checks(env, results, "dark", STATE, SESSIONS, MESSAGES, DETAIL)
        await review.header_checks(env, results, "dark", SESSIONS, MESSAGES, DETAIL)
        await review.settings_checks(env, results, "dark", LIMITS, STATE)
        await card_checks(env, results, "dark")
        await pane_checks(env, results, "dark")
        await board_checks(env, results, "dark")
        # The refusals the suite asks for on purpose (a profile that is used: 409) are logged by the browser as failed loads.
        errors = [e for e in env.page.errors if not ('status of 409' in e and ('/api/coders/codex-used' in e or '/api/coders/terminal' in e))]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
