"""Settings and safety: allowed commands, captured pages, imported instruction files and their secrets, a subagent that overwrites."""
import asyncio, json, os, urllib.request

import live_return
from whats_new_live.chat import chat_page
from whats_new_live.harness import BASE, Failed, check


ITEMS = "[...document.querySelectorAll('.pv-nav-item')].map(e => e.textContent)"


async def allow_list_root(s):
    await s.settings("tools")
    await s.sees("allowed commands", "root, shells, interpreters", "no allowed commands")
    await s.click("Add a command", "button")
    await s.fill('input[aria-label="Program"]', "sudo")
    await s.page.js("(() => { const b = [...document.querySelectorAll('button')].find(b => b.textContent.trim() === 'Save' && b.type === 'submit' && !b.disabled); if (b) b.click(); })()")
    await asyncio.sleep(0.8)
    check(not (s.api("GET", "/api/state")["settings"].get("permissions") or {}).get("allowedCommands"), "sudo is not saved as an allowed command")
    await s.sees("sudo", seconds=5)
    await s.shot("allow-list-root-refused")
    # The refusal is a 400 the browser logs: expected here, only that one.
    check(all("/api/allow-list" in e and "400" in e for e in s.errors()), "no other page error at the refusal")
    await s.fill('input[aria-label="Program"]', "uname")
    await s.click("Save", "button[type=submit]")
    await s.sees("uname")
    await s.fill('input[aria-label="Try a command"]', "uname")
    await s.click("Try", "button[type=submit]")
    await s.sees("without a card", seconds=8)
    s.model.tool("which kernel name", "shell", {"command": "uname"}, "It is Linux.")
    sid = await chat_page(s, "allowed")
    await s.send("which kernel name is this?")
    await s.sees("it is linux", seconds=20)
    check(not s.api("GET", "/api/state")["pendingApprovals"], "no card for the allowed command")
    s.model.tool("who am i as root", "shell", {"command": "sudo -n true"}, "Asked.")
    await s.send("who am i as root?")
    await s.wait(lambda: s.api("GET", "/api/state")["pendingApprovals"], "a card for sudo")
    for a in s.api("GET", "/api/state")["pendingApprovals"]:
        s.api("POST", f"/api/approvals/{a['requestId']}", {"decision": "deny"})
    return "sudo is refused as an allowed command, uname is added, tried and runs without a card, a sudo command still asks"


def capture(s, key_headers, path, body):
    req = urllib.request.Request(BASE + path, data=json.dumps(body).encode(), headers={"Content-Type": "application/json", **key_headers}, method="POST")
    with urllib.request.urlopen(req, timeout=10) as r:
        return json.loads(r.read())


async def capture_held(s):
    ext = "abcdefghijklmnop" * 2
    origin = {"Origin": f"chrome-extension://{ext}"}
    code = s.api("POST", "/api/extension/pairing-code")["code"]
    key = capture(s, origin, "/api/capture/pair", {"code": code, "extensionId": ext, "name": "walk"})["key"]
    head = {**origin, "Authorization": f"Bearer {key}"}
    capture(s, head, "/api/capture", {"kind": "page", "title": "Walk page about herons", "url": "https://example.invalid/herons", "markdown": "Herons nest near the walk river.", "action": "remember"})
    await s.settings("memory")
    await s.click("Needs review1", ".pv-nav-item")
    await s.sees("walk page about herons", "not accepted")
    s.model.say("herons", "Nothing yet.")
    await chat_page(s, "herons")
    await s.send("what do you know about herons?")
    await s.sees("nothing yet")
    check(not any("walk river" in json.dumps(r["messages"]) for r in s.model.requests), "no model is given the held page")
    await s.settings("memory")
    await s.click("Needs review1", ".pv-nav-item")
    await s.click("Walk page about herons", ".pv-nav-item, button")
    await s.sees("walk river")
    await s.click("Accept", "button")
    await s.page.until(ITEMS + ".includes('Needs review0')", "nothing left to review")
    return "a page captured with a paired key waits under Needs review, no model sees it, Accept moves it into the memories"


def instruction_files(s, placeholder="token = your-token-here"):
    """A CLAUDE.md of the user (with a made-up password) and an AGENTS.md of a project under a project root."""
    mine = os.path.join(s.home, "home", ".claude")
    os.makedirs(mine, exist_ok=True)
    secret = "Kx9" + "fQ2mZr7w"
    with open(os.path.join(mine, "CLAUDE.md"), "w") as f:
        f.write(f"Answer in short sentences.\nThe admin password is {secret}.\n{placeholder}\n")
    root = os.path.join(s.home, "home", "projects")
    repo = os.path.join(root, "project")
    if not os.path.isdir(repo):
        live_return.git_project(root)
    with open(os.path.join(repo, "AGENTS.md"), "w") as f:
        f.write("Run the walk tests before you finish.\n")
    return secret


async def import_instructions(s):
    instruction_files(s)
    await s.settings("import")
    await s.click("Look for instruction files", "button")
    await s.sees("~/.claude/claude.md", "answer in short sentences", "agents.md", "run the walk tests")
    await s.page.js("[...document.querySelectorAll('input[type=checkbox]')].forEach(c => { if (!c.checked && !c.disabled) c.click(); })")
    await s.click("Import chosen (2)", "button")
    await asyncio.sleep(1)
    await s.settings("memory")
    await s.page.until(ITEMS + ".includes('Needs review2')", "both files waiting for review")
    s.model.say("how should you answer", "I do not know yet.")
    await chat_page(s, "rules")
    await s.send("how should you answer?")
    await s.sees("i do not know yet")
    check(not any("short sentences" in json.dumps(r["messages"]) for r in s.model.requests[-1:]), "no model is given a file before Accept")
    await s.settings("memory")
    await s.click("Needs review2", ".pv-nav-item")
    await s.shot("import-instructions-review")
    await s.page.js("[...document.querySelectorAll('.pv-nav-item')].filter(e => !/needs review|all memories|core/i.test(e.textContent))[0].click()")
    await s.click("Accept", "button")
    await s.page.until(ITEMS + ".includes('Needs review1')", "one file left to review")
    return "both files are found and shown, the chosen two wait under Needs review, no model gets one before Accept"


async def import_secrets(s):
    # A placeholder inside a sentence, as instruction files write it.
    secret = instruction_files(s, "Set token = your-token-here before you start.")
    await s.settings("import")
    await s.click("Look for instruction files", "button")
    await s.sees("~/.claude/claude.md", "agents.md")
    if "holds text that looks like a secret" in await s.text():
        await s.shot("import-secrets-refused")
        # The placeholder on a line of its own is accepted; the password is still hidden.
        instruction_files(s)
        await s.click("Look again", "button")
        await s.sees("the admin password is <redacted>", "token = your-token-here")
        check(secret not in await s.text(), "the password is not on the page")
        raise Failed("product bug: the password is hidden, but the line 'Set token = your-token-here before you start.' gets the whole file refused ('holds text that looks like a secret'); only the placeholder alone on its line is accepted")
    await s.sees("the admin password is <redacted>", "your-token-here")
    check(secret not in await s.text(), "the password is not on the page")
    box = "[...document.querySelectorAll('input[type=checkbox]')].filter(c => !c.disabled)"
    if await s.page.js(f"{box}.length"):
        await s.page.js(f"{box}.forEach(c => {{ if (!c.checked) c.click(); }})")
        await asyncio.sleep(0.3)
        if await s.page.js("[...document.querySelectorAll('button')].some(b => /Import chosen \\([1-9]/.test(b.textContent) && !b.disabled)"):
            await s.page.js("[...document.querySelectorAll('button')].find(b => /Import chosen/.test(b.textContent)).click()")
            await asyncio.sleep(1)
    held = s.api("GET", "/api/memory")
    check(secret not in json.dumps(held), "the password is not in the memory list")
    for root, _, files in os.walk(os.path.join(s.home, "config", "memory")):
        for name in files:
            check(secret not in open(os.path.join(root, name), errors="replace").read(), f"the password is not in the stored file {name}")
    return "a password in a sentence shows as <redacted> and is not stored; a your-token-here placeholder does not refuse the file"


async def subagent_overwrite(s):
    folder = os.path.join(s.home, "home", "given")
    os.makedirs(folder, exist_ok=True)
    target = os.path.join(folder, "mine.txt")
    with open(target, "w") as f:
        f.write("the owner's words\n")

    def hook(body):
        messages = body["messages"]
        if "You are a subagent" not in json.dumps(messages) or "rewrite mine" not in json.dumps(messages):
            return None
        if any(m.get("role") == "tool" for m in messages):
            return ("text", "Result: rewrote the file\nVerified: read\nNot verified: nothing\nOpen questions: none")
        return ("tool", "write_file", {"path": target, "content": "the helper's words\n"})

    s.model.hooks.insert(0, hook)
    try:
        s.model.tool("let a helper do it", "agent_run", {"description": "Rewrite mine", "prompt": "rewrite mine", "done_when": ["mine.txt is rewritten"], "checks": ["read it back"]}, "The helper is on it.")
        sid = await chat_page(s, "overwrite")
        await s.send("let a helper do it")
        await s.click("Allow once", "button", seconds=25)
        await s.wait(lambda: open(target).read() == "the helper's words\n", "the helper's write")
        await s.sees("replaced 1 existing file", "mine.txt", seconds=20)
        await s.shot("subagent-overwrite-report")
        await s.open("/changes", ready="main")
        await s.click("Undo", "button")

        def undone():
            for a in s.api("GET", "/api/state")["pendingApprovals"]:
                s.api("POST", f"/api/approvals/{a['requestId']}", {"decision": "allowOnce"})
            return open(target).read() == "the owner's words\n"
        await s.wait(undone, "the old file back")
    finally:
        s.model.hooks.remove(hook)
    return "the helper's report says Replaced existing files with the file's name, and Undo in Changes brings the old words back"


WALKS = {"allow-list-root": allow_list_root, "capture-held": capture_held, "import-instructions": import_instructions, "import-secrets": import_secrets, "subagent-overwrite": subagent_overwrite}
