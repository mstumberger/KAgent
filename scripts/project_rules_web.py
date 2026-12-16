"""Settings, Project rules (routes.md section 12.8), a part of test-routes-web.py: the project select, the three modes, the providers with their address
and a local mark, the credentials of a provider, the coder profiles with their explicit allow and the owner's words, what the rule refuses now (the chat
model, a workflow), what it does not cover; Save writes `projectRules` for the folder; hostile text is shown as text. Dark, light, 1200 and 340 px."""
import asyncio, json

from picker_web_lib import calls

ACME, BETA = "/home/me/code/acme", "/home/me/code/beta"
HOSTILE = "<img src=x onerror=window.__pwned=1>"
SECTION = "&view=settings&section=project-rules"
TXT = lambda sel: f"document.querySelector({json.dumps(sel)}).textContent.trim()"
NOT_COVERED = [{"what": w, "sends": s} for w, s in [("Commands (the shell and the terminal)", "they run as you and can read or send anything; the rule is not a sandbox"),
    ("Typing or copying into another program", "what that program does with the text is its own"),
    ("The screen in other conversations, and the screen watch in the background", "what is open on the screen, this project included, goes to their models"),
    ("Coding agents not allowed below", "they are refused; an allowed one sends the project to its own provider, which KAgent cannot filter")]]
DOORS = "In this project's conversations: web search and fetch, MCP servers, the browser, chat apps, Google and the screen are asked first and allowed once by you; media and voice only with models this rule allows; Telegram gets nothing of it; the time tool and the list of changes elsewhere withhold it."
MEMORIES = "Memories of this project are recalled only into conversations whose models this rule allows."
FOLLOWS = "Also given to another conversation only where this rule allows its models: this project's conversations (the sessions tool and session_search), the skills the agent wrote in it, its tickets, its workflow runs."
BRAIN = f"not sent: project acme allows only local providers; gemini-3.8-flash {HOSTILE} is at Google Gemini (https://generativelanguage.googleapis.com/v1beta)"


def view(folder, rule):
    return {"folder": folder, "rule": rule, "inherited": None, "text": "project acme allows only local providers" if rule else None,
            "providers": [{"id": "ollama", "name": "Ollama", "baseUrl": "http://127.0.0.1:11434/v1", "local": True, "enabled": True, "allowed": True, "credentials": []},
                          {"id": "gemini", "name": "Google Gemini", "baseUrl": "https://generativelanguage.googleapis.com/v1beta", "local": False, "enabled": True, "allowed": False, "credentials": [{"name": "work", "allowed": False}]}],
            "coders": [{"profile": "claude-edit", "tool": "claude", "allowed": False, "sendsTo": ""}, {"profile": "opencode-edit", "tool": "opencode", "allowed": False, "sendsTo": ""}],
            "memories": MEMORIES,
            "follows": FOLLOWS,
            "doors": DOORS,
            "notCovered": NOT_COVERED,
            "refusedNow": {"brain": BRAIN if rule else None, "workflows": [{"name": "implement-review-coder", "refused": [{"role": "implementer", "worker": "claude-edit", "why": "not started: project acme allows only local providers; the coding agent claude-edit talks to its own provider and the rule does not allow it"}]}] if rule else []}}


def cfg():
    return dict(projects=[{"path": ACME, "name": "acme", "agentsMd": False}, {"path": BETA, "name": "beta", "agentsMd": False}],
                rule_views={ACME: view(ACME, {"mode": "localOnly"}), BETA: view(BETA, None)})


async def rule_page_checks(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h}"
    await env.open(theme, hash=SECTION, **cfg())
    await page.until("!!document.querySelector('.pr-providers [data-provider=gemini]')", "the rule page")
    got = await page.js("""({mode: document.querySelector('.pr-mode input:checked').closest('.pr-mode').dataset.mode,
        rows: [...document.querySelectorAll('.pr-providers > li')].map(l => l.dataset.provider + '|' + l.querySelector('input').checked + '|' + l.querySelector('input').disabled + '|' + l.textContent),
        refused: [...document.querySelectorAll('[data-refused]')].map(l => l.textContent.trim()),
        uncovered: [...document.querySelectorAll('[data-testid=pr-not-covered] li')].map(l => l.textContent.trim()),
        page: document.querySelector('.settings-main, main, body').textContent})""")
    results[f"{t}: the saved rule's mode is the one checked"] = got["mode"] == "localOnly"
    rows = got["rows"]
    results[f"{t}: each provider shows its address and a local mark, and local only allows the local one"] = rows[0].startswith("ollama|true|true|") and "local" in rows[0] and "http://127.0.0.1:11434/v1" in rows[0] and rows[1].startswith("gemini|false|true|") and "remote" in rows[1] and "https://generativelanguage.googleapis.com/v1beta" in rows[1]
    results[f"{t}: what the rule refuses now: the chat model and a workflow's coder"] = got["refused"][0] == f"The chat model: {BRAIN}" and got["refused"][1].startswith("Workflow implement-review-coder, the implementer (claude-edit): not started")
    results[f"{t}: what the rule does not cover is listed with what each sends"] = len(got["uncovered"]) == len(NOT_COVERED) and got["uncovered"][0] == "Commands (the shell and the terminal): they run as you and can read or send anything; the rule is not a sandbox" and not any(u.startswith(("Telegram", "Web search", "Media tools", "The live voice model")) for u in got["uncovered"])
    results[f"{t}: the page says whom the rule applies to and that a conversation with no project is not restricted"] = "Applies to runs and conversations of this project" in got["page"] and "A conversation with no project is not restricted" in got["page"] and "KAgent cannot see or filter that traffic" in got["page"]
    results[f"{t}: the memory store and the project's conversations, skills and tickets are no longer 'not covered'; a workflow run's status no longer is"] = not any("memory store" in u or u.startswith("This project's content used in another conversation") for u in got["uncovered"]) and not any(u.startswith("A workflow run's status") for u in got["uncovered"])
    results[f"{t}: the page says the project's memories are recalled only where the rule allows"] = await page.js("document.querySelector('.pr-memories').textContent") == MEMORIES
    results[f"{t}: the page lists what else follows the rule: conversations, skills written in it, tickets"] = await page.js("document.querySelector('.pr-follows').textContent") == FOLLOWS
    results[f"{t}: the page says what the rule does at the doors that are not providers (web, MCP, media, voice, Telegram, the screen)"] = await page.js("document.querySelector('.pr-doors').textContent") == DOORS
    results[f"{t}: a sentence with markup in it is text"] = await page.js("window.__pwned === undefined && document.querySelectorAll('.pr-refused img').length === 0")
    results[f"{t}: the page fits the width"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"project-rules-{theme}-{w}")
    if w < 1200:
        return
    # Only named providers: Ollama, the work key of Gemini, and Claude Code with the owner's words.
    await page.js("document.querySelector('.pr-mode[data-mode=allow] input').click()")
    await page.until("!document.querySelector('[data-provider=ollama] input').disabled", "the checklist opens")
    await page.js("document.querySelector('[data-provider=ollama] input').click()")
    await page.until("!!document.querySelector('.pr-credentials input')", "the credentials")
    await page.js("document.querySelector('.pr-credentials input').click()")
    await page.js("document.querySelector('[data-coder=claude-edit] input[type=checkbox]').click()")
    await page.until("!!document.querySelector('.pr-sends')", "the words of the allow")
    results[f"{t}: an allowed coder needs the owner's words before Save"] = await page.js("[...document.querySelectorAll('button')].find(b => b.textContent.trim() === 'Save rule').disabled") and "Say where each allowed coding agent sends this project" in await page.js("document.body.textContent")
    await page.js("""(() => { const i = document.querySelector('.pr-sends'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, 'Anthropic, the work account'); i.dispatchEvent(new Event('input', {bubbles: true})); })()""")
    await page.until("![...document.querySelectorAll('button')].find(b => b.textContent.trim() === 'Save rule').disabled", "Save enabled")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent.trim() === 'Save rule').click()")
    await asyncio.sleep(0.4)
    puts = [json.loads(c.split(" ", 2)[2]) for c in calls() if c.startswith("PUT /api/settings") and "projectRules" in c]
    want = {"projectRules": {"rules": {ACME: {"mode": "allow", "providers": ["ollama", "gemini#work"], "coders": [{"profile": "claude-edit", "sendsTo": "Anthropic, the work account"}]}}}}
    results[f"{t}: Save writes the rule of the folder: the providers, a named key, the coder with its words"] = puts == [want]
    await page.shot(f"project-rules-allow-{theme}")
    # Any provider removes the rule.
    await page.js("document.querySelector('[data-coder=claude-edit] input[type=checkbox]').click()")
    await page.js("document.querySelector('.pr-mode[data-mode=any] input').click()")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent.trim() === 'Save rule').click()")
    await asyncio.sleep(0.4)
    puts = [json.loads(c.split(" ", 2)[2]) for c in calls() if c.startswith("PUT /api/settings") and "projectRules" in c]
    results[f"{t}: Any provider removes the folder's rule"] = puts[-1] == {"projectRules": {"rules": {ACME: None}}}
    # The other project has no rule: nothing refused.
    await page.js("""(() => { const s = document.querySelector('[aria-label=Project]'); s.click(); })()""")
    unnamed = await page.js("[...document.querySelectorAll('.settings-main button, .settings-main input')].filter(b => !(b.textContent.trim() || b.getAttribute('aria-label') || b.closest('label'))).length")
    results[f"{t}: every control of the page has a name"] = unnamed == 0
