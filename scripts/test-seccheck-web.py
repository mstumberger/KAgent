#!/usr/bin/env python3
"""Settings -> Security checks (security-checks.md section 13, ui-settings.md section 32): the real page, served by a real debug
kagentd on a temporary KAGENT_HOME (its own port, never 7878), in headless Chrome. No mock and no real host: the repository is made
by the suite in the daemon's temporary home, and the website is a name under `.invalid`, so its Verify is refused.

It covers: the self test; the deep audit with a model of the suite's own (seccheck_audit_web_lib.py); this computer's switch and trusted programs (seccheck_this_pc_web_lib.py), a change made elsewhere between the look and the save (seccheck_revision_web_lib.py), retests, a ticket, the downloads and the hardening guide (seccheck_s8_web_lib.py); the empty state (off), add and check a repository (finding with its caveat, accept, evidence, a changed evidence file,
a failed check, "Not checked"), the secrets check on a made-up value that must be nowhere in the page, a website with its proof instruction and a refused Verify, a server with its proof instruction (its Verify is never pressed: no ssh is started), hostile names as
plain text, Stop on a check that waits, the question after the settings were changed outside, removing with a question, keyboard and labels, no sideways scroll at 360 px, no page error.
Screenshots (360 and 1280 px, dark and light) go to KAGENT_SC_SHOTS, else a temporary folder that a clean run removes.
Run from the repo root after `cargo build -p kagentd` and `pnpm build` in web/."""
import asyncio, glob, json, os, shutil, sqlite3, subprocess, sys, tempfile, time, urllib.request

import daemon_lib
from picker_page_web_lib import dd_set
from picker_web_lib import launch_chrome, open_page, remove_profile, report
import seccheck_audit_web_lib as audit
import seccheck_decoys_web_lib as decoys
import seccheck_revision_web_lib as revision
import seccheck_s8_web_lib as s8
import seccheck_this_pc_web_lib as this_pc

PORT = int(os.environ.get("KAGENT_TEST_PORT", "8881"))
CDP = int(os.environ.get("KAGENT_TEST_CDP", "8882"))
BASE = f"http://127.0.0.1:{PORT}"
SHOTS = os.environ.get("KAGENT_SC_SHOTS") or tempfile.gettempdir() + "/kagent-sc-shots"
CAVEAT = "Found by the file name. The file was not opened"
HOSTILE = "<img src=x onerror=window.__hit=1>.pem"

SET = """((sel, value) => { const i = document.querySelector(sel);
  const proto = i.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  Object.getOwnPropertyDescriptor(proto, 'value').set.call(i, value); i.dispatchEvent(new Event('input', {bubbles: true})); })"""
CARD = "[...document.querySelectorAll('.ui-card')].find(c => c.querySelector('h3')?.textContent === %s)"
TARGET = "[...document.querySelectorAll('.sc-target')].find(c => c.querySelector('h4').textContent === %s)"
BUTTON = "[...(%s)?.querySelectorAll('button') ?? []].find(b => b.textContent.trim() === %s)"
NAMED = """[...document.querySelectorAll('.settings-detail input, .settings-detail textarea, .settings-detail button')].filter(e => {
  if (!e.getClientRects().length) return false;
  const by = e.getAttribute('aria-labelledby');
  return !(e.getAttribute('aria-label') || (by && document.getElementById(by)?.textContent) || e.closest('label')?.textContent.trim() || e.textContent.trim());
}).map(e => e.outerHTML.slice(0, 120))"""


# Made up, put together here so this file holds no key.
SECRET = "ghp_" + "Zk3mQ9vT2x" * 4


def git(repo, *args):
    env = dict(os.environ, GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_SYSTEM="/dev/null")
    subprocess.run(["git", "-C", repo, *args], check=True, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def make_repo(path):
    """A repository with a tracked `.env` and one with a hostile name; the content is never a real secret."""
    os.makedirs(path)
    for name, text in ((".env", "EXAMPLE=1\n"), (HOSTILE, "x\n"), ("readme.txt", "hello\n"), ("config.py", f'GITHUB = "{SECRET}"\n')):
        with open(os.path.join(path, name), "w") as f:
            f.write(text)
        # A key file only its owner reads: the other kind of finding is not what this suite looks at.
        os.chmod(os.path.join(path, name), 0o600)
    git(path, "init", "-q")
    git(path, "add", "-f", ".env", HOSTILE, "readme.txt", "config.py")


def prove(home, value):
    """The proof of a server as a Verify leaves it, written into the daemon's own temporary store: the suite never starts ssh."""
    db = sqlite3.connect(f"{home}/data/seccheck/seccheck.sqlite", timeout=10)
    with db:
        db.execute("UPDATE proofs SET last_success=?, how='file', problem=NULL WHERE value=?", (int(time.time()), value))
    db.close()


async def type_in(page, field, text):
    """Set the value of a textarea (a JS expression for the element) so that React hears it."""
    await page.js(f"(() => {{ const e = {field}; Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(e, {json.dumps(text)}); e.dispatchEvent(new Event('input', {{ bubbles: true }})); }})()")


async def has(page, text):
    return await page.js(f"document.querySelector('.settings-detail').innerText.includes({json.dumps(text)})")


async def wait_text(page, text, what=None, seconds=15):
    await page.until(f"(document.querySelector('.settings-detail')?.innerText ?? '').includes({json.dumps(text)})", what or text, seconds)


async def press(page, scope, label):
    """Click the button `label` inside `scope` (a JS expression for an element), once it is there and enabled."""
    find = BUTTON % (scope, json.dumps(label))
    await page.until(f"(() => {{ const b = {find}; return !!b && !b.disabled; }})()", f"the button {label}")
    await page.js(f"{find}.click()")


async def add(page, kind, value, label):
    await dd_set(page, ".ui-card [aria-label=Kind]", kind)
    await page.js(f"({SET})('input[name=sc-value]', {json.dumps(value)})")
    await page.js(f"({SET})('input[name=sc-label]', {json.dumps(label)})")
    await press(page, CARD % json.dumps("Add something to check"), "Add")


async def shots(page, name):
    """The whole page at 360 and 1280 px, dark and light; returns the widths at which something scrolls sideways."""
    wide = []
    for w in (360, 1280):
        for theme in ("dark", "light"):
            await page.send("Emulation.setDeviceMetricsOverride", width=w, height=900, deviceScaleFactor=1, mobile=False)
            await page.js(f"localStorage.setItem('kagent.theme', '{theme}'); document.documentElement.dataset.theme = '{theme}'")
            await page.settle(0.4)
            tall = await page.js("document.querySelector('.ui-section-scroll').scrollHeight - document.querySelector('.ui-section-scroll').clientHeight")
            await page.send("Emulation.setDeviceMetricsOverride", width=w, height=900 + max(0, tall), deviceScaleFactor=1, mobile=False)
            await page.settle(0.4)
            r = await page.send("Page.captureScreenshot", format="png")
            import base64
            with open(f"{SHOTS}/{name}-{w}-{theme}.png", "wb") as f:
                f.write(base64.b64decode(r["data"]))
            if await page.js("document.documentElement.scrollWidth > innerWidth + 1 || (() => { const b = document.querySelector('.ui-section-scroll'); return b.scrollWidth > b.clientWidth + 1; })()"):
                wide.append(f"{name} {w} {theme}")
    await page.send("Emulation.setDeviceMetricsOverride", width=1280, height=900, deviceScaleFactor=1, mobile=False)
    return wide


async def run(page, home, results):
    repo = os.path.join(home, "home", "shop")
    make_repo(repo)
    yours = CARD % json.dumps("Your list")
    wide = []

    await wait_text(page, "Nothing to check yet")
    results["empty: the page says what it is and that it is off"] = await has(page, "Security checks are off until you switch them on above.")
    results["empty: Not checked and its sentence are shown with no target"] = await has(page, "No findings is not proof of safety.") and await has(page, "Not built yet")
    results["the switch is off"] = not await page.js("document.querySelector('input[aria-label=\"Use security checks\"]').checked")
    wide += await shots(page, "empty")

    await page.js(f"{CARD % json.dumps('Security checks')}.querySelectorAll('input[type=checkbox]')[1].click()")
    await page.until("!!document.querySelector('[role=alertdialog]')", "the question about cloud models")
    results["letting cloud models read asks first and names the provider"] = await page.js("document.querySelector('[role=alertdialog]').innerText.includes('provider')")
    await press(page, "document.querySelector('[role=alertdialog]')", "Cancel")
    results["Cancel leaves cloud models off"] = not await page.js(f"{CARD % json.dumps('Security checks')}.querySelectorAll('input[type=checkbox]')[1].checked")

    await add(page, "repo", "/nonexistent-folder", "Nope")
    await page.until(f"!!({CARD % json.dumps('Add something to check')}).querySelector('[role=alert]')", "the refusal under the field")
    results["a folder that is not there is refused under the field, in the daemon's words"] = await has(page, "the folder does not exist")
    await add(page, "repo", repo, "My <b>shop</b>")
    name = json.dumps("My <b>shop</b>")
    mine = TARGET % name
    await page.until(f"!!({mine})", "the repository on the list")
    results["a label with markup is shown as text"] = await page.js(f"!({mine}).querySelector('b')")
    results["a repository is proven by adding it"] = await page.js(f"({mine}).innerText.includes('Proven yours')")
    results["switched off: Run is disabled and says why"] = await page.js(f"({BUTTON % (mine, json.dumps('Run: Unsafe files and settings'))}).disabled && ({mine}).innerText.includes('Switch on security checks')")
    await page.js(f"{CARD % json.dumps('Security checks')}.querySelectorAll('input[type=checkbox]')[0].click()")

    await press(page, mine, "Run: Unsafe files and settings")
    await page.until("document.querySelectorAll('.sc-finding').length === 2", "two findings", 30)
    results["the run is said in words"] = await page.js(f"({mine}).innerText.includes('Ran to the end')")
    results["the finding carries its caveat and fix"] = await has(page, CAVEAT) and await has(page, "What to do: Take it out of git")
    results["the finding shows the path"] = await page.js("[...document.querySelectorAll('.sc-finding code')].some(c => c.textContent === '.env')")
    results["a hostile file name is text, never an element"] = await page.js(f"[...document.querySelectorAll('.sc-finding code')].some(c => c.textContent === {json.dumps(HOSTILE)}) && !document.querySelector('.settings-detail img') && !window.__hit")
    results["nothing from a target is a link"] = await page.js("!document.querySelector('.settings-detail a')")

    env_item = "[...document.querySelectorAll('.sc-finding')].find(a => a.querySelector('code').textContent === '.env')"
    await press(page, env_item, "Show what was found")
    await page.until(f"!!({env_item}).querySelector('.sc-evidence')", "the evidence")
    results["the evidence opens on a click"] = await page.js(f"({env_item}).querySelector('.sc-evidence').textContent === '.env'")
    wide += await shots(page, "findings")

    await press(page, env_item, "Accept")
    accept = BUTTON % (env_item, json.dumps("Accept until then"))
    results["Accept needs a reason and a date"] = await page.js(f"({accept}).disabled")
    results["the date field holds the daemon's limits"] = await page.js(f"(() => {{ const d = ({env_item}).querySelector('input[type=date]'); const days = (new Date(d.max) - new Date(d.min)) / 86400000; return days === 179 && ({env_item}).querySelector('textarea').maxLength === 500; }})()")
    until = await page.js(f"({env_item}).querySelector('input[type=date]').max")
    await page.js(f"({SET})('textarea[name=sc-reason]', 'only example values')")
    await page.js(f"({SET})('input[name=sc-until]', {json.dumps(until)})")
    await press(page, env_item, "Accept until then")
    await page.until(f"({env_item})?.innerText.includes('Accepted until')", "accepted")
    results["an accepted finding shows the reason"] = await page.js(f"({env_item}).innerText.includes('only example values')")
    wide += await shots(page, "accepted")
    await press(page, env_item, "Open again")
    await page.until(f"!!({BUTTON % (env_item, json.dumps('Accept'))})", "open again")
    results["Open again opens it"] = True

    # The stored evidence is changed behind the daemon's back.
    pieces = glob.glob(f"{home}/data/seccheck/evidence/*/*")
    results["the evidence is stored in the data folder"] = len(pieces) == 2
    originals = {p: open(p, "rb").read() for p in pieces}
    for p in pieces:
        with open(p, "w") as f:
            f.write("changed")
    if await page.js(f"!!({env_item}).querySelector('.sc-evidence')"):
        await press(page, env_item, "Hide what was found")
    await press(page, env_item, "Show what was found")
    await page.until(f"!!({env_item}).querySelector('[role=alert]')", "the mismatch")
    results["changed evidence is shown as an error"] = await page.js(f"({env_item}).querySelector('[role=alert]').textContent.includes('cannot be trusted')")
    errors = len(page.errors)
    await press(page, mine, "Markdown")
    await page.until(f"!!({mine}).querySelector('.sc-downloads [role=alert]')", "the refused download")
    results["a report whose evidence was changed is not downloaded"] = await page.js(f"({mine}).querySelector('.sc-downloads [role=alert]').textContent.includes('no longer what was kept')")
    del page.errors[errors:]  # the refused request is in the console by design
    for p, content in originals.items():
        with open(p, "wb") as f:
            f.write(content)

    await press(page, mine, "Run: Leaked secrets in the files")
    await page.until("document.querySelectorAll('.sc-finding').length === 3", "the secret", 30)
    secret_item = "[...document.querySelectorAll('.sc-finding')].find(a => a.querySelector('code').textContent.startsWith('config.py:1'))"
    await press(page, secret_item, "Show what was found")
    await page.until(f"!!({secret_item}).querySelector('.sc-evidence')", "the evidence of the secret")
    results["a found secret is named by file, line and kind"] = await page.js(f"({secret_item}).querySelector('code').textContent.startsWith('config.py:1 [GitHub token #')")
    results["its evidence is the place, the name and the marker, no text of the line"] = await page.js(f"({secret_item}).querySelector('.sc-evidence').textContent.trim() === 'config.py:1\\nGITHUB = [secret: GitHub token]'")
    results["the value of the secret is nowhere in the page"] = not await page.js(f"document.documentElement.outerHTML.includes({json.dumps(SECRET)}) || document.body.innerText.includes({json.dumps(SECRET)})")
    wide += await shots(page, "secrets")

    tested = CARD % json.dumps("Self test")
    await press(page, tested, "Run the self test")
    await page.until(f"({tested}).querySelectorAll('.sc-selftest li').length > 0 || !!({tested}).querySelector('[role=alert]')", "the self test", 130)
    lines = await page.js(f"[...({tested}).querySelectorAll('.sc-selftest li')].map(li => li.textContent)")
    results["the self test tells each check, and none failed"] = len(lines) > 10 and not any("FAILED" in line for line in lines)

    token = await page.js("localStorage.getItem('kagent.token')")
    await s8.retests_and_ticket(page, repo, mine, results, press, BUTTON, BASE, token, SECRET)
    wide += await shots(page, "retests")
    await s8.downloads(page, os.path.join(home, "downloads"), results, press, mine, SECRET)
    await s8.guide(page, results, press, wait_text)
    wide += await shots(page, "guide")
    await s8.leave_guide(page, press)

    await audit.run(page, results, press, mine, BASE, token, SECRET)
    wide += await shots(page, "audit")

    # A check that fails: git cannot read its index.
    with open(f"{repo}/.git/index", "wb") as f:
        f.write(b"broken")
    await press(page, mine, "Run: Unsafe files and settings")
    await page.until(f"({mine}).innerText.includes('Failed')", "the failed run", 30)
    results["a failed check says why and is styled as bad"] = await page.js(f"({mine}).innerText.includes('Why: ') && ({mine}).querySelector('.sc-run .ui-badge').classList.contains('ui-bad')")
    results["a failed check fixes no finding"] = await page.js("document.querySelectorAll('.sc-finding').length === 4 && !document.querySelector('.settings-detail').innerText.includes('Fixed')")
    await wait_text(page, 'the check "Unsafe files and settings" failed')
    results["Not checked lists the failed check by name"] = await has(page, 'My <b>shop</b>: the check "Unsafe files and settings" failed')

    # A check that waits: git reads an index that is a pipe nobody writes, until Stop.
    os.remove(f"{repo}/.git/index")
    os.mkfifo(f"{repo}/.git/index")
    await press(page, mine, "Run: Unsafe files and settings")
    await press(page, mine, "Stop")
    await page.until(f"({mine}).innerText.includes('Skipped')", "the stopped run", 30)
    results["Stop ends a check that waits and it reads as skipped"] = await page.js(f"({mine}).querySelector('.sc-run').innerText.includes('stopped') && !({mine}).querySelector('.sc-run').innerText.includes('Ran to the end')")
    await wait_text(page, 'the check "Unsafe files and settings" was skipped')

    # The seal no longer matches, as after an edit of the settings file.
    results["no question while the list is the owner's own"] = not await has(page, "changed outside KAgent")
    db = sqlite3.connect(f"{home}/data/seccheck/seccheck.sqlite", timeout=10)
    with db:
        db.execute("UPDATE seal SET sha256 = 'not the seal'")
    db.close()
    await page.send("Page.navigate", url=f"{BASE}/settings/security-checks")
    await wait_text(page, "The settings file was changed outside KAgent. Look at the list, then confirm.")
    switch = "document.querySelector('input[aria-label=\"Use security checks\"]')"
    results["changed outside: it says what Confirm switches on"] = await has(page, "After Confirm these are on: security checks")
    results["changed outside: the switch counts as off"] = not await page.js(f"{switch}.checked")
    wide += await shots(page, "changed")
    await revision.confirm(page, results, press, CARD % json.dumps("Confirm your list"), BASE)
    await press(page, CARD % json.dumps("Confirm your list"), "Confirm")
    await page.until(f"!({CARD % json.dumps('Confirm your list')}) && {switch}.checked", "confirmed")
    results["Confirm takes the question away and the switch is on again"] = True

    await add(page, "site", "kagent-check.invalid", "My site")
    site = TARGET % json.dumps("My site")
    await page.until(f"!!({site})", "the site on the list")
    token = await page.js(f"[...({site}).querySelectorAll('code')].map(c => c.textContent)")
    results["the proof instruction names the file address and the line"] = token[0] == "https://kagent-check.invalid/.well-known/kagent-check.txt" and token[1].startswith("kagent-check=") and len(token[1]) == len("kagent-check=") + 32
    results["both lines have a labelled Copy button"] = await page.js(f"[...({site}).querySelectorAll('button[aria-label^=Copy]')].length === 2")
    results["a site without proof says so"] = await page.js(f"({site}).innerText.includes('Not proven yet') && ({site}).innerText.includes('Prove this site is yours.')")
    # The site checks (security-checks.md section 17): offered, and not to be run before the proof. None is ever run here.
    offered = await page.js(f"[...({site}).querySelectorAll('button')].filter(b => b.textContent.startsWith('Run: ')).map(b => [b.textContent, b.disabled])")
    results["a site offers its three checks, disabled until it is proven"] = offered == [[f"Run: {t}", True] for t in ("Certificate and TLS", "Security headers, cookies and redirects", "Files that must not be public")]
    await page.send("Browser.grantPermissions", permissions=["clipboardReadWrite", "clipboardSanitizedWrite"], origin=BASE)
    await page.js(f"({site}).querySelector('button[aria-label=\"Copy: Line in the file\"]').click()")
    await wait_text(page, "Copied")
    results["Copy copies the line"] = await page.js("navigator.clipboard.readText()") == token[1]
    errors = len(page.errors)
    await press(page, site, "Verify")
    await page.until(f"!!({site}).querySelector('[role=alert]')", "the refused Verify", 30)
    results["a failed Verify shows the daemon's sentence"] = await page.js(f"({site}).querySelector('[role=alert]').textContent") == "kagent-check.invalid could not be resolved"
    del page.errors[errors:]  # the refused request is in the console by design

    await add(page, "server", "my-server", "My server")
    server = TARGET % json.dumps("My server")
    await page.until(f"!!({server})", "the server on the list")
    # Verify and Run of a server are never pressed here: the daemon would start the real ssh.
    lines = await page.js(f"[...({server}).querySelectorAll('code')].map(c => c.textContent)")
    results["a server's proof instruction names the file and the line"] = lines[0] == "~/.kagent-check" and lines[1].startswith("kagent-check=") and len(lines[1]) == len("kagent-check=") + 32
    results["an unproven server has Verify, and each of its six checks is disabled"] = await page.js(f"(() => {{ const b = [...({server}).querySelectorAll('button')]; const runs = b.filter(x => x.textContent.startsWith('Run: ')); return runs.length === 6 && runs.every(x => x.disabled) && b.some(x => x.textContent === 'Verify'); }})()")
    # The attack signs: not offered for an unproven server. The proof is then written into the store as a Verify would have left it
    # (never a real ssh), with the feature off so that no pass can run.
    signs = f"({server}).querySelector('.sc-signs')"
    results["an unproven server offers no log watching"] = not await page.js(f"!!({signs})")
    feature = "document.querySelector('input[aria-label=\\\"Use security checks\\\"]')"
    await page.js(f"{feature}.click()")
    await page.until(f"!{feature}.checked", "switched off")
    prove(home, "my-server")
    await page.send("Page.reload")
    await page.until(f"!!({server}) && !!({signs})", "the proven server")
    watch = f"({signs}).querySelectorAll('input[type=checkbox]')"
    results["a proven server has the switch and says what is read and how often"] = await page.js(f"{watch}.length === 1 && !{watch}[0].checked && ({signs}).innerText.includes('About every 5 minutes') && ({signs}).innerText.includes('nothing is blocked')")
    await page.js(f"{watch}[0].click()")
    await page.until(f"{watch}.length === 2 && {watch}[0].checked", "watched")
    results["switched on: the proxy box, and why nothing is read"] = await page.js(f"({signs}).innerText.includes('behind a proxy') && ({signs}).innerText.includes('Not read: security checks are off')")
    await page.js(f"{watch}[1].click()")
    await page.until(f"{watch}[1].checked", "behind a proxy")
    await page.send("Page.reload")
    await page.until(f"!!({server}) && !!({signs})", "the server again")
    results["the switch and the box are kept"] = await page.js(f"[...{watch}].map(c => c.checked).join() === 'true,true'")
    await decoys.run(page, results, press, server)
    wide += await shots(page, "decoys")
    await decoys.leave(page, results, press, server)
    # This computer: only while security checks are off, so no look at this machine's processes can run.
    await this_pc.run(page, results)
    trusted = CARD % json.dumps("Trusted addresses")
    await type_in(page, f"({trusted}).querySelector('textarea')", "not-an-address")
    await press(page, trusted, "Save addresses")
    await page.until(f"!!({trusted}).querySelector('[role=alert]')", "the refusal")
    results["a bad trusted address is refused with a reason"] = await page.js(f"({trusted}).querySelector('[role=alert]').innerText.includes('not an address')")
    results["the refusal of an address stands on its own card only"] = await page.js(f"!({this_pc.CARD}).querySelector('[role=alert]')")
    await type_in(page, f"({trusted}).querySelector('textarea')", "198.51.100.7\n203.0.113.0/24")
    await press(page, trusted, "Save addresses")
    await page.until(f"(() => {{ const t = ({trusted}); return !!t && !t.querySelector('[role=alert]') && t.querySelector('button').disabled; }})()", "saved")
    await page.send("Page.reload")
    await page.until(f"!!({trusted})", "the card again")
    results["the trusted addresses are kept"] = await page.js(f"({trusted}).querySelector('textarea').value === '198.51.100.7\\n203.0.113.0/24'")
    await revision.lists(page, results, press, type_in, trusted, BASE)
    # Two switches pressed one right after the other: the list is saved whole, so the second waits until the first is read back.
    await add(page, "server", "my-other", "Other server")
    other = TARGET % json.dumps("Other server")
    await page.until(f"!!({other})", "the second server")
    prove(home, "my-other")
    await page.js(f"{watch}[0].click()")
    await page.until(f"{watch}.length === 1 && !{watch}[0].checked", "the first switched off")
    await page.send("Page.reload")
    theirs = f"({other}).querySelector('.sc-signs input[type=checkbox]')"
    await page.until(f"!!({other}) && !!{theirs} && !!({server}) && !!({signs})", "both offered")
    first = f"({watch})[0]"
    results["a second switch waits while the first is saved"] = await page.js(f"(async () => {{ {first}.click(); await new Promise(r => setTimeout(r, 0)); const held = {theirs}.disabled; {theirs}.click(); return held; }})()")
    await page.until(f"!!{theirs} && !{theirs}.disabled", "free again")
    if not await page.js(f"{theirs}.checked"):
        await page.js(f"{theirs}.click()")
    await page.until(f"{theirs}.checked && !{theirs}.disabled", "the second watched")
    await page.send("Page.reload")
    await page.until(f"!!({other}) && !!{theirs} && !!({server}) && !!({signs})", "both again")
    results["two quick switches end as the owner clicked"] = await page.js(f"{first}.checked && {theirs}.checked")
    wide += await shots(page, "targets")

    unnamed = await page.js(NAMED)
    if unnamed:
        print("   unnamed:", unnamed)
    results["every control has a name"] = not unnamed
    await page.js(f"({yours}).querySelector('button').focus()")
    await page.key("Tab", "Tab", 9)
    results["the keyboard moves through the controls"] = await page.js("document.activeElement.tagName === 'BUTTON'")

    await press(page, mine, "Remove")
    await page.until("!!document.querySelector('[role=alertdialog]')", "the question")
    results["Remove says what is deleted with the target"] = await page.js("(() => { const t = document.querySelector('[role=alertdialog]').innerText; return t.includes('findings') && t.includes('evidence') && t.includes('cannot be undone'); })()")
    await press(page, "document.querySelector('[role=alertdialog]')", "Remove")
    await page.until(f"!({mine}) && !document.querySelector('.sc-finding')", "the target and its findings gone")
    results["removing a target removes its findings"] = True
    for label in ("My site", "My server", "Other server"):
        await press(page, TARGET % json.dumps(label), "Remove")
        await page.until("!!document.querySelector('[role=alertdialog]')", "the question")
        await press(page, "document.querySelector('[role=alertdialog]')", "Remove")
        await page.until(f"!({TARGET % json.dumps(label)})", f"{label} gone")
    await wait_text(page, "Nothing to check yet")

    if wide:
        print("   sideways:", wide)
    results["no sideways scroll at 360 and 1280 px, dark and light"] = not wide


async def main():
    os.makedirs(SHOTS, exist_ok=True)
    home = tempfile.mkdtemp(prefix="kagent-sc-web-")
    profile = tempfile.mkdtemp(prefix="kagent-sc-chrome-")
    env = daemon_lib.test_env(home, PORT, GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_SYSTEM="/dev/null")
    proc = chrome = ws = None
    results = {}
    try:
        if subprocess.run(["ss", "-Hltn", f"sport = :{PORT}"], capture_output=True, text=True).stdout.strip():
            raise daemon_lib.Refused(f"port {PORT} is taken: set KAGENT_TEST_PORT to a free one")
        with open(f"{home}/daemon.log", "wb") as log:
            proc = subprocess.Popen([f"{os.getcwd()}/target/debug/kagentd", "serve"], env=env, stdout=subprocess.DEVNULL, stderr=log)
        token = ""
        for _ in range(150):
            try:
                with open(f"{home}/config/token") as f:
                    token = f.read().strip()
                urllib.request.urlopen(urllib.request.Request(f"{BASE}/api/state", headers={"Authorization": f"Bearer {token}"}), timeout=5)
                break
            except Exception:
                time.sleep(0.2)
        chrome = launch_chrome(CDP, profile)
        ws, page, reader = await open_page(CDP)
        await page.send("Page.addScriptToEvaluateOnNewDocument", source=decoys.TAP)
        await page.send("Page.addScriptToEvaluateOnNewDocument", source=f"try {{ localStorage.setItem('kagent.token', {json.dumps(token)}); }} catch (e) {{}}")
        await page.send("Emulation.setDeviceMetricsOverride", width=1280, height=900, deviceScaleFactor=1, mobile=False)
        await page.send("Page.navigate", url=f"{BASE}/settings/security-checks")
        await page.until("!!document.querySelector('.settings-detail .ui-card')", "the page", 30)
        await run(page, home, results)
        # A refused request is logged by the browser; only the refusals the checks above made on purpose are let through.
        bad = [e for e in page.errors if not ("Failed to load resource" in e and ("/seccheck/targets" in e or "/evidence/" in e))]
        # Two saves were refused on purpose: the trusted address and the program name that are none.
        refused = [e for e in bad if "status of 400" in e and e.endswith("/api/settings")]
        if len(refused) == 2:
            bad = [e for e in bad if e not in refused]
        # And two were made from an older look on purpose: a list and a confirm.
        older = [e for e in bad if "status of 409" in e and e.endswith(("/api/settings", "/seccheck/settings/confirm"))]
        if len(older) == 2:
            bad = [e for e in bad if e not in older]
        if bad:
            print("   errors:", bad[:5])
        results["no page error"] = not bad
        reader.cancel()
    finally:
        if ws:
            await ws.close()
        for p in (chrome, proc):
            if p:
                p.terminate()
                try:
                    p.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    p.kill()
                    p.wait(timeout=5)
        remove_profile(profile)
        shutil.rmtree(home, ignore_errors=True)
    code = report(results) if results else 1
    if code == 0 and not os.environ.get("KAGENT_SC_SHOTS"):
        shutil.rmtree(SHOTS, ignore_errors=True)
    sys.exit(code)


asyncio.run(main())
