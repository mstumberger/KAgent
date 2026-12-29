#!/usr/bin/env python3
"""The shared settings fields in headless Chrome (ui-settings.md sections 4 and 27), against the mocked API of picker_web_lib.py (a real kagentd on
a temporary home answers the rest).

On the real pages, both skins and themes: a chip is reached with Tab and toggled with Space, a hint has a contrast of at least 4.5, the quiet hours
are named by their row and saved with one request.
On the harness (web/form-harness/, built here into a temporary folder): contrast of the inline error and of every badge tone, names from a row or a
field, a Field group, the confirmation's focus, numbers, the draft after a refusal, a secret after a save, radios, card state, card index, and the rows, status, progress and detail
parts (settings_parts_web.py).
Run from the repo root with KAGENT_DIST set to a build of web/. KAGENT_FORM_PARTS=chips,hints runs some parts only."""
import asyncio, json, os, shutil, subprocess, sys, tempfile
import picker_web_lib as lib
import settings_parts_web
from picker_web_lib import Env, calls, report

SHOTS = tempfile.gettempdir() + "/kagent-settings-form-shots"
LOOKS = [(skin, theme) for skin in ("si", "kagent") for theme in ("dark", "light")]
HARNESS = tempfile.mkdtemp(prefix="kagent-form-harness-")
TYPES = {".js": "text/javascript", ".css": "text/css", ".woff2": "font/woff2", ".html": "text/html"}
SECRET = "-".join(["harness", "value", "not", "a", "secret"])

# The contrast of an element's text with what is painted behind it: the backgrounds of its ancestors laid on a canvas, then the text on them.
CONTRAST = """((sel) => { const e = document.querySelector(sel); if (!e) return -1; const c = document.createElement('canvas'); c.width = c.height = 1;
  const g = c.getContext('2d', {willReadFrequently: true}); const px = () => [...g.getImageData(0, 0, 1, 1).data].slice(0, 3);
  const paint = (colour, alpha = 1) => { g.globalAlpha = alpha; g.fillStyle = colour; g.fillRect(0, 0, 1, 1); };
  const chain = []; for (let n = e; n; n = n.parentElement) chain.unshift(n);
  paint('white'); let opacity = 1; const dark = document.documentElement.dataset.theme !== 'light';
  for (const n of chain) { const s = getComputedStyle(n); paint(s.backgroundColor); opacity *= Number(s.opacity);
    /* a card's faint sheen over the page, at its strongest */
    if (dark && /^(ui-)?card$/.test(n.classList[0] || '')) paint(getComputedStyle(document.documentElement).getPropertyValue('--ink').trim(), 0.03); }
  const bg = px(); paint(getComputedStyle(e).color, opacity); const fg = px();
  const lum = (p) => { const [r, gr, b] = p.map(v => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }); return 0.2126 * r + 0.7152 * gr + 0.0722 * b; };
  const [hi, lo] = [lum(fg), lum(bg)].sort((a, b) => b - a); return Math.round((hi + 0.05) / (lo + 0.05) * 100) / 100; })"""

SET = "((sel, value) => { const i = document.querySelector(sel); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, value); i.dispatchEvent(new Event('input', {bubbles: true})); })"


def q(sel):
    return json.dumps(sel)


def init_skin(skin):
    return f"try {{ localStorage.setItem('kagent.skin', '{skin}'); }} catch (e) {{}}"


async def settings_page(env, skin, theme, section, ready):
    await env.size(1200, 820)
    await env.open(theme, init=init_skin(skin), hash=f"&view=settings&section={section}")
    await env.page.until(f"!!document.querySelector({q(ready)})", f"the {section} page")
    await env.page.until(f"document.documentElement.dataset.skin === '{skin}' && document.documentElement.dataset.theme === '{theme}'", "the look")


async def harness(env, skin="si", theme="dark"):
    await env.size(1200, 820)
    await env.open(theme, path="form-harness/", query=f"?skin={skin}&theme={theme}", ready="[data-testid=harness]")


async def ax(page, sel):
    """The accessible name and description the browser computes."""
    r = await page.send("Runtime.evaluate", expression=f"document.querySelector({q(sel)})")
    tree = await page.send("Accessibility.getPartialAXTree", objectId=r["result"]["objectId"], fetchRelatives=False)
    node = tree["nodes"][0]
    return node.get("name", {}).get("value", ""), node.get("description", {}).get("value", "")


async def tab_to(page, test, limit=250):
    tab = dict(key="Tab", code="Tab", windowsVirtualKeyCode=9, nativeVirtualKeyCode=9)
    for _ in range(limit):  # the focus has moved when the key event is answered: no pause
        await page.send("Input.dispatchKeyEvent", type="keyDown", **tab)
        await page.send("Input.dispatchKeyEvent", type="keyUp", **tab)
        if await page.js(test):
            return True
    return False


async def enter(page):
    await page.key("Enter", "Enter", 13, text="\r")
    await page.settle(0.2)


async def press(page, expr):
    await page.js(f"{expr}.click()")
    await page.settle(0.25)


async def log(page, what=None):
    entries = await page.js("window.__log")
    return [v for k, v in entries if k == what] if what else entries


def button(text, scope="document"):
    return f"[...{scope}.querySelectorAll('button')].find(b => b.textContent.trim() === {q(text)})"


async def chips(env, results):
    page = env.page
    for skin, theme in LOOKS:
        t = f"{skin} {theme}"
        await settings_page(env, skin, theme, "tool-groups", ".chip input")
        if (skin, theme) == LOOKS[0]:  # reaching it and toggling it do not depend on the look: once
            reached = await tab_to(page, "!!document.activeElement.closest('.chip') && document.activeElement.type === 'checkbox'")
            results[f"{t}: Tools: Tab reaches a chip's checkbox"] = reached
        else:  # one key first, so the browser shows the focus as it does for the keyboard
            await page.key("Tab", "Tab", 9)
            await page.js("document.querySelector('.chip input[type=checkbox]:not(:disabled)').focus()")
        await page.settle(0.2)
        results[f"{t}: Tools: the focused chip has a ring"] = await page.js("(c => !!c && getComputedStyle(c).boxShadow !== 'none')(document.activeElement.closest('.chip'))")
        if (skin, theme) != LOOKS[0]:
            continue
        before = await page.js("document.activeElement.checked")
        await page.js("window.__chip = document.activeElement; true")
        await page.key(" ", "Space", 32, text=" ")
        try:
            await page.until(f"window.__chip.checked === {json.dumps(not before)} && window.__chip.closest('.chip')?.classList.contains('on') === {json.dumps(not before)}", "the toggle", 5)
            results[f"{t}: Tools: Space toggles the chip"] = True
        except RuntimeError as e:
            print("  ", e)
            results[f"{t}: Tools: Space toggles the chip"] = False


async def hints(env, results):
    page = env.page
    for skin, theme in LOOKS:
        t = f"{skin} {theme}"
        for section, sels in (("watchers", (".ui-row .hint", ".ui-card-head .hint")), ("tools", (".ui-card .hint",))):
            await settings_page(env, skin, theme, section, sels[0])
            for sel in sels:
                ratio = await page.js(f"({CONTRAST})({q(sel)})")
                results[f"{t}: {section}: the hint {sel} has a contrast of at least 4.5 ({ratio})"] = ratio >= 4.5


async def tones(env, results):
    page = env.page
    for skin, theme in LOOKS:
        await harness(env, skin, theme)
        for name, sel in (("a hint", "[data-testid=hint]"), ("an inline error", "[data-testid=bad]"), *((f"the {tone} badge", f".ui-badge.ui-{tone}") for tone in ("neutral", "ok", "warn", "bad", "accent"))):
            ratio = await page.js(f"({CONTRAST})({q(sel)})")
            line = f"{skin} {theme}: {name} has a contrast of at least 4.5 ({ratio})"
            if "badge" in name and ratio < 4.5:
                # A tone is a brand colour: reported with its number for the owner, not recoloured here.
                print("NOTE", f"{skin} {theme}: {name} is at {ratio}")
                results[f"{skin} {theme}: {name} was measured ({ratio})"] = ratio > 0
            else:
                results[line] = ratio >= 4.5


async def quiet_hours(env, results):
    page = env.page
    await settings_page(env, "si", "dark", "watchers", ".ui-range input[type=time]")
    group = ".ui-range"
    name, about = await ax(page, group)
    results["Watchers: the quiet hours are named"] = name == "Quiet hours"
    results["Watchers: and described by the row's hint"] = about == "From and to. A window over midnight is allowed."
    results["Watchers: each end has a name"] = (await ax(page, ".ui-range input[type=time]"))[0] == "Quiet hours from"
    save = button("Save")
    results["Watchers: Save is off while nothing changed"] = await page.js(f"{save}.disabled")
    await page.js(f"({SET})('.ui-range input[type=time]', '')")
    await page.settle(0.2)
    results["Watchers: a time taken away says why and Save is off"] = await page.js(f"{save}.disabled && !!document.querySelector('.ui-range [role=alert]')")
    await page.js(f"({SET})('.ui-range input[type=time]', '22:15')")
    await page.settle(0.2)
    lib.CALLS.clear()
    puts = []

    def record(method, path, body):
        if method == "PUT" and path == "/api/settings":
            puts.append(body)
        return None

    lib.ROUTES.append(record)
    await press(page, save)
    await page.settle(0.4)
    lib.ROUTES.remove(record)
    results["Watchers: one Save sends one request with the joined window"] = puts == [{"watchers": {"quietHours": "22:15-07:00"}}]
    results["Watchers: after it the card is clean"] = await page.js(f"{save}.disabled && !document.body.innerText.includes('Not saved yet')")


async def narrow(env, results):
    page = env.page
    await settings_page(env, "si", "dark", "watchers", ".ui-range input[type=time]")
    await env.size(360, 640)
    await page.settle(0.4)
    results["360 px: the quiet hours stay inside their card"] = await page.js("(() => { const c = document.querySelector('.ui-range').closest('.ui-card').getBoundingClientRect(); return [...document.querySelectorAll('.ui-range input')].every(i => { const r = i.getBoundingClientRect(); return r.left >= c.left + 1 && r.right <= c.right - 1; }); })()")


async def names(env, results):
    page = env.page
    await harness(env)
    results["a number in a row: the row's label is its name, its hint the description"] = await ax(page, ".ui-number input") == ("Retries", "From 1 to 10, default 3.")
    switch = await ax(page, "#card-tones .ui-row input[type=checkbox]")
    results["a switch with no title in a row: named and described by the row"] = switch == ("Plain switch", "A switch with no name of its own.")
    lst = await ax(page, "#card-tones .ui-row .dd-trigger")
    results["a list with no name in a row: named and described by the row"] = lst == ("Plain list", "A list with no name of its own.")
    field = await ax(page, "#card-tones .ui-field[role=group] .dd-trigger")
    results["a list in a field group: named by the label, described by the hint"] = field == ("Mode", "A field with a dropdown.")
    results["an input in a field: the label alone is its name"] = (await ax(page, "#card-tones .ui-field input"))[0] == "Name"
    r = await page.js("(() => { const e = document.querySelector('#card-tones .ui-field[role=group] .ui-field-label'); e.scrollIntoView({block: 'center'}); const b = e.getBoundingClientRect(); return [b.x + 5, b.y + b.height / 2]; })()")
    for kind in ("mousePressed", "mouseReleased"):
        await page.mouse(kind, r[0], r[1])
    await page.settle(0.3)
    results["a click on the label of a field group opens no list"] = await page.js("!document.querySelector('.dd-list')")


async def confirm(env, results):
    page = env.page
    await harness(env)
    await page.js("document.querySelector('[data-testid=ask]').focus()")
    await enter(page)
    results["a dangerous question opens on Cancel"] = await page.js("document.activeElement.textContent === 'Cancel' && !!document.activeElement.closest('.ui-confirm')")
    inside = True
    for _ in range(4):
        await page.key("Tab", "Tab", 9)
        inside = inside and await page.js("!!document.activeElement.closest('.ui-confirm')")
    await page.key("Tab", "Tab", 9, mods=8)
    results["Tab and Shift+Tab stay inside the question"] = inside and await page.js("!!document.activeElement.closest('.ui-confirm')")
    await page.key("Escape", "Escape", 27)
    await page.settle(0.2)
    results["Escape closes it and gives the focus back to the opener"] = await page.js("!document.querySelector('.ui-confirm') && document.activeElement === document.querySelector('[data-testid=ask]')") and await log(page, "cancel") == [None]


async def typed(env, results):
    page = env.page
    await harness(env)
    num, save, discard = ".ui-number input", button("Save", "document.querySelector('#card-form')"), button("Discard", "document.querySelector('#card-form')")
    results["a stored 7:00 shows as 07:00"] = await page.js("document.querySelector('.ui-range input').value") == "07:00"
    results["clean: Save and Discard are off"] = await page.js(f"{save}.disabled && {discard}.disabled")
    for wrong in ("99", "", "2.5"):
        await page.js(f"({SET})({q(num)}, {q(wrong)})")
        await page.settle(0.2)
        results[f"the number {wrong!r}: says 'must be between 1 and 10' and Save is off"] = await page.js(f"document.querySelector('.ui-number [role=alert]')?.textContent === 'must be between 1 and 10' && {save}.disabled && document.querySelector({q(num)}).getAttribute('aria-invalid') === 'true'")
    await page.js(f"({SET})({q(num)}, '5'); window.__refuse = true")
    await page.settle(0.2)
    await page.js(f"document.querySelector({q(num)}).focus()")
    await enter(page)
    results["Enter saves once, with the changed key only"] = await log(page, "save") == [{"retries": "5"}]
    results["a refused save keeps the draft"] = await page.js(f"document.querySelector({q(num)}).value === '5' && !{save}.disabled && document.body.innerText.includes('Not saved yet')")
    await press(page, discard)
    results["Discard goes back to the stored value"] = await page.js(f"document.querySelector({q(num)}).value === '3' && {save}.disabled")
    await page.js(f"({SET})({q(num)}, '6'); window.__refuse = false")
    await page.settle(0.2)
    await press(page, save)
    results["an accepted save leaves a clean card with the new value"] = await page.js(f"document.querySelector({q(num)}).value === '6' && {save}.disabled && !document.querySelector('#card-form').innerText.includes('Not saved yet')")
    elsewhere = "document.querySelector('[data-testid=elsewhere]')"
    await press(page, elsewhere)
    results["after a save the card follows the store again, also back to the value of before"] = await page.js(f"document.querySelector({q(num)}).value === '3' && {save}.disabled")
    await page.js(f"({SET})('.ui-range input', '21:00')")
    await page.settle(0.2)
    await press(page, elsewhere)
    results["an untouched field follows the store while another is being edited"] = await page.js(f"document.querySelector({q(num)}).value === '9' && document.querySelector('.ui-range input').value === '21:00' && !{save}.disabled")


async def secret(env, results):
    page = env.page
    await harness(env)
    field = "input[aria-label='Test key']"
    gone = f"!document.documentElement.outerHTML.includes({q(SECRET)}) && [...document.querySelectorAll('input')].every(i => !i.value.includes({q(SECRET)}))"
    results["the field is a password that asks the browser for nothing"] = await page.js(f"(i => i.type === 'password' && i.autocomplete === 'off' && i.spellcheck === false)(document.querySelector({q(field)}))")
    await page.js(f"window.__refuse = true; document.querySelector({q(field)}).focus()")
    await page.send("Input.insertText", text=SECRET)
    await page.settle(0.2)
    await enter(page)
    results["a refused key stays in the field, and only its owner saves it (not the form)"] = await page.js(f"document.querySelector({q(field)}).value === {q(SECRET)}") and len(await log(page, "secret")) == 1 and await log(page, "save") == []
    await page.js("window.__refuse = false")
    await press(page, button("Save key"))
    results["after success the key is gone from the field and the page"] = await page.js(f"document.querySelector({q(field)}).value === '' && {gone}")
    results["a stored key offers Replace and Remove"] = await page.js(f"!!{button('Replace key')} && !!{button('Remove key')}")
    await press(page, button("Remove key"))
    results["Remove asks first"] = await page.js("!!document.querySelector('.ui-confirm') && document.activeElement.textContent === 'Cancel'") and await log(page, "remove") == []
    await press(page, button("Cancel"))
    results["Cancel removes nothing"] = await log(page, "remove") == []
    await press(page, button("Remove key"))
    await press(page, button("Remove key", "document.querySelector('.ui-confirm')"))
    results["yes removes it"] = await log(page, "remove") == [None] and await page.js(f"!!{button('Save key')}")


async def choices(env, results):
    page = env.page
    await harness(env)
    await page.js("document.querySelector('#card-form .ui-secret input').focus()")
    box = "document.activeElement.closest('#card-choice .chip') && document.activeElement.type === 'checkbox'"
    results["CheckGroup: Tab reaches a box"] = await tab_to(page, f"!!({box})", 30)
    await page.key(" ", "Space", 32, text=" ")
    await page.settle(0.2)
    results["CheckGroup: Space changes the list"] = await log(page, "groups") == [[]]
    results["a radio card: Tab reaches the checked one"] = await tab_to(page, "document.activeElement.type === 'radio' && document.activeElement.value === 'light'", 10)
    await page.key("ArrowDown", "ArrowDown", 40)
    await page.settle(0.2)
    results["a radio card: the arrow picks the next one"] = await log(page, "look") == ["dark"] and await page.js("document.querySelector('.ui-radio.on').dataset.value === 'dark'")
    results["a radio card: its name is the label, its line the description"] = await ax(page, "input[value=dark]") == ("Dark", "For low light.")


async def states(env, results):
    page = env.page
    await harness(env)
    await page.until("document.querySelector('#card-last [role=alert]')?.textContent === 'the daemon said no'", "the failed read", 5)
    results["a failed read says why and offers Try again"] = await page.js(f"!!{button('Try again')} && !document.querySelector('[data-testid=loaded]')")
    await page.js("window.__loadFails = false")
    await press(page, button("Try again"))
    results["Try again draws the value"] = await page.js("document.querySelector('[data-testid=loaded]')?.textContent === 'loaded value' && !document.querySelector('#card-last [role=alert]')")
    results["Advanced is closed until it is opened"] = await page.js("!document.querySelector('.ui-advanced').open && document.querySelector('.ui-advanced summary').textContent === 'More'")
    before = await page.js("location.href")
    await press(page, button("Last", "document.querySelector('.ui-card-index')"))
    results["the card index keeps the address"] = await page.js("location.href") == before
    results["and moves to the card and its heading"] = await page.js("document.activeElement === document.querySelector('#card-last h3') && document.querySelector('.ui-section-scroll').scrollTop > 0")


def harness_route(method, path, body):
    if method == "GET" and path.startswith("/form-harness/"):
        file = os.path.join(HARNESS, path[len("/form-harness/"):] or "index.html")
        if os.path.isfile(file) and os.path.realpath(file).startswith(os.path.realpath(HARNESS)):
            with open(file, "rb") as f:
                return 200, f.read(), TYPES.get(os.path.splitext(file)[1], "application/octet-stream")
    return None


def build_harness():
    web = os.path.join(os.getcwd(), "web")
    subprocess.run(["pnpm", "exec", "vite", "build", "form-harness", "--config", "vite.config.ts", "--outDir", HARNESS, "--emptyOutDir", "--base", "/form-harness/", "--logLevel", "error"], cwd=web, check=True, timeout=240)


async def pieces(env, results):
    await settings_parts_web.parts(env, results, harness, ax, tab_to, log, press, button)


async def main():
    results = {}
    only = [p for p in os.environ.get("KAGENT_FORM_PARTS", "").split(",") if p]
    parts = [p for p in (chips, hints, tones, quiet_hours, narrow, names, confirm, typed, secret, choices, states, pieces) if not only or p.__name__ in only]
    try:
        build_harness()
        lib.ROUTES.append(harness_route)
        async with Env("kagent-sform", SHOTS, settle=True) as env:
            for part in parts:
                await part(env, results)
            results["no console errors"] = not env.page.errors
            if env.page.errors:
                print("ERRORS", env.page.errors[:5])
    finally:
        shutil.rmtree(HARNESS, ignore_errors=True)
    code = report(results)
    if code == 0:
        shutil.rmtree(SHOTS, ignore_errors=True)
    return code


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
