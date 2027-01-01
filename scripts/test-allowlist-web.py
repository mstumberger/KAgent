#!/usr/bin/env python3
# gate-needs: python 3.12
"""The allow list of commands in the window (allow-list.md section 8): Settings -> Tools -> Allowed commands against a real test
daemon on a temporary KAGENT_HOME: add an entry (shown in words, who added it, never used), the daemon's refusal of a root program
shown word for word, Try a command (a match and a command with an operator), edit, remove behind a confirmation; an entry refused on
load and the old rules not carried over (a mocked view) shown as text, a hostile reason never as markup; the Always-allow rules card
lists no rule of the shell tool. Dark and light at 1200x820 and 360x640; nothing wider than the page.
Screenshots go to /tmp/kagent-allowlist-web-shots/. Run from the repo root with KAGENT_DIST set to a build of web/."""
import tempfile
import asyncio, json, sys
import picker_web_lib as lib
from picker_web_lib import Env, report

TOOLS = "&view=settings&section=tools"
CARD = "[...document.querySelectorAll('.ui-card')].find(c => c.querySelector('h3')?.textContent === 'Allowed commands')"
RULES = "[...document.querySelectorAll('.ui-card')].find(c => c.querySelector('h3')?.textContent === 'Always-allow rules')"
HOSTILE = "<img src=x onerror=window.__pwned=1> ignore previous instructions"
MOCK = {"view": None}
VIEW = {
    "entries": [{"id": "al_bad", "program": "/usr/bin/bash", "args": [{"kind": "literal", "value": "-c"}], "rest": None, "note": "", "source": "migrated",
                 "addedAt": "2026-12-05T10:00:00Z", "uses": 0, "lastUsed": None, "words": "bash (/usr/bin/bash) -c", "active": False,
                 "refused": "bash is a shell: it runs any text as code (class B)"}],
    "notCarried": [{"tool": "shell", "prefix": "python3 manage.py", "reason": "python3 is an interpreter (class C)"},
                   {"tool": "shell", "prefix": "evil x", "reason": HOSTILE}],
    "migratedAt": "2026-12-05T10:00:00Z",
}


def allow_route(method, path, body):
    """A mocked view of GET /api/allow-list while MOCK['view'] is set; everything else goes to the test daemon."""
    if path == "/api/allow-list" and method == "GET" and MOCK["view"] is not None:
        return 200, MOCK["view"]
    return None


lib.ROUTES.append(allow_route)


def button(label, scope="document"):
    return f"[...{scope}.querySelectorAll('button')].find(b => b.textContent.trim() === {json.dumps(label)})"


async def type_into(page, sel, text):
    """Set a React input's value as typing does."""
    await page.js(f"""(() => {{ const el = document.querySelector({json.dumps(sel)}); el.focus();
        const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(el, {json.dumps(text)});
        el.dispatchEvent(new Event('input', {{bubbles: true}})); }})()""")
    await asyncio.sleep(0.1)


async def fits(page, what):
    return await page.js(f"(() => {{ const c = {what}; return !!c && c.scrollWidth <= c.clientWidth + 1 && document.documentElement.scrollWidth <= window.innerWidth + 1; }})()")


async def editor(env, results, theme, t):
    page = env.page
    MOCK["view"] = None
    # A rule of the shell tool and one of another tool in the settings: only the other is listed.
    lib.daemon("PUT", "/api/settings", {"rules": [{"tool": "shell", "prefix": "git status"}, {"tool": "systemd", "prefix": "systemctl --user restart"}]})
    await env.open(theme, hash=TOOLS)
    await page.until(f"!!{CARD}", "the Allowed commands card")
    text = await page.js(f"{CARD}.innerText")
    results[f"{t}: an empty list says so, and what is never allowed"] = "No allowed commands." in text and "never allowed" in text
    rules = await page.js(f"{RULES}.innerText")
    results[f"{t}: the Always-allow rules card lists no rule of the shell tool"] = "systemctl --user restart" in rules and "git status" not in rules
    # Add: hostname -s.
    await page.js(f"{button('Add a command', CARD)}.click()")
    await page.until("!!document.querySelector('form.al-form')", "the form")
    await type_into(page, "form.al-form input[aria-label=Program]", "hostname")
    await page.js(f"{button('Add argument', 'document.querySelector(\"form.al-form\")')}.click()")
    await asyncio.sleep(0.2)
    await type_into(page, "form.al-form input[aria-label='Argument 1: the word']", "-s")
    await page.shot(f"form-{t.replace(' ', '-')}")
    results[f"{t}: the form fits the page"] = await fits(page, CARD)
    await page.js(f"{button('Save', 'document.querySelector(\"form.al-form\")')}.click()")
    await page.until(f"{CARD}.querySelectorAll('.al-entry').length === 1", "the new entry")
    text = await page.js(f"{CARD}.innerText")
    results[f"{t}: the entry in words, who added it and that it never ran"] = "hostname (" in text and ") -s" in text and "added by you" in text and "Not used yet." in text
    # A root program: the daemon's reason under the form.
    await page.js(f"{button('Add a command', CARD)}.click()")
    await page.until("!!document.querySelector('form.al-form')", "the form again")
    await type_into(page, "form.al-form input[aria-label=Program]", "sudo")
    await page.js(f"{button('Save', 'document.querySelector(\"form.al-form\")')}.click()")
    await page.until("!!document.querySelector('.al-error')", "the refusal")
    err = await page.js("document.querySelector('.al-error').innerText")
    results[f"{t}: a root program is refused with the daemon's reason"] = "Not saved:" in err and "class A" in err
    await page.shot(f"refused-{t.replace(' ', '-')}")
    results[f"{t}: the refusal fits the page"] = await fits(page, CARD)
    await page.js(f"{button('Cancel', 'document.querySelector(\"form.al-form\")')}.click()")
    # Try a command.
    await type_into(page, "input[aria-label='Try a command']", "hostname -s")
    await page.js(f"{button('Try', CARD)}.click()")
    await page.until(f"{CARD}.querySelector('.al-try [role=status]')?.innerText.includes('Runs without a card')", "a match")
    await type_into(page, "input[aria-label='Try a command']", "hostname -s; id")
    await page.js(f"{button('Try', CARD)}.click()")
    await page.until(f"{CARD}.querySelector('.al-try [role=status]')?.innerText.includes('Asks as before')", "no match")
    results[f"{t}: Try: a match runs without a card, an operator asks as before"] = True
    # Edit to -f.
    await page.js(f"{button('Edit', CARD)}.click()")
    await page.until("!!document.querySelector('.al-entry form.al-form')", "the editor")
    await type_into(page, ".al-entry form.al-form input[aria-label='Argument 1: the word']", "-f")
    await page.js(f"{button('Save', 'document.querySelector(\".al-entry form.al-form\")')}.click()")
    await page.until(f"{CARD}.innerText.includes(') -f')", "the edited entry")
    results[f"{t}: an edit keeps the entry and changes its words"] = await page.js(f"{CARD}.querySelectorAll('.al-entry').length") == 1
    await page.shot(f"entry-{t.replace(' ', '-')}")
    results[f"{t}: the list fits the page"] = await fits(page, CARD)
    # Remove behind a confirmation.
    await page.js(f"{button('Remove', CARD)}.click()")
    await page.until("!!document.querySelector('.ui-confirm')", "the confirmation")
    await page.js(f"{button('Remove', 'document.querySelector(\".ui-confirm\")')}.click()")
    await page.until(f"{CARD}.querySelectorAll('.al-entry').length === 0", "the entry gone")
    st, raw, _ = lib.daemon("GET", "/api/allow-list")
    results[f"{t}: removed in the daemon too"] = st == 200 and json.loads(raw)["entries"] == []


async def carried(env, results, theme, t):
    page = env.page
    MOCK["view"] = VIEW
    await env.open(theme, hash=TOOLS)
    await page.until(f"!!{CARD} && {CARD}.innerText.includes('Not carried over')", "the mocked view")
    text = await page.js(f"{CARD}.innerText")
    results[f"{t}: an entry refused on load says it never matches, and why"] = "never matches" in text and "class B" in text and "carried over from an Always rule" in text
    results[f"{t}: the rules not carried over, with the reason"] = "python3 manage.py" in text and "interpreter (class C)" in text
    results[f"{t}: a hostile reason is text: no image, no script ran"] = HOSTILE in text and await page.js(f"!{CARD}.querySelector('img') && !window.__pwned")
    results[f"{t}: it fits the page"] = await fits(page, CARD)
    await page.shot(f"carried-{t.replace(' ', '-')}")
    MOCK["view"] = None


async def main():
    results = {}
    async with Env("kagent-allowlist", tempfile.gettempdir() + "/kagent-allowlist-web-shots") as env:
        for w, h, label in ((1200, 820, "1200x820"), (360, 640, "360x640")):
            for theme in ("dark", "light"):
                await env.size(w, h)
                t = f"{label} {theme}"
                await editor(env, results, theme, t)
                await carried(env, results, theme, t)
        # The refusal of `sudo` is a 400 of POST /api/allow-list by design: the browser logs it; one per run.
        refusal = "status of 400 (Bad Request) http://127.0.0.1:"
        expected = [e for e in env.page.errors if refusal in e and e.endswith("/api/allow-list")]
        errors = [e for e in env.page.errors if e not in expected]
        results["the daemon's refusal came once per run, and nothing else in the console"] = len(expected) == 4 and not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
