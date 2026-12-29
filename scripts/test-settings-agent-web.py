#!/usr/bin/env python3
"""The sub-pages of the agent's settings (ui-settings.md section 29), in headless Chrome against the mocked API: each card stands on its
new page and on no other of its parent, saves the same request body as before, keeps every warning beside its control and every
confirmation, and what is loosened is said on the first page. Screenshots go to /tmp/kagent-settings-agent-web-shots/. Run from the
repo root with KAGENT_DIST set to a build of web/."""
import asyncio, json, sys, tempfile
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


def put_bodies():
    return SAVED


async def open_page(env, theme, section, ready, **settings):
    # The stand-in keeps what an earlier check saved: each page starts from what the check gives it.
    lib.STUB["settings"].update(json.loads(json.dumps(settings)))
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
    "tool-groups": ["A tool of a group that is off is not offered to the model.", "with the approvals made here."],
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


CHECKS = [tools_checks]


async def main():
    results = {}
    async with Env("kagent-settings-agent", SHOTS) as env:
        for theme in ("dark", "light"):
            await placement(env, results, theme)
            for check in CHECKS:
                await check(env, results, theme)
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
