#!/usr/bin/env python3
"""The sub-pages of the agent's settings (ui-settings.md section 29), in headless Chrome against the mocked API: each card stands on its
new page and on no other of its parent, saves the same request body as before, keeps every warning beside its control and every
confirmation, and what is loosened is said on the first page. Screenshots go to /tmp/kagent-settings-agent-web-shots/. Run from the
repo root with KAGENT_DIST set to a build of web/."""
import asyncio, importlib, json, sys, tempfile, threading
import picker_web_lib as lib
from picker_web_lib import Env, calls, report

SHOTS = tempfile.gettempdir() + "/kagent-settings-agent-web-shots"
SIZES = [(1200, 820), (360, 640)]

# The cards (their headings) of every page, by parent; the first page of a parent is named first.
PARENTS = {}
TEXTS = {}

TITLES = """[...document.querySelectorAll('.settings-detail .ui-card h3, .settings-detail section > h3, .settings-detail section > h4')].map(h => h.textContent.trim())"""
DETAIL = "document.querySelector('.settings-detail').textContent"


def tool(name, group, **contract):
    return {"contract": dict({"name": name, "description": f"Does {name}.", "readOnly": True, "risk": "low", "privileged": False, "destructive": False}, **contract),
            "group": group, "enabled": True, "mcp": group == "files"}


TOOL_LIST = [tool("read_file", "files"), tool("shell", "shell", readOnly=False, risk="high"), tool("notify", "desktop")]
SAVED = []
RULES = [{"tool": "systemd", "prefix": "systemctl --user restart"}]


def route(method, path, body):
    # The body of every save of the settings, as the page sends it; the stand-in (or the test daemon) still answers it.
    if method == "PUT" and path == "/api/settings":
        SAVED.append(body)
    if method == "GET" and path == "/api/tools":
        return 200, {"tools": TOOL_LIST}
    if method == "GET" and path == "/api/allow-list":
        return 200, {"entries": [], "notCarried": [], "migratedAt": None}
    return None


lib.ROUTES.insert(0, route)
# The mock of `GET /api/coders` and its history is the coders suite's own (it adds its route on import).
coders = importlib.import_module("test-coders-web")
workflows = importlib.import_module("test-workflows-web")
import workflows_checks_web as checks_mock

CODE = {"qr": {"size": 21, "rows": ["1" * 21] * 21}}
REMOTE = {"settings": {"mode": "lan", "address": "192.168.0.45", "port": 7443, "advertise": "", "pairingAddress": "", "pairingPort": 7444, "publicAcknowledgement": "", "certFile": "", "keyFile": ""},
          "key": {"issued": True, "issuedAt": "2026-12-20T09:00:00Z"}, "gateway": {"state": "running", "status": None, "sentence": None, "address": "192.168.0.45", "port": 7443, "fingerprint": "ab" * 32},
          "devices": [{"id": "d_1", "name": "Old tablet", "pairedAt": "2026-12-20T09:00:00Z", "lastSeen": None, "connected": False, "failures": 0}],
          "pairing": None, "pairingStopped": False, "limits": {"devices": 10}, "candidates": []}


def remote_route(method, path, body):
    if path == "/api/remote" and method == "GET":
        return 200, REMOTE
    if path == "/api/remote/pairing-code":
        lib.CALLS.append(f"{method} {path}")
        REMOTE["pairing"] = {"expiresAt": "2099-01-01T00:00:00Z", "wrong": 0} if method == "POST" else None
        return 200, dict(CODE, expiresAt="2099-01-01T00:00:00Z") if method == "POST" else {}
    return None


lib.ROUTES.insert(0, remote_route)

# The read of the sandbox made to fail, or to stay unanswered until `release` is set.
SANDBOX_READ = {"mode": "", "release": threading.Event()}


def sandbox_route(method, path, body):
    if path == "/api/checks/sandbox" and method == "GET":
        if SANDBOX_READ["mode"] == "fail":
            return 500, {"error": {"code": "internal", "message": "the approvals file cannot be read"}}
        if SANDBOX_READ["mode"] == "hang":
            SANDBOX_READ["release"].wait(20)
    return None


lib.ROUTES.insert(0, sandbox_route)


def put_bodies():
    return SAVED


async def open_page(env, theme, section, ready, **settings):
    # The stand-in keeps what an earlier check saved: each page starts from what the check gives it.
    lib.STUB["settings"].update(json.loads(json.dumps(settings)))
    if settings and not lib.STUB["on"]:  # a real test daemon answers a save with its own settings: it gets the same start
        status, raw, _ = lib.daemon("PUT", "/api/settings", settings)
        assert status == 200, f"the test daemon refused the start of {section}: {raw[:300]}"
    SAVED.clear()
    await env.open(theme, hash=f"&view=settings&section={section}")
    await env.page.until(ready, f"the page {section}")
    await asyncio.sleep(0.3)


def card(title):
    return f"[...document.querySelectorAll('.ui-card')].find(c => c.querySelector('h3')?.textContent === {json.dumps(title)})"


def button(label, scope="document"):
    return f"[...{scope}.querySelectorAll('button')].find(b => b.textContent.trim() === {json.dumps(label)})"


async def press(page, expr):
    await page.until(f"!!{expr} && !{expr}.disabled", expr)
    await page.js(f"{expr}.click()")
    await asyncio.sleep(0.4)


async def type_into(page, sel, value):
    await page.js(f"""(() => {{ const i = document.querySelector({json.dumps(sel)}); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
        set.call(i, {json.dumps(value)}); i.dispatchEvent(new Event('input', {{bubbles: true}})); }})()""")
    await asyncio.sleep(0.1)


async def follow(page, label, section):
    """Press the link `label` of a LinkRow and wait for the page."""
    await page.js(f"[...document.querySelectorAll('.ui-link-row a')].find(a => a.textContent === {json.dumps(label)}).click()")
    await page.until(f"document.querySelector('.settings').dataset.section === '{section}'", section)
    await asyncio.sleep(0.3)


async def placement(env, results, theme):
    """Each card on its page, gone from the other pages of its parent; no page scrolls sideways."""
    page = env.page
    for w, h in SIZES:
        await env.size(w, h)
        for pages in PARENTS.values():
            every = [t for titles in pages.values() for t in titles]
            for section, titles in pages.items():
                there = " && ".join(f"{json.dumps(t)} in seen" for t in titles)
                await open_page(env, theme, section, f"(() => {{ const seen = Object.fromEntries({TITLES}.map(t => [t, 1])); return {there}; }})()")
                seen = await page.js(TITLES)
                wrong = [t for t in every if (t in seen) != (t in titles)]
                if wrong:
                    print("  ", section, wrong, seen)
                t = f"{w}x{h} {theme} {section}"
                results[f"{t}: its cards are {', '.join(titles)}, and no other card of its parent"] = not wrong
                results[f"{t}: nothing scrolls sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
                if w > 600:
                    for text in TEXTS.get(section, []):
                        results[f"{t}: says \"{text[:60]}\""] = text in await page.js(DETAIL)
                await page.shot(f"{section}-{theme}-{w}")


PARENTS["tools"] = {
    "tools": ["Permission mode", "Allowed commands", "Always-allow rules"],
    "tool-groups": ["Tool groups for chat", "Tool groups for MCP"],
    "tool-list": ["desktop", "files", "shell"],
    "turn-limits": ["Limits of a turn"],
}
TEXTS.update({
    "tools": ["read-only denies every mutating call; ask shows approval cards", "full control runs everything without asking except root (sudo) actions.",
              "Root, shells, interpreters and destructive commands are never allowed", "Each lets one tool run one kind of call without a card."],
    "tool-groups": ["A tool of a group that is off is not offered to the model.", "with the approvals made in Permissions."],
})


async def tools_checks(env, results, theme):
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    start = {"permissionMode": "ask", "rules": RULES, "toolOverrides": {"notify": "allow"}, "toolGroups": ["files", "shell"], "mcpToolGroups": ["files"], "maxIterations": 40, "silentRounds": 8, "approvalTimeoutSec": 600}
    await open_page(env, theme, "tools", f"!!{card('Always-allow rules')}", **start)
    results[f"{t}: Permissions says how many tools are set to allow"] = "Tools with an override set to allow: 1." in await page.js(DETAIL)
    await press(page, button("trusted", card("Permission mode")))
    results[f"{t}: the mode saves the same body"] = put_bodies()[-1:] == [{"permissionMode": "trusted"}]
    await press(page, button("remove", card("Always-allow rules")))
    results[f"{t}: removing a rule saves the same body"] = put_bodies()[-1:] == [{"rules": []}]
    await follow(page, "All tools", "tool-list")
    await page.until("!!document.querySelector('.ui-tools')", "the contracts")
    results[f"{t}: All tools says the mode a tool without an override follows"] = "follows the permission mode: trusted." in await page.js(DETAIL)
    await lib.dd_set(page, 'button[aria-label="Override for shell"]', "deny")
    await asyncio.sleep(0.4)
    results[f"{t}: an override saves the same body"] = put_bodies()[-1:] == [{"toolOverrides": {"shell": "deny"}}]
    await open_page(env, theme, "tool-groups", "!!document.querySelector('.chip input')", **start)
    await page.js(f"{card('Tool groups for chat')}.querySelectorAll('.chip input')[0].click()")
    await asyncio.sleep(0.4)
    first = put_bodies()[-1:]
    await page.js(f"{card('Tool groups for MCP')}.querySelectorAll('.chip input')[0].click()")
    await asyncio.sleep(0.4)
    results[f"{t}: a group of chat and one of MCP save the same bodies"] = first == [{"toolGroups": ["files", "shell", "desktop"]}] and put_bodies()[-1:] == [{"mcpToolGroups": ["files", "desktop"]}]
    await open_page(env, theme, "turn-limits", f"!!{card('Limits of a turn')}", **start)
    save = button("Save limits")
    results[f"{t}: Save limits is off until something changes"] = await page.js(f"{save}.disabled")
    await type_into(page, ".ui-form-grid input[type=number]", "55")
    await press(page, save)
    results[f"{t}: the limits save the same body"] = put_bodies()[-1:] == [{"maxIterations": 55}]


PARENTS["coders"] = {
    "coders": ["Tools", "Profiles"],
    "coder-limits": ["Limits", "Worktrees and notices", "History"],
    "ticket-plans": ["Ticket plans", "Self queue"],
    "coder-review": ["Machine research", "Session review"],
}
TEXTS.update({
    "coders": ["A run asks you the first time in each conversation, and every time from voice.", "The shipped profiles cannot be changed"],
    "coder-limits": ["A model that loops cannot burn your subscription.", "KAgent never merges or pushes a run's branch", "their text is never an instruction to it."],
    "ticket-plans": ["Each plan run uses your subscription.", "it spends your Claude Code subscription while you are away", "Nothing is built before you say so."],
    "coder-review": ["What it reads goes to Anthropic.", "each with your card.", "on your subscription. It proposes tickets"],
})


async def coders_checks(env, results, theme):
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    start = {"coders": {"worktree": True, "research": True, "loginShell": False}, "selfQueue": {"enabled": False}, "review": {"enabled": True}, "desk": {"autoPlan": True}}
    await open_page(env, theme, "coders", "!!document.querySelector('.cd-tool')", **start)
    text = await page.js(DETAIL)
    results[f"{t}: Coding agents says that machine research is on, and not that a worktree or the self queue is"] = "Machine research by Claude Code is on" in text and "edit runs is off" not in text and "self queue is on" not in text
    await open_page(env, theme, "coders", "!!document.querySelector('.cd-tool')", coders={"worktree": False, "research": False}, selfQueue={"enabled": True})
    text = await page.js(DETAIL)
    results[f"{t}: Coding agents says that the own worktree is off and the self queue on"] = "Own worktree for edit runs is off" in text and "The self queue is on" in text and "Machine research is off" in text
    for section, label, key, body in (("coder-limits", "Worktree", "coders", {"coders": {"worktree": False}}), ("coder-limits", "Login shell", "coders", {"coders": {"loginShell": True}}),
                                      ("ticket-plans", "Self queue", "selfQueue", {"selfQueue": {"enabled": True}}), ("coder-review", "Session review", "review", {"review": {"enabled": False}})):
        toggle = f"[...document.querySelectorAll('.settings-detail .ui-toggle')].find(l => l.textContent.trim() === {json.dumps(label)})?.querySelector('input')"
        await open_page(env, theme, section, f"!!{toggle}", **start)
        await press(page, toggle)
        if put_bodies()[-1:] != [body]:
            print("  ", label, put_bodies())
        results[f"{t}: {label} on {section} saves the same body"] = put_bodies()[-1:] == [body]
    for section in PARENTS["coders"]:
        await open_page(env, theme, section, "!!document.querySelector('.ui-card')", **start)
        controls = (await page.js("[...document.querySelectorAll('.settings-detail button, .settings-detail label')].map(e => e.textContent).join(' ')")).lower()
        results[f"{t}: no control of {section} skips a tool's permission checks"] = not any(w in controls for w in ("dangerously", "skip permission", "bypass"))


PARENTS["workflows"] = {
    "workflows": ["Schedule", "Triggers"],
    "workflow-sandbox": ["Sandbox for checks and workers"],
    "workflow-publish": ["Push", "Pull requests", "Approved check commands"],
    "workflow-scorecard": ["Scorecard", "Backtest"],
}
PARENTS["remote-access"] = {
    "remote-access": ["State", "How the phone reaches this machine", "Gateway key"],
    "remote-devices": ["Pair a phone", "Paired devices"],
}
TEXTS.update({
    "workflow-sandbox": ["Ways out of the box that remain", "Either way it can read your memory and your skills", "A background job can swap a check's file"],
    "workflow-publish": ["only after you answer its card on the run's page. Never to a protected or the default branch", "It never merges, comments, approves or reruns a check.",
                         "You approved these exact commands for these projects", "a revoked one never runs."],
    "workflow-scorecard": ["use it to look, not to rank.", "No prices."],
    "remote-access": ["Nothing listens while the mode is off.", "It stays in a file on this machine and is shown nowhere."],
    "remote-devices": ["A code works once, for two minutes.", "It is shown as a QR code only."],
})


async def workflows_checks(env, results, theme):
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    workflows.fresh()
    checks_mock.reset_approvals()
    off = {"workflows": {"push": {"enabled": False}, "prReadiness": {"enabled": False}}}
    await open_page(env, theme, "workflows", "!!document.querySelector('.ui-link-row')", **off)
    await page.until("document.querySelector('.settings-detail').textContent.includes('without a sandbox')", "the line about the sandbox")
    text = await page.js(DETAIL)
    results[f"{t}: Workflows says that checks run without a sandbox, and nothing about push while it is off"] = "Checks and workers' commands run without a sandbox, as you, in 1 project." in text and "may push" not in text
    await open_page(env, theme, "workflows", "!!document.querySelector('.ui-link-row')", workflows={"push": {"enabled": True}, "prReadiness": {"enabled": True}})
    text = await page.js(DETAIL)
    results[f"{t}: Workflows says that push and the pull request watch are on"] = "Workflows may push a task's branch (each push asks you)." in text and "Pull requests of runs are watched" in text
    await follow(page, "Publishing", "workflow-publish")
    await page.until("!!document.querySelector('.wf-approval-list li')", "the approvals")
    await press(page, "document.querySelector('.wf-approval-list button.danger')")
    results[f"{t}: Revoke of an approval still asks"] = await page.js("!!document.querySelector('.ui-confirm')") and not any(c.startswith("DELETE /api/checks/approvals") for c in calls())
    await open_page(env, theme, "workflow-sandbox", "!!document.querySelector('.wf-sandbox-project')", **off)
    web = '.wf-sandbox-project[data-project="/home/me/code/web-ui"]'
    await page.js(f"document.querySelector({json.dumps(web + ' input[id$=-unsandboxed]')}).click()")
    await press(page, f"document.querySelector({json.dumps(web + ' > button')})")
    results[f"{t}: leaving the sandbox still asks before anything is sent"] = await page.js("!!document.querySelector('.ui-confirm')") and not any(c.startswith("PUT /api/checks/sandbox") for c in calls())


async def pairing_checks(env, results, theme):
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    REMOTE["pairing"] = None
    await open_page(env, theme, "remote-devices", f"!!{button('Pair a phone')}")
    await press(page, button("Revoke", card("Paired devices")))
    results[f"{t}: Revoke of a phone still asks"] = await page.js("!!document.querySelector('[role=alertdialog]')")
    await press(page, button("Cancel"))
    await press(page, button("Pair a phone"))
    await page.until("!!document.querySelector('.remote-pairing svg')", "the QR code")
    await follow(page, "Remote access", "remote-access")
    ended = "DELETE /api/remote/pairing-code" in calls()
    await follow(page, "Paired devices", "remote-devices")
    results[f"{t}: leaving the page of the code ends it, and on return none is drawn"] = ended and await page.js("!document.querySelector('.remote-pairing')")
    await follow(page, "Remote access", "remote-access")
    await press(page, button("Revoke the Gateway key"))
    results[f"{t}: Revoke of the Gateway key still asks"] = await page.js("!!document.querySelector('[role=alertdialog]')")


async def loosened_checks(env, results, theme):
    """What the first pages say about a setting of their sub-pages, also when it cannot be read."""
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    workflows.fresh()
    SANDBOX_READ["mode"] = "fail"
    await open_page(env, theme, "workflows", "!!document.querySelector('.ui-link-row')")
    await asyncio.sleep(0.5)
    text = await page.js(DETAIL)
    results[f"{t}: a sandbox that cannot be read is said, never the neutral line"] = "The sandbox of your projects could not be read: the approvals file cannot be read" in text and "What the checks and workers of a project may reach." not in text
    SANDBOX_READ.update(mode="hang")
    SANDBOX_READ["release"].clear()
    await open_page(env, theme, "workflows", "!!document.querySelector('.ui-link-row')")
    text = await page.js(DETAIL)
    results[f"{t}: a sandbox not answered yet is said to be read"] = "The sandbox of your projects is being read." in text and "What the checks and workers of a project may reach." not in text
    SANDBOX_READ["release"].set()
    SANDBOX_READ["mode"] = ""
    await open_page(env, theme, "workflows", "!!document.querySelector('.ui-link-row')")
    await asyncio.sleep(0.5)
    text = await page.js(DETAIL)
    results[f"{t}: without a sandbox the workers' commands are named with the checks"] = "Checks and workers' commands run without a sandbox, as you, in 1 project." in text
    results[f"{t}: checks with network and granted folders are counted"] = "A check may use the network in 1 sandboxed project." in text and "Folders are granted in 1 sandboxed project." in text
    await open_page(env, theme, "tool-groups", "!!document.querySelector('.chip input')", permissionMode="full", toolGroups=["files"], mcpToolGroups=["files"])
    text = await page.js(DETAIL)
    results[f"{t}: Tool groups names where the approvals are made, and the mode in use"] = "with the approvals made in Permissions." in text and "follows the permission mode: full." in text
    linked = await page.js("[...document.querySelectorAll('.ui-link-row a')].some(a => a.textContent === 'Permissions')")
    results[f"{t}: Tool groups links to Permissions"] = linked
    skipping = [dict(p) for p in coders.OWNER]
    coders.OWNER.append(dict(skipping[0], name="codex-yolo", skipPermissions=True))
    await open_page(env, theme, "coder-limits", "!!document.querySelector('button[aria-label=\"Default profile\"]')", coders={"defaultProfile": "codex-yolo"})
    await asyncio.sleep(0.4)
    shown = await page.js("document.querySelector('button[aria-label=\"Default profile\"]').textContent")
    results[f"{t}: a default profile that skips the tool's checks says so"] = "codex-yolo (skips the tool's checks)" in shown
    del coders.OWNER[-1]
    results[f"{t}: the Login shell hint says where Test is"] = "the Test on the page Coding agents" in await page.js(DETAIL)
    REMOTE["pairingStopped"] = True
    await open_page(env, theme, "remote-access", "!!document.querySelector('.remote-state')")
    results[f"{t}: Remote access says that pairing was stopped"] = "Pairing was stopped after 5 wrong codes." in await page.js(DETAIL)
    REMOTE["pairingStopped"] = False
    await open_page(env, theme, "coders", "!!document.querySelector('.cd-tool')", desk={"autoPlan": True}, review={"enabled": True})
    text = await page.js(DETAIL)
    results[f"{t}: Coding agents says that Plan at once and the session review are on"] = "Plan at once is on" in text and "uses your subscription" in text and "The session review is allowed" in text
    await open_page(env, theme, "coders", "!!document.querySelector('.cd-tool')", desk={"autoPlan": False}, review={"enabled": False})
    text = await page.js(DETAIL)
    results[f"{t}: Coding agents says that both are off"] = "Plan at once is off" in text and "The session review is off." in text


# A section or heading of the page that is in no card. The shared list with its detail (.pv-layout) has its own frame.
UNFRAMED = """[...document.querySelectorAll('.settings-detail section, .settings-detail h3, .settings-detail h4')]
  .filter(e => !e.closest('.ui-card') && !e.closest('.pv-layout') && !(e.tagName === 'SECTION' && e.querySelector('.settings-head, h2')))
  .map(e => e.tagName + ' ' + (e.getAttribute('aria-label') || e.textContent.slice(0, 40)))"""
FRAMED = (("workflows", ".wf-triggers"), ("workflow-sandbox", ".wf-sandbox-project"), ("workflow-publish", ".wf-approval-list li"), ("workflow-scorecard", "[data-scorecard] select, [data-scorecard] button"))
# The buttons of every installed tool, its badge and the column the badge stands in.
TOOLS = """[...document.querySelectorAll('.cd-tool[data-state="installed"]')].map(t => {
  const [a, b] = t.querySelectorAll('.cd-test button');
  const head = t.querySelector('.cd-tool-head'), badge = head.lastElementChild;
  return {tops: [a.getBoundingClientRect().top, b.getBoundingClientRect().top], badge: badge.getBoundingClientRect().width, column: head.getBoundingClientRect().width};
})"""


async def look_checks(env, results, theme):
    """The workflow pages stand in cards, and a coding tool's two buttons stand on one line."""
    page = env.page
    await env.size(1200, 820)
    workflows.fresh()
    for section, ready in FRAMED:
        await open_page(env, theme, section, f"!!document.querySelector({json.dumps(ready)})")
        await asyncio.sleep(0.5)
        loose = await page.js(UNFRAMED)
        cards = await page.js("document.querySelectorAll('.settings-detail .ui-card').length")
        results[f"1200x820 {theme} {section}: every section is in a card ({loose})"] = not loose and cards > 0
    for w, h in ((1200, 820), (700, 640), (360, 640)):
        await env.size(w, h)
        await open_page(env, theme, "coders", "!!document.querySelector('.cd-tool')")
        await asyncio.sleep(0.4)
        tools = await page.js(TOOLS)
        results[f"{w}x{h} {theme} coders: Check and Test stand on one line"] = bool(tools) and all(abs(t["tops"][0] - t["tops"][1]) < 1 for t in tools)
        results[f"{w}x{h} {theme} coders: the badge is narrower than its column"] = bool(tools) and all(t["badge"] < t["column"] - 8 for t in tools)
        results[f"{w}x{h} {theme} coders: no horizontal scroll"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    await env.size(1200, 820)


CHECKS = [tools_checks, coders_checks, workflows_checks, pairing_checks, loosened_checks, look_checks]


async def main():
    results = {}
    workflows.fresh()
    checks_mock.reset_approvals()
    async with Env("kagent-settings-agent", SHOTS) as env:
        for theme in ("dark", "light"):
            await placement(env, results, theme)
            for check in CHECKS:
                await check(env, results, theme)
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
