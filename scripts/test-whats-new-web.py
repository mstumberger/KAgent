#!/usr/bin/env python3
"""What's new (whats-new.md section 7) in headless Chrome against a mocked API and a real test daemon.

About links to the page, versions come newest first with the badge "Installed" on the installed one, a feature is a card with its steps and
pictures, "Also in this version" holds the lines, a hostile entry is shown as text (no iframe, no remote link, no outside picture), the
one-time notice (no toast without a stored version, one on a different version, none after a reload), `ui show`, the registry against the
daemon's list of sections, and dark and light at 1200x820 and 700x500. Screenshots go to a temporary folder. Run from the repo root after
`pnpm build` in web/ (KAGENT_DIST=<worktree>/web/dist) and `cargo build -p kagentd`."""
import asyncio, base64, json, os, re, sys, tempfile
import picker_web_lib as lib
from picker_web_lib import ROUTES, Env, report

HERE = os.path.dirname(os.path.abspath(__file__))
PNG = base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==")
HOSTILE_TEXT = "::widget{kind=iframe src=https://evil.example/x}"
LIST = {"installed": "v0.0.4", "versions": [
    {"version": "v0.0.4",
     "summaries": [{"area": "Window and look", "text": "KAgent has a page for what is new."}],
     "features": [
         {"id": "ex-page", "area": "Window and look", "title": "A page of its own", "text": "Open the page and read what changed.", "steps": ["Open Settings.", "Pick What's new."],
          "pictures": ["ex-page-1"], "notTried": False},
         {"id": "evil", "area": "Window and look", "title": "Evil <b>title</b>", "text": HOSTILE_TEXT,
          "steps": ["Open [click](https://evil.example/x) now.", "<iframe src=https://evil.example></iframe>", "![x](https://evil.example/p.png)"],
          "pictures": ["../../evil", "https://evil.example/x.png"], "notTried": True}],
     "lines": [{"area": "Voice", "text": "KAgent can talk.", "notTried": True}, {"area": "Voice", "text": "Visit https://evil.example today.", "notTried": False}]},
    {"version": "v0.0.3", "summaries": [], "features": [], "lines": [{"area": "Network", "text": "A guard for the home network.", "notTried": False}]}]}


FIXTURE = json.load(open(os.path.join(HERE, "fixtures", "whats-new-hostile.json"), encoding="utf-8"))
ROWS = [(f"h{i}", row, True) for i, row in enumerate(FIXTURE["refused"])] + [(f"a{i}", row, False) for i, row in enumerate(FIXTURE["accepted"])]
FIXTURE_LIST = {"installed": "v0.0.9", "versions": [{"version": "v0.0.9", "summaries": [], "lines": [], "features": [
    {"id": fid, "area": "Voice", "title": "Row", "text": row["text"], "steps": ["Do it."], "pictures": [], "notTried": False} for fid, row, _ in ROWS]}]}
MODE = {"fixture": False}


def whats_new_route(method, path, body):
    if path == "/api/whats-new" and method == "GET":
        return 200, FIXTURE_LIST if MODE["fixture"] else LIST
    if path == "/whats-new/ex-page-1.png":
        return 200, PNG, "image/png"
    return None


def daemon_sections():
    text = open(os.path.join(HERE, "..", "crates", "kagentd", "src", "ui.rs")).read()
    return set(re.findall(r'"([a-z-]+)"', re.search(r"const SECTIONS: \[&str; \d+\] = \[(.*?)\];", text, re.S).group(1)))


def registry_sections():
    text = open(os.path.join(HERE, "..", "web", "src", "settings", "registry.ts")).read()
    return set(re.findall(r'^    id: "([a-z-]+)",', text, re.M))


HASH = "&view=settings&section=whats-new"
TXT = lambda sel: f"document.querySelector({json.dumps(sel)})?.textContent.trim()"
# The older version the profile saw, put once per open (a reload keeps what the page saved): the init script runs again on every document.
SEED = "try { if (sessionStorage.getItem('seeded') !== sessionStorage.getItem('open')) { sessionStorage.setItem('seeded', sessionStorage.getItem('open')); localStorage.setItem('kagent.whatsNew.seen', 'v0.0.1'); } } catch (e) {}"
STORED = "localStorage.getItem('kagent.whatsNew.seen')"


async def ready(page):
    await page.until("!!document.querySelector('.wn-version')", "the list")
    await asyncio.sleep(0.3)


async def main():
    results = {}
    async with Env("kagent-whats-new", tempfile.gettempdir() + "/kagent-whats-new-shots") as env:
        page = env.page
        await env.size(1200, 820)
        results["the registry and the daemon's sections are the same ids (about and whats-new included)"] = registry_sections() == daemon_sections() and {"about", "whats-new"} <= daemon_sections()
        # The real daemon's list: the page shows what the daemon embeds, and the badge stands on the installed version.
        await env.open("dark", hash=HASH, ready=".ui-row, .wn-version, .ui-section-page")
        await ready(page)
        state_version = await page.js("fetch('/api/state', {headers: {authorization: 'Bearer abc123'}}).then(r => r.json()).then(s => s.whatsNew)")
        shown = await page.js("[...document.querySelectorAll('.wn-version')].map(v => v.dataset.version + ':' + !!v.querySelector('.ui-badge.ui-ok'))")
        results["the daemon's own list shows, newest first, with Installed on the version /api/state names"] = bool(state_version) and shown[0] == f"{state_version}:true" and all(s.endswith(":false") for s in shown[1:])
        ROUTES.append(whats_new_route)
        for theme in ("dark", "light"):
            t = theme
            # No stored version: the first run of a profile is silent and saves the installed one.
            await env.open(theme, hash="&view=settings&section=about", ready=".about-brand")
            await asyncio.sleep(0.5)
            results[f"{t}: no stored version means no toast, and the installed version is saved"] = await page.js("!document.querySelector('.toast')") and await page.js(STORED) == state_version
            link = await page.js("document.querySelector('[data-whats-new-link]')?.textContent")
            results[f"{t}: About links to the page with the version"] = link == f"What's new in {state_version}"
            await page.js("document.querySelector('[data-whats-new-link]').click()")
            await ready(page)
            results[f"{t}: the link opens /settings/whats-new"] = await page.js("location.pathname") == "/settings/whats-new"
            # The fixture list.
            await env.open(theme, hash=HASH, ready=".wn-version")
            await ready(page)
            results[f"{t}: versions come newest first"] = await page.js("[...document.querySelectorAll('.wn-version')].map(v => v.dataset.version)") == ["v0.0.4", "v0.0.3"]
            results[f"{t}: the badge Installed stands on the installed version only"] = await page.js("[...document.querySelectorAll('.wn-version')].map(v => !!v.querySelector('.ui-badge.ui-ok'))") == [True, False]
            results[f"{t}: a feature is a card with its title, text and numbered steps"] = (
                await page.js(TXT("[data-feature=ex-page] h4")) == "A page of its own" and "read what changed" in await page.js(TXT("[data-feature=ex-page] .wn-text"))
                and await page.js("[...document.querySelectorAll('[data-feature=ex-page] ol.wn-steps > li')].map(l => l.textContent.trim())") == ["Open Settings.", "Pick What's new."])
            results[f"{t}: a picture of the shipped set is drawn, and a click enlarges it and another closes it"] = await page.js("(() => { const i = document.querySelector('[data-feature=ex-page] img'); return !!i && i.complete && i.naturalWidth > 0 && i.getAttribute('src') === '/whats-new/ex-page-1.png'; })()")
            await page.js("document.querySelector('[data-feature=ex-page] .wn-pictures button').click()")
            opened = await page.js("!!document.querySelector('.wn-enlarged img')")
            await page.js("document.querySelector('.wn-enlarged').click()")
            results[f"{t}: enlarge and close"] = opened and await page.js("!document.querySelector('.wn-enlarged')")
            results[f"{t}: Also in this version holds the lines by area, with the not tried mark"] = await page.js("[...document.querySelectorAll('[data-version=\"v0.0.4\"] [data-also] li')][0].textContent") == "KAgent can talk.not tried for real yet" and "Network" in await page.js("document.querySelector('[data-version=\"v0.0.3\"] [data-also]').textContent")
            await page.shot(f"whats-new-{theme}")
            # A hostile entry is text, never markup, a link, a widget or an outside picture.
            hostile = await page.js("document.querySelectorAll('[data-feature=evil] [data-plain-text]').length")
            results[f"{t}: a hostile entry is shown as plain text (its text and its three steps)"] = hostile == 4 and HOSTILE_TEXT in await page.js(TXT("[data-feature=evil] .wn-text"))
            results[f"{t}: and draws no iframe, no link, no widget and no picture"] = await page.js("document.querySelectorAll('iframe').length === 0 && document.querySelectorAll('.wn-version a').length === 0 && document.querySelectorAll('[data-feature=evil] img, [data-feature=evil] [data-widget]').length === 0")
            results[f"{t}: no picture of the page comes from outside the shipped set"] = await page.js("[...document.querySelectorAll('.wn-version img')].every(i => new URL(i.src).origin === location.origin && new URL(i.src).pathname.startsWith('/whats-new/'))")
            results[f"{t}: a hostile line is text too"] = await page.js("[...document.querySelectorAll('[data-version=\"v0.0.4\"] [data-also] [data-plain-text]')].map(e => e.textContent)") == ["Visit https://evil.example today."]
            # ui show
            await env.open(theme, hash="&view=settings&section=model-settings", ready=".ui-row")
            await page.js("window.__emit({type: 'uiCommand', command: 'show', args: {view: 'settings', section: 'whats-new'}})")
            await ready(page)
            results[f"{t}: `ui show settings whats-new` opens the page"] = await page.js("location.pathname") == "/settings/whats-new"
            # The notice.
            await env.open(theme, hash="&view=chat", ready="#sidebar-toggle", init=SEED)
            await page.until("!!document.querySelector('.toast')", "the toast of a new version")
            toasts = await page.js("[...document.querySelectorAll('.toast')].map(x => x.textContent)")
            results[f"{t}: a different stored version shows ONE toast with the installed version and the button"] = len(toasts) == 1 and f"KAgent {state_version} is installed" in toasts[0] and "See what's new" in toasts[0] and await page.js(STORED) == state_version
            await page.js("[...document.querySelectorAll('.toast button')].find(b => b.textContent.includes(\"See what's new\")).click()")
            await ready(page)
            results[f"{t}: the button opens the page"] = await page.js("location.pathname") == "/settings/whats-new"
            await page.send("Page.reload")
            await page.until("!!document.querySelector('.wn-version')", "the page after a reload")
            await asyncio.sleep(1.0)
            results[f"{t}: after a reload there is no toast"] = await page.js("!document.querySelector('.toast')")
            # A downgrade (the stored version is newer than the installed one) is remembered and stays quiet.
            await env.open(theme, hash="&view=chat", ready="#sidebar-toggle", init=SEED.replace("'v0.0.1'", "'v9.0.0'"))
            await asyncio.sleep(1.0)
            results[f"{t}: a stored version newer than the installed one gives no toast and is replaced"] = await page.js("!document.querySelector('.toast')") and await page.js(STORED) == state_version
            # Sizes.
            for w, h in ((700, 500), (1200, 820)):
                await env.size(w, h)
                await env.open(theme, hash=HASH, ready=".wn-version")
                await ready(page)
                results[f"{t}: {w}x{h}: the page fits without sideways scrolling"] = await page.js("(() => { const p = document.querySelector('.ui-section-page'); return document.documentElement.scrollWidth <= window.innerWidth + 1 && (!p || p.scrollWidth <= p.clientWidth + 1); })()")
        # The same strings the generator and the daemon walk: the page shows the refused ones as plain text and draws the others.
        MODE["fixture"] = True
        await env.open("dark", hash=HASH, ready=".wn-version")
        await ready(page)
        shown = await page.js("Object.fromEntries([...document.querySelectorAll('[data-feature]')].map(f => [f.dataset.feature, !!f.querySelector('.wn-text[data-plain-text], .wn-text [data-plain-text]')]))")
        wrong = [row["why"] for fid, row, refused in ROWS if shown.get(fid) != refused]
        results["the page treats the shared fixture of refused and accepted text as the generator and the daemon do"] = not wrong and len(shown) == len(ROWS)
        if wrong:
            print("WRONG", wrong)
        MODE["fixture"] = False
        ROUTES.remove(whats_new_route)
        await page.send("Page.navigate", url="about:blank")
        errors = [e for e in page.errors if not ("404 (Not Found)" in e and e.endswith("/context"))]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
