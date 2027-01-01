# gate-needs: python 3.12
"""The checks of a definition and the approvals on Settings -> Workflows (workflows.md section 16), a part of test-workflows-web.py: the
detail's table of checks, the form's Checks card (one argument per line, folder, limit, Required, variables), the daemon's sentence under the
check it names, the list of approved commands with Revoke and its confirm; dark, light, 700 px. The mock's routes are added here."""
import asyncio, json

import picker_web_lib as lib
from picker_web_lib import calls

APPROVALS = []
SANDBOX = {}
SANDBOX_FAIL = {"message": None}
HOSTILE_NAME = "<img src=x onerror=window.__pwned=1>"


def reset_approvals():
    APPROVALS.clear()
    APPROVALS.extend([
        {"id": "ca_111111111111", "project": "/home/me/code/kagent", "hash": "1" * 64, "name": "unit tests", "argv": ["cargo", "test", "--workspace"], "cwd": None, "timeout": 900, "env": [], "files": [], "approvedAt": "2026-12-01T08:00:00Z", "terms": {"mode": "unsandboxed"}, "legacy": True},
        {"id": "ca_222222222222", "project": "/home/me/code/web-ui", "hash": "2" * 64, "name": HOSTILE_NAME, "argv": ["sh", "-c", "npm test 'a b'"], "cwd": "web", "timeout": 600, "env": ["SSH_AUTH_SOCK"], "files": [], "approvedAt": "2026-12-02T08:00:00Z", "terms": {"mode": "sandboxed", "grants": ["/home/me/.nvm"], "network": True}, "legacy": False},
    ])
    SANDBOX.clear()
    SANDBOX.update({
        "state": {"available": True, "tool": "bubblewrap", "version": "0.11.1", "scope": True, "reason": ""},
        "projects": [
            {"project": "/home/me/code/kagent", "mode": "unsandboxed", "grants": [], "network": [], "setAt": None, "set": False, "legacy": True},
            {"project": "/home/me/code/web-ui", "mode": "sandboxed", "grants": ["/home/me/.nvm"], "network": ["2" * 64], "setAt": "2026-12-02T08:00:00Z", "set": True, "legacy": False},
        ],
        "deny": ["/home/me/.ssh"], "home": "/home/me", "limits": {"memoryMb": 8192, "tasksMax": 4096, "tmpMb": 1024},
        "protects": "A sandboxed check cannot read your home folder.", "notProtected": "Workers themselves are not sandboxed.",
    })
    SANDBOX_FAIL["message"] = None


def route(method, path, body):
    if path == "/api/checks/sandbox" and method == "GET":
        return 200, SANDBOX
    if path == "/api/checks/sandbox" and method == "PUT":
        lib.CALLS.append(f"PUT {path} {json.dumps(body)}")
        if SANDBOX_FAIL["message"]:
            return 400, {"error": {"code": "bad_request", "message": SANDBOX_FAIL["message"]}}
        row = dict(body, setAt="2026-12-04T20:00:00Z", set=True, legacy=False)
        SANDBOX["projects"] = [row if p["project"] == body["project"] else p for p in SANDBOX["projects"]]
        return 200, row
    if path == "/api/checks/approvals" and method == "GET":
        return 200, {"approvals": APPROVALS}
    if path.startswith("/api/checks/approvals/") and method == "DELETE":
        lib.CALLS.append(f"DELETE {path}")
        aid = path.rsplit("/", 1)[1]
        if not any(a["id"] == aid for a in APPROVALS):
            return 404, {"error": {"code": "not_found", "message": f"no approval '{aid}'"}}
        APPROVALS[:] = [a for a in APPROVALS if a["id"] != aid]
        return 200, {}
    return None


lib.ROUTES.insert(0, route)
CHECKS = [{"name": "unit tests", "argv": ["cargo", "test", "--workspace"], "timeout": 900}, {"name": "lint", "argv": ["sh", "-c", "npm run lint"], "cwd": "web", "timeout": 600, "required": False, "env": ["SSH_AUTH_SOCK"]}]


async def goto(page, section, ready):
    """Open another settings page inside the loaded window, as a click in the menu does: the mock keeps what was saved."""
    await page.js(f"history.pushState(null, '', '/settings/{section}'); window.dispatchEvent(new PopStateEvent('popstate'))")
    await page.until(f"document.querySelector('.settings')?.dataset.section === '{section}' && {ready}", f"the page {section}")


async def checks_checks(env, results, theme, S, fresh, put, click, pick, HASH):
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    fresh()
    reset_approvals()
    S["defs"]["nightly-check"][0]["checks"] = json.loads(json.dumps(CHECKS))
    await env.open(theme, hash=HASH)
    await page.until("document.querySelectorAll('.pv-nav-item').length >= 4", "the list")
    await pick(page, "nightly-check")
    await page.until("!!document.querySelector('table[aria-label=Checks]')", "the checks table")
    rows = await page.js("[...document.querySelectorAll('table[aria-label=Checks] tbody tr')].map(r => [...r.children].map(c => c.textContent.trim()).join('|'))")
    results[f"{t}: the detail lists the checks with the command verbatim"] = rows == ["unit tests|cargo test --workspace|the task's|900 s|required", "lint|sh -c 'npm run lint'also gets SSH_AUTH_SOCK|web|600 s|informational"]
    # The approvals: every command verbatim, a name that is markup shown as text, Revoke asks first.
    await goto(page, "workflow-publish", "!!document.querySelector('.wf-approvals')")
    await page.until("document.querySelectorAll('.wf-approval-list li').length === 2", "the approvals")
    ap = await page.js("[...document.querySelectorAll('.wf-approval-list li')].map(l => l.dataset.approval + '|' + l.querySelector('.wf-approval-argv').textContent)")
    results[f"{t}: the approvals list each command and project"] = ap == ["ca_111111111111|cargo test --workspace", "ca_222222222222|sh -c 'npm test '\\''a b'\\'''"] and "/home/me/code/web-ui" in await page.js("document.querySelector('.wf-approvals').textContent")
    results[f"{t}: a name from the file is text, never markup"] = await page.js("window.__pwned === undefined && document.querySelectorAll('.wf-approvals img').length === 0")
    terms = await page.js("[...document.querySelectorAll('.wf-approval-terms')].map(d => d.textContent.trim())")
    results[f"{t}: each approval says how it runs"] = terms == ["Approved before the sandbox existed: runs without a sandbox, as you", "Runs in a sandbox with network, reading /home/me/.nvm"]
    await page.shot(f"checks-detail-{theme}")
    await goto(page, "workflow-sandbox", "!!document.querySelector('.wf-sandbox')")
    await sandbox_checks(env, results, t, theme)
    await goto(page, "workflow-publish", "document.querySelectorAll('.wf-approval-list li').length === 2")
    await page.js("document.querySelector('button[aria-label=\"Revoke unit tests for /home/me/code/kagent\"]').click()")
    await page.until("!!document.querySelector('.ui-confirm')", "the confirm")
    results[f"{t}: Revoke asks first and nothing is sent yet"] = not any(c.startswith("DELETE /api/checks/approvals/") for c in calls()) and "until you approve it again" in await page.js("document.querySelector('.ui-confirm').textContent")
    await page.js("[...document.querySelectorAll('.ui-confirm button')].find(b => b.textContent.trim() === 'Revoke').click()")
    await page.until("document.querySelectorAll('.wf-approval-list li').length === 1", "the approval is gone")
    results[f"{t}: a confirmed Revoke deletes the approval"] = "DELETE /api/checks/approvals/ca_111111111111" in calls()
    unnamed_approvals = await page.js("[...document.querySelectorAll('.wf-approvals button')].filter(b => !(b.textContent.trim() || b.getAttribute('aria-label'))).length")
    await goto(page, "workflows", "document.querySelectorAll('.pv-nav-item').length >= 4")
    await pick(page, "nightly-check")
    # The form: the Checks card, one argument per line.
    await click(page, "Edit")
    await page.until("document.querySelectorAll('.wf-check').length === 2", "the checks in the form")
    results[f"{t}: the form shows each check, its command one argument per line"] = await page.js("document.querySelector('textarea[aria-label=\"Check 2 command, one argument per line\"]').value") == "sh\n-c\nnpm run lint" and not await page.js("document.querySelector('input[aria-label=\"Check 2 is required\"]').checked")
    await click(page, "Add check")
    await put(page, "input[aria-label=\"Check 3 name\"]", "types")
    await put(page, "textarea[aria-label=\"Check 3 command, one argument per line\"]", "npx\ntsc\n--noEmit\n")
    await put(page, "input[aria-label=\"Check 3 folder\"]", "web")
    await put(page, "input[aria-label=\"Check 3 extra variables\"]", "NODE_OPTIONS, ")
    await page.shot(f"checks-form-{theme}")
    S["fail"] = "checks[2].env: 'NODE_OPTIONS' is not allowed here"
    await click(page, "Save")
    await page.until("!!document.querySelector('[data-error=\"checks[2]\"]')", "the sentence under the third check")
    sent = next((json.loads(c.split(" ", 2)[2]) for c in reversed(calls()) if c.startswith("PUT /api/workflows/nightly-check ")), {})
    third = (sent.get("definition", {}).get("checks") or [{}, {}, {}])[2]
    results[f"{t}: Save sends the checks, each argument a list entry"] = third.get("argv") == ["npx", "tsc", "--noEmit"] and third.get("cwd") == "web" and third.get("env") == ["NODE_OPTIONS"] and third.get("required") is True and third.get("timeout") == 600
    results[f"{t}: the daemon's sentence is under the check it names, not above the form"] = await page.js("!document.querySelector('[data-error=form]') && document.querySelector('.wf-check[data-check=\"2\"]').getAttribute('aria-invalid') === 'true'")
    S["fail"] = None
    await page.js("document.querySelector('button[aria-label=\"Remove check 3\"]').click()")
    await asyncio.sleep(0.2)
    await click(page, "Save")
    await page.until("!document.querySelector('form.wf-form')", "saved")
    sent = next((json.loads(c.split(" ", 2)[2]) for c in reversed(calls()) if c.startswith("PUT /api/workflows/nightly-check ")), {})
    results[f"{t}: a removed check is not sent"] = [c["name"] for c in sent["definition"]["checks"]] == ["unit tests", "lint"]
    unnamed = await page.js("[...document.querySelectorAll('.wf-approvals button, .wf-checks button')].filter(b => !(b.textContent.trim() || b.getAttribute('aria-label'))).length")
    results[f"{t}: every button has a name"] = unnamed == 0 and unnamed_approvals == 0
    await env.size(700, 500)
    await page.js("window.dispatchEvent(new Event('resize'))")
    await asyncio.sleep(0.2)
    name = f"{t.replace('1200x820', '700x500')}"
    await lib.in_themes(page, results, f"{name}: the checks fit the narrow width", "document.documentElement.scrollWidth <= innerWidth")
    await goto(page, "workflow-publish", "!!document.querySelector('.wf-approval-list li')")
    await lib.in_themes(page, results, f"{name}: the approvals fit the narrow width", "document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"checks-narrow-{theme}")


async def sandbox_checks(env, results, t, theme):
    """The Sandbox card (workflows.md section 23.8): the state, the modes, the grants, the network ticks, the confirm, the refusal."""
    page = env.page
    await page.until("document.querySelectorAll('.wf-sandbox-project').length === 2", "the sandbox card")
    state = await page.js("document.querySelector('.wf-sandbox-state').textContent.trim()")
    results[f"{t}: the sandbox card says the state on this machine"] = state == "Available: bubblewrap 0.11.1"
    results[f"{t}: the card says what is and is not protected"] = "cannot read your home folder" in await page.js("document.querySelector('.wf-sandbox-protects').textContent") and "not sandboxed" in await page.js("document.querySelector('.wf-sandbox-not').textContent")
    legacy = await page.js("!!document.querySelector('.wf-sandbox-project[data-project=\"/home/me/code/kagent\"] .wf-sandbox-legacy') && document.querySelector('[data-project=\"/home/me/code/kagent\"] input[type=radio][id$=unsandboxed]').checked")
    results[f"{t}: approvals from before the sandbox are said and run unsandboxed"] = legacy
    web = '.wf-sandbox-project[data-project="/home/me/code/web-ui"]'
    grants = await page.js(f"document.querySelector({json.dumps(web + ' textarea')}).value")
    ticked = await page.js(f"[...document.querySelectorAll({json.dumps(web + ' .wf-sandbox-network input[type=checkbox]')})].map(c => c.checked)")
    results[f"{t}: a sandboxed project shows its folders and network ticks"] = grants == "/home/me/.nvm" and ticked == [True]
    results[f"{t}: a command name from the file is text in the ticks too"] = await page.js("window.__pwned === undefined && document.querySelectorAll('.wf-sandbox img').length === 0")
    # What the project's workers may do (workflows.md section 29.3): two ticks, off by default, saved without the confirm (no approval
    # becomes pending); the coders' box says it is not verified with the real programs.
    workers = await page.js(f"[...document.querySelectorAll({json.dumps(web + ' .wf-sandbox-workers input[type=checkbox]')})].map(c => c.getAttribute('aria-label') + '|' + c.checked)")
    results[f"{t}: the workers' network and the coders' box are two ticks, off by default"] = workers == ["Workers may use the network in /home/me/code/web-ui|false", "Coding agents in a files-only sandbox in /home/me/code/web-ui|false"]
    results[f"{t}: the coders' box says it is not verified with the real programs"] = "Not verified with the real coding agents" in await page.js(f"document.querySelector({json.dumps(web + ' .wf-sandbox-coder-note')}).textContent")
    open_text = await page.js("document.querySelector('.wf-sandbox-project[data-project=\"/home/me/code/kagent\"] .wf-sandbox-workers-open').textContent")
    results[f"{t}: a project set to not sandboxed says its workers run as you"] = "run unsandboxed as you" in open_text
    results[f"{t}: a project from before the sandbox says its workers run unsandboxed until the owner sets it"] = "run unsandboxed until you set this project's sandbox" in open_text and "swap a check's file between its hash and its start" in open_text
    net_note = await page.js(f"document.querySelector({json.dumps(web + ' .wf-sandbox-network-note')}).textContent")
    results[f"{t}: the network tick says a worker reaches every service on this PC"] = all(w in net_note for w in ["every service on this PC, a browser with an open DevTools port included", "read your memory and your skills", "its report reaches the agent"])
    results[f"{t}: the coders' tick names the ways out of the box"] = "~/.claude.json" in await page.js(f"document.querySelector({json.dumps(web + ' .wf-sandbox-coder-note')}).textContent")
    await page.js(f"document.querySelector({json.dumps(web + ' input[aria-label^="Workers may use the network"]')}).click()")
    await page.js("document.querySelector('button[aria-label=\"Save the sandbox of /home/me/code/web-ui\"]').click()")
    await asyncio.sleep(0.3)
    sent = next((json.loads(c.split(" ", 2)[2]) for c in reversed(calls()) if c.startswith("PUT /api/checks/sandbox ")), {})
    results[f"{t}: the workers' tick is saved at once, without the confirm"] = not await page.js("!!document.querySelector('.ui-confirm')") and sent == {"project": "/home/me/code/web-ui", "mode": "sandboxed", "grants": ["/home/me/.nvm"], "network": ["2" * 64], "workerNetwork": True, "coderSandbox": False}
    await page.until(f"document.querySelector({json.dumps(web + ' input[aria-label^="Workers may use the network"]')}).checked", "the saved tick")
    await page.js(f"document.querySelector({json.dumps(web + ' .wf-sandbox-workers')}).scrollIntoView({{block: 'center'}})")
    await page.shot(f"sandbox-workers-{theme}")
    await env.size(360, 720)
    await page.js("window.dispatchEvent(new Event('resize'))")
    await asyncio.sleep(0.3)
    await page.js(f"document.querySelector({json.dumps(web + ' .wf-sandbox-workers')}).scrollIntoView({{block: 'center'}})")
    await lib.in_themes(page, results, f"{t.replace('1200x820', '360x720')}: the workers' ticks fit a phone's width", f"(() => {{ const r = document.querySelector({json.dumps(web + ' .wf-sandbox-workers')}).getBoundingClientRect(); return r.right <= innerWidth + 1 && r.width > 0; }})()")
    await page.shot(f"sandbox-workers-360-{theme}")
    await env.size(1200, 820)
    await page.js("window.dispatchEvent(new Event('resize'))")
    await asyncio.sleep(0.3)
    # A refused grant: the daemon's sentence under the field, after the confirm.
    SANDBOX_FAIL["message"] = "'~/.ssh' is, holds or lies in /home/me/.ssh, which a check never sees"
    await page.js(f"(() => {{ const t = document.querySelector({json.dumps(web + ' textarea')}); const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set; set.call(t, '/home/me/.nvm\\n~/.ssh'); t.dispatchEvent(new Event('input', {{bubbles: true}})); }})()")
    await page.js(f"document.querySelector({json.dumps(web + ' .wf-sandbox-network input[type=checkbox]')}).click()")
    puts = sum(1 for c in calls() if c.startswith("PUT /api/checks/sandbox"))
    await page.js("document.querySelector('button[aria-label=\"Save the sandbox of /home/me/code/web-ui\"]').click()")
    await page.until("!!document.querySelector('.ui-confirm')", "the confirm")
    results[f"{t}: Save asks first and says the commands ask again"] = "ask for your approval again" in await page.js("document.querySelector('.ui-confirm').textContent") and sum(1 for c in calls() if c.startswith("PUT /api/checks/sandbox")) == puts
    await page.js("[...document.querySelectorAll('.ui-confirm button')].find(b => b.textContent.trim() === 'Save').click()")
    await page.until(f"!!document.querySelector({json.dumps(web + ' [data-error=sandbox]')})", "the refusal")
    sent = next((json.loads(c.split(" ", 2)[2]) for c in reversed(calls()) if c.startswith("PUT /api/checks/sandbox ")), {})
    results[f"{t}: Save sends the mode, the typed folders and the ticks"] = sent == {"project": "/home/me/code/web-ui", "mode": "sandboxed", "grants": ["/home/me/.nvm", "~/.ssh"], "network": [], "workerNetwork": True, "coderSandbox": False}
    results[f"{t}: a refused folder is said under the field"] = "never sees" in await page.js(f"document.querySelector({json.dumps(web + ' [data-error=sandbox]')}).textContent")
    await page.shot(f"checks-sandbox-{theme}")
    # Switching a legacy project to Sandboxed.
    SANDBOX_FAIL["message"] = None
    kag = '.wf-sandbox-project[data-project="/home/me/code/kagent"]'
    await page.js(f"document.querySelector({json.dumps(kag + ' input[id$=-sandboxed]')}).click()")
    await page.js("document.querySelector('button[aria-label=\"Save the sandbox of /home/me/code/kagent\"]').click()")
    await page.until("!!document.querySelector('.ui-confirm')", "the confirm")
    await page.js("[...document.querySelectorAll('.ui-confirm button')].find(b => b.textContent.trim() === 'Save').click()")
    await asyncio.sleep(0.3)
    sent = next((json.loads(c.split(" ", 2)[2]) for c in reversed(calls()) if c.startswith("PUT /api/checks/sandbox ")), {})
    results[f"{t}: a legacy project is switched to Sandboxed by the owner"] = sent.get("project") == "/home/me/code/kagent" and sent.get("mode") == "sandboxed"
    unnamed = await page.js("[...document.querySelectorAll('.wf-sandbox button, .wf-sandbox input, .wf-sandbox textarea')].filter(b => !(b.textContent.trim() || b.getAttribute('aria-label') || (b.closest('label') && b.closest('label').textContent.trim()))).length")
    results[f"{t}: every control of the sandbox card has a name"] = unnamed == 0
