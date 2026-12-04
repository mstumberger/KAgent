"""The checks of a definition and the approvals on Settings -> Workflows (workflows.md section 16), a part of test-workflows-web.py: the
detail's table of checks, the form's Checks card (one argument per line, folder, limit, Required, variables), the daemon's sentence under the
check it names, the list of approved commands with Revoke and its confirm; dark, light, 700 px. The mock's routes are added here."""
import asyncio, json

import picker_web_lib as lib
from picker_web_lib import calls

APPROVALS = []
HOSTILE_NAME = "<img src=x onerror=window.__pwned=1>"


def reset_approvals():
    APPROVALS.clear()
    APPROVALS.extend([
        {"id": "ca_111111111111", "project": "/home/me/code/kagent", "name": "unit tests", "argv": ["cargo", "test", "--workspace"], "cwd": None, "timeout": 900, "env": [], "files": [], "approvedAt": "2026-12-01T08:00:00Z"},
        {"id": "ca_222222222222", "project": "/home/me/code/web-ui", "name": HOSTILE_NAME, "argv": ["sh", "-c", "npm test 'a b'"], "cwd": "web", "timeout": 600, "env": ["SSH_AUTH_SOCK"], "files": [], "approvedAt": "2026-12-02T08:00:00Z"},
    ])


def route(method, path, body):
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
    await page.until("document.querySelectorAll('.wf-approval-list li').length === 2", "the approvals")
    ap = await page.js("[...document.querySelectorAll('.wf-approval-list li')].map(l => l.dataset.approval + '|' + l.querySelector('.wf-approval-argv').textContent)")
    results[f"{t}: the approvals list each command and project"] = ap == ["ca_111111111111|cargo test --workspace", "ca_222222222222|sh -c 'npm test '\\''a b'\\'''"] and "/home/me/code/web-ui" in await page.js("document.querySelector('.wf-approvals').textContent")
    results[f"{t}: a name from the file is text, never markup"] = await page.js("window.__pwned === undefined && document.querySelectorAll('.wf-approvals img').length === 0")
    await page.shot(f"checks-detail-{theme}")
    await page.js("document.querySelector('button[aria-label=\"Revoke unit tests for /home/me/code/kagent\"]').click()")
    await page.until("!!document.querySelector('.ui-confirm')", "the confirm")
    results[f"{t}: Revoke asks first and nothing is sent yet"] = not any(c.startswith("DELETE /api/checks/approvals/") for c in calls()) and "until you approve it again" in await page.js("document.querySelector('.ui-confirm').textContent")
    await page.js("[...document.querySelectorAll('.ui-confirm button')].find(b => b.textContent.trim() === 'Revoke').click()")
    await page.until("document.querySelectorAll('.wf-approval-list li').length === 1", "the approval is gone")
    results[f"{t}: a confirmed Revoke deletes the approval"] = "DELETE /api/checks/approvals/ca_111111111111" in calls()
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
    results[f"{t}: every button has a name"] = unnamed == 0
    await env.size(700, 500)
    await page.js("window.dispatchEvent(new Event('resize'))")
    await asyncio.sleep(0.2)
    results[f"{t.replace('1200x820', '700x500')}: the checks and the approvals fit the narrow width"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"checks-narrow-{theme}")
