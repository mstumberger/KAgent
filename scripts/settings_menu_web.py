"""The settings menu as a tree (ui-settings.md section 22), called by test-settings-layout-web.py: every address opens its page with the right
item current and only its parent unfolded, a parent folds and unfolds, the keyboard, the sub-page's parent line, the narrow window, a reload."""
import asyncio

# The menu as it is meant: the groups in their order, their entries, the sub-pages of the parents.
MENU = [
    ("General", ["General>", "Appearance", "Desktop>", "About>"]),
    ("Models and voice", ["Models>", "Voice>", "Usage", "Training"]),
    ("Agent", ["Skills", "Memory", "Tools and permissions>", "Subagents", "Coding agents>", "Workflows>", "Automations", "Hooks", "MCP servers", "Import", "Secrets"]),
    ("Work", ["Projects>", "Time tracker>", "Calendar>"]),
    ("Watching", ["Watchers", "Network", "Security checks", "Markets>", "Mailboxes"]),
    ("Connections", ["Browser", "Web", "Telegram>", "Remote access>", "Agents", "Home Assistant"]),
]
SUB = {"models": ("Models", "Providers"), "model-settings": ("Models", "Model settings"), "model-routes": ("Models", "Routes"),
       "model-media": ("Models", "Media and recipes"), "local-models": ("Models", "Local models"), "llama-cpp": ("Models", "llama.cpp"), "strata": ("Models", "Strata"),
       "ollama": ("Models", "Ollama"), "ocr": ("Models", "Text from images"), "model-downloads": ("Models", "Download models"),
       "projects": ("Projects", "Projects"), "project-rules": ("Projects", "Project rules"), "about": ("About", "About"),
       "whats-new": ("About", "What's new"), "general": ("General", "General"), "root": ("General", "Root access"),
       "desktop": ("Desktop", "Desktop and apps"), "window": ("Desktop", "Window"), "screen-watch": ("Desktop", "Screen watch"),
       "footprint": ("Desktop", "Storage and power"), "voice": ("Voice", "Voice"), "voice-audio": ("Voice", "Audio"), "speech": ("Voice", "Speech"),
       "voice-thinking": ("Voice", "Thinking"), "calendar": ("Calendar", "Calendar"), "calendar-places": ("Calendar", "Places and travel"),
       "morning-report": ("Calendar", "Morning report"), "telegram": ("Telegram", "Telegram"), "telegram-notices": ("Telegram", "What is sent"),
       "telegram-voice": ("Telegram", "Voice notes"), "time-tracker": ("Time tracker", "Time tracker"),
       "tracker-hours": ("Time tracker", "Work hours"), "tracker-breaks": ("Time tracker", "Tickets and breaks"),
       "tracker-evidence": ("Time tracker", "Evidence"), "tracker-jira": ("Time tracker", "Jira"), "markets": ("Markets", "Markets"),
       "market-feeds": ("Markets", "News and prices"), "market-alerts": ("Markets", "Alerts"), "remote-access": ("Remote access", "Remote access"),
       "remote-devices": ("Remote access", "Paired devices"),
       "tools": ("Tools and permissions", "Permissions"), "tool-groups": ("Tools and permissions", "Tool groups"),
       "tool-list": ("Tools and permissions", "All tools"), "turn-limits": ("Tools and permissions", "Limits"),
       "coders": ("Coding agents", "Coding agents"), "coder-limits": ("Coding agents", "Limits and worktrees"),
       "ticket-plans": ("Coding agents", "Ticket plans"), "coder-review": ("Coding agents", "Review and research"),
       "workflows": ("Workflows", "Workflows"), "workflow-sandbox": ("Workflows", "Sandbox"),
       "workflow-publish": ("Workflows", "Publishing"), "workflow-scorecard": ("Workflows", "Scorecard")}

SHAPE = """[...document.querySelectorAll('aside#sidebar .settings-nav-group')].map(g => [g.querySelector('.settings-nav-heading').textContent,
  [...g.children].slice(1).map(c => c.classList.contains('settings-nav-branch') ? c.querySelector('.settings-nav-parent').textContent.trim() + '>' : c.textContent.trim())])"""
OPEN = "[...document.querySelectorAll('aside#sidebar .settings-nav-parent[aria-expanded=true]')].map(b => b.textContent.trim())"
CURRENT = "[...document.querySelectorAll('aside#sidebar .settings-nav [aria-current=page]')].map(b => b.textContent.trim())"
FOCUS = "document.activeElement.textContent.trim()"
KEYS = {"Up": 38, "Down": 40, "Left": 37, "Right": 39}


def parent(name, scope="aside#sidebar"):
    return f"[...document.querySelectorAll('{scope} .settings-nav-parent')].find(b => b.textContent.trim() === '{name}')"


async def goto(page, section):
    await page.js(f"history.pushState(null, '', '/settings/{section}'); window.dispatchEvent(new PopStateEvent('popstate'))")
    await page.until(f"document.querySelector('.settings')?.dataset.section === '{section}'", f"section {section}")
    await asyncio.sleep(0.15)


async def arrow(page, name):
    key = f"Arrow{name}" if name in KEYS else name
    await page.key(key, key, KEYS.get(name, {"Home": 36, "End": 35}.get(name)))
    await asyncio.sleep(0.1)


async def tree_menu(env, results, theme, open_, sections):
    page = env.page
    await env.size(1200, 820)
    await open_(env, theme, hash="&view=settings&section=general")
    await page.until("!!document.querySelector('.settings-nav-item')", "the menu")
    shape = await page.js(SHAPE)
    results[f"{theme}: the menu has six groups and their entries in order"] = shape == [[g, items] for g, items in MENU]

    wrong = []
    for section in sections:
        await goto(page, section)
        current, opened = await page.js(CURRENT), await page.js(OPEN)
        head = await page.js("document.querySelector('.settings-detail h2')?.textContent ?? ''")
        line = await page.js("document.querySelector('.settings-detail .ui-section-parent')?.textContent ?? ''")
        of, title = SUB.get(section, ("", ""))
        if len(current) != 1 or (title and current[0] != title) or (head and current[0] != head) or opened != ([of] if of else []) or line != of:
            wrong.append((section, current, opened, head, line))
    if wrong:
        print("  ", wrong[:5])
    results[f"{theme}: every address opens its page, its item current, only its parent unfolded and named above the title"] = not wrong

    await goto(page, "general")
    await page.js(f"{parent('Models')}.click()")
    await page.until("document.querySelector('.settings')?.dataset.section === 'models'", "the first page of the parent")
    results[f"{theme}: a click on a parent opens its first page and unfolds it"] = await page.js(CURRENT) == ["Providers"] and await page.js(OPEN) == ["Models"]
    await page.js(f"{parent('Models')}.click()")
    await asyncio.sleep(0.2)
    results[f"{theme}: a click on the open parent folds it: the page stays, the parent is marked"] = (
        await page.js(OPEN) == [] and await page.js(f"(b => b.classList.contains('active') && b.getAttribute('aria-current') === 'true')({parent('Models')})")
        and await page.js("document.querySelector('.settings').dataset.section") == "models")
    await page.js(f"{parent('Models')}.click()")
    await asyncio.sleep(0.2)
    results[f"{theme}: and again unfolds it"] = await page.js(OPEN) == ["Models"] and await page.js(CURRENT) == ["Providers"]
    await page.js(f"{parent('Models')}.click()")
    await goto(page, "local-models")
    results[f"{theme}: a page opened by its address unfolds a parent folded before"] = await page.js(OPEN) == ["Models"] and await page.js(CURRENT) == ["Local models"]
    await page.js(f"{parent('Projects')}.click()")
    await page.until("document.querySelector('.settings')?.dataset.section === 'projects'", "projects")
    await asyncio.sleep(0.2)
    results[f"{theme}: opening another parent leaves only that one unfolded"] = await page.js(OPEN) == ["Projects"]

    await goto(page, "appearance")
    await page.js(f"{parent('Models')}.focus()")
    await arrow(page, "Right")
    results[f"{theme}: Right unfolds a parent without leaving the page"] = await page.js(OPEN) == ["Models"] and await page.js("document.querySelector('.settings').dataset.section") == "appearance"
    await arrow(page, "Down")
    down = await page.js(FOCUS)
    await arrow(page, "Left")
    up = await page.js(FOCUS)
    await arrow(page, "Left")
    results[f"{theme}: Down goes into the sub-pages, Left back to the parent, Left again folds it"] = (down, up) == ("Providers", "Models") and await page.js(OPEN) == []
    await arrow(page, "End")
    end = await page.js(FOCUS)
    await arrow(page, "Home")
    home = await page.js(FOCUS)
    await arrow(page, "Down")
    second = await page.js(FOCUS)
    await arrow(page, "Up")
    results[f"{theme}: Home, End, Up and Down move in the menu"] = (end, home, second, await page.js(FOCUS)) == ("Home Assistant", "General", "Appearance", "General")
    await page.key("Tab", "Tab", 9)
    results[f"{theme}: Tab goes on from an item"] = await page.js(FOCUS) == "Appearance"

    await goto(page, "local-models")
    await page.send("Page.reload")
    await page.until("!!document.querySelector('.settings-nav-item.active')", "the page after a reload")
    results[f"{theme}: a reload keeps the place in the tree"] = await page.js(CURRENT) == ["Local models"] and await page.js(OPEN) == ["Models"]

    await env.size(1200, 600)
    await goto(page, "general")
    await goto(page, "home-assistant")
    results[f"{theme}: the item of the open page is scrolled into the menu, and nothing else moves"] = await page.js("""(() => {
      const n = document.querySelector('nav.settings-nav'), b = n.querySelector('[aria-current=page]').getBoundingClientRect(), r = n.getBoundingClientRect();
      return b.top >= r.top - 1 && b.bottom <= r.bottom + 1 && scrollY === 0 && document.querySelector('main').scrollTop === 0 && document.querySelector('aside#sidebar').scrollTop === 0; })()""")

    await env.size(360, 640)
    await open_(env, theme, hash="&view=settings&section=models")
    await page.until("!!document.querySelector('.settings-jump')", "the select")
    results[f"{theme}: 360 px: the select names the sub-page with its parent"] = await page.js("document.querySelector('.settings-jump').textContent.trim()") == "Models / Providers"
    await page.js("document.querySelector('#sidebar-toggle').click()")
    await page.until("!!document.querySelector('#sidebar-drawer .settings-nav-item')", "the drawer")
    results[f"{theme}: 360 px: the drawer shows the tree with the open parent unfolded"] = await page.js(
        f"(b => b.getAttribute('aria-expanded') === 'true')({parent('Models', '#sidebar-drawer')}) && document.querySelector('#sidebar-drawer .settings-nav-sub [aria-current=page]').textContent.trim() === 'Providers'")
    await env.size(1200, 820)


SEARCH = "aside#sidebar .settings-search input"
FOUND = "[...document.querySelectorAll('aside#sidebar .settings-nav .settings-nav-item')].map(b => b.textContent.trim())"


async def typed(page, text):
    await page.js(f"(i => {{ Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, {text!r}); i.dispatchEvent(new Event('input', {{bubbles: true}})); i.focus(); }})(document.querySelector('{SEARCH}'))")
    await asyncio.sleep(0.2)


async def search_menu(env, results, theme, open_):
    page = env.page
    await env.size(1200, 820)
    await open_(env, theme, hash="&view=settings&section=general")
    await page.until(f"!!document.querySelector('{SEARCH}')", "the search field")
    await typed(page, "llama")
    found = await page.js(FOUND)
    results[f"{theme}: the search finds 'llama' as a flat list, a sub-page with its parent"] = "Models / Local models" in found and await page.js("!document.querySelector('aside#sidebar .settings-nav-group')")
    await typed(page, "Quiet Hours")
    results[f"{theme}: 'quiet hours' finds Watchers, whatever the case"] = await page.js(FOUND) == ["Watchers"]
    await page.key("Enter", "Enter", 13, text="\r")
    await asyncio.sleep(0.3)
    results[f"{theme}: Enter opens the first result, which is marked"] = await page.js("document.querySelector('.settings').dataset.section") == "watchers" and await page.js(CURRENT) == ["Watchers"]
    await typed(page, "lúči")
    results[f"{theme}: accents do not count"] = await page.js(FOUND) == ["Home Assistant"]
    await typed(page, "zzzz")
    results[f"{theme}: nothing found says so"] = await page.js(FOUND) == [] and await page.js("document.querySelector('.settings-nav-none')?.textContent.trim()") == "No setting matches."
    await page.key("Escape", "Escape", 27)
    await asyncio.sleep(0.2)
    results[f"{theme}: Escape empties the field and stays in Settings, the tree is back"] = (
        await page.js(f"document.querySelector('{SEARCH}').value === '' && !!document.querySelector('aside#sidebar .settings-nav-group') && !!document.querySelector('.settings')"))
    await typed(page, "projects")
    await arrow(page, "Down")
    first = await page.js(FOCUS)
    await arrow(page, "Up")
    results[f"{theme}: Down goes from the field to the results, Up comes back"] = first.startswith("Projects / ") and await page.js(f"document.activeElement === document.querySelector('{SEARCH}')")
    await typed(page, "")
    await page.key("Escape", "Escape", 27)
    await asyncio.sleep(0.3)
    results[f"{theme}: Escape in the empty field leaves Settings"] = await page.js("!document.querySelector('.settings') && !document.querySelector('nav.settings-nav')")
