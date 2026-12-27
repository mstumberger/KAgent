"""Other programs: MCP servers, the browser extension's routes and Telegram's settings (Telegram itself is never spoken to)."""
import json, os, re, sys

from whats_new_live.chat import chat_page
from whats_new_live.harness import NotLive, check
from whats_new_live.safety import capture

FAKE_MCP = os.path.join(os.path.dirname(os.path.abspath(__file__)), "fake_mcp.py")


async def mcp(s):
    await s.settings("mcp")
    box = "document.querySelector('input[aria-label=\"Use MCP servers\"]')"
    await s.page.until(f"!!{box} && !{box}.disabled", "the master switch, loaded")
    if not await s.page.js(f"{box}.checked"):
        await s.page.js(f"{box}.click()")
    await s.page.until(f"{box}.checked", "MCP on")
    await s.click("Add a server", "button")
    await s.fill('input[aria-label="Server name"]', "walk")
    await s.fill('input[aria-label="Server command"]', sys.executable)
    await s.fill('textarea[aria-label="Server arguments"]', FAKE_MCP)
    await s.page.js("[...document.querySelectorAll('label')].find(l => l.textContent.includes('I trust this command')).querySelector('input').click()")
    await s.click("Add and start", "button")
    await s.sees("lookup", seconds=30)
    check(not any("mcp__walk__lookup" in json.dumps(r.get("tools") or []) for r in s.model.requests), "a tool is not offered before it is switched on")
    await s.page.js("""(() => { const row = [...document.querySelectorAll('tr, li, div')].filter(e => e.textContent.includes('lookup') && e.querySelector('input[type=checkbox]')).at(-1);
        row.querySelector('input[type=checkbox]').click(); })()""")
    s.model.tool("look up the word", "mcp__walk__lookup", {"word": "caplja"}, "It means heron.")
    sid = await chat_page(s, "mcp")
    await s.send("look up the word caplja")

    def result():
        for a in s.api("GET", "/api/state")["pendingApprovals"]:
            s.api("POST", f"/api/approvals/{a['requestId']}", {"decision": "allowOnce"})
        return [m for m in s.api("GET", f"/api/sessions/{sid}")["messages"] if m.get("role") == "tool"]
    got = await s.wait(result, "the tool's answer", 30)
    check("walk says: caplja means heron" in got[-1]["content"], f"the answer of the server: {got[-1]['content'][:300]}")


async def extension(s):
    await s.settings("browser")
    await s.click("Show a code", "button")
    await s.sees("extension id")
    await s.page.until("/\\b\\d{6,8}\\b|\\b[A-Z0-9]{4}[- ]?[A-Z0-9]{4}\\b/.test(document.body.innerText)", "the pairing code on the page", 8)
    text = await s.text()
    after = text[text.index("Pair an extension"):]
    code = re.search(r"\n\s*([0-9]{3}[ -]?[0-9]{3}|[0-9]{6,8}|[A-Z0-9]{4}[- ]?[A-Z0-9]{4})\s*\n", after).group(1)
    ext = "ponmlkjihgfedcba" * 2
    origin = {"Origin": f"chrome-extension://{ext}"}
    key = capture(s, origin, "/api/capture/pair", {"code": code.replace(" ", "").replace("-", ""), "extensionId": ext, "name": "walk browser"})["key"]
    await s.sees("walk browser")
    capture(s, {**origin, "Authorization": f"Bearer {key}"}, "/api/capture", {"kind": "page", "title": "Fix the river gauge", "url": "https://example.invalid/gauge", "markdown": "The gauge reads wrong.", "action": "ticket"})
    await s.open("/tickets", ready="main")
    await s.sees("fix the river gauge", seconds=15)


async def telegram_mcp_extension(s):
    await mcp(s)
    await s.shot("telegram-mcp-tool")
    await extension(s)
    await s.settings("telegram")
    await s.sees("telegram bot", "not configured", "bot token", "show pairing code")
    raise NotLive("Telegram has only its real address: a bot token and a phone are needed", "a fake MCP server is added, its tool switched on and called; an extension is paired with the shown code and its page becomes a ticket; the Telegram card draws unconfigured")


async def telegram_unanswered(s):
    await s.settings("telegram")
    box = 'input[aria-label="Tell me about a card nobody answered"]'
    await s.page.until(f"!!document.querySelector('{box}')", "the switch")
    check(not await s.page.js(f"document.querySelector('{box}').checked"), "off by default")
    await s.page.js(f"document.querySelector('{box}').click()")
    await s.page.until(f"document.querySelector('{box}').checked", "the switch on")
    telegram = lambda: s.api("GET", "/api/state")["settings"].get("telegram") or {}
    await s.wait(lambda: "true" in json.dumps({k: v for k, v in telegram().items() if "nanswer" in k.lower() or "waiting" in k.lower() or "remind" in k.lower()}), f"the setting saved: {telegram()}")
    raise NotLive("the line is sent by a real Telegram bot to a paired phone", "the switch is off by default, turns on on the Telegram page and is saved in the settings")


WALKS = {"telegram-mcp-extension": telegram_mcp_extension, "telegram-unanswered": telegram_unanswered}
