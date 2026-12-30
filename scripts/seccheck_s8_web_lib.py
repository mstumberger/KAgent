"""The part of test-seccheck-web.py for security-checks.md section 20: retests, a ticket, the four downloads and the hardening guide, on
the real page. The zip is opened with Python's zipfile and checked against its manifest."""
import asyncio, glob, hashlib, json, os, urllib.request, zipfile

from picker_page_web_lib import dd_set

NOTICE = "No findings is not proof of safety."
ITEM = "[...document.querySelectorAll('.sc-finding')].find(a => a.querySelector('code').textContent.startsWith('config.py:1'))"
SELECT = ".sc-finding[aria-label*='config.py:1'] [aria-label='Project for the ticket']"


async def downloaded(folder, ext, seconds=20):
    """The one finished download with this ending."""
    for _ in range(int(seconds * 10)):
        found = glob.glob(f"{folder}/kagent-security-t_*.{ext}")
        if found:
            return found[0]
        await asyncio.sleep(0.1)
    raise RuntimeError(f"no {ext} file was downloaded: {os.listdir(folder)}")


def archive_holds_its_manifest(path):
    with zipfile.ZipFile(path) as z:
        if z.testzip() is not None:
            return False
        manifest = json.loads(z.read("manifest.json"))
        entries = manifest["entries"]
        if manifest["formatVersion"] != 1 or sorted(z.namelist()) != sorted([e["name"] for e in entries] + ["manifest.json"]):
            return False
        for e in entries:
            data = z.read(e["name"])
            if len(data) != e["bytes"] or hashlib.sha256(data).hexdigest() != e["sha256"]:
                return False
            if len(e["name"]) == 64 and e["name"] != e["sha256"]:
                return False
        return {"report.md", "findings.json", "findings.csv"} <= set(z.namelist())


async def retests_and_ticket(page, repo, card, results, press, button, base, token, secret):
    async def retested(count, word):
        await press(page, ITEM, "Retest")
        await page.until(f"({ITEM}).querySelectorAll('.sc-retests li').length === {count} && ({ITEM}).querySelector('.sc-retests li').innerText.includes({json.dumps(word)})", f"retest {count}: {word}", 30)

    config = f"{repo}/config.py"
    with open(config) as f:
        kept = f.read()
    # A retest of a server proves it again, which can take long: the section has to know, so it looks again and Stop shows. No ssh is
    # started here, so the request is held in the page and what the section does meanwhile is looked at.
    await page.js("""(() => { const real = window.fetch; window.__looks = 0; window.fetch = async (url, init) => {
        if (String(url).includes('/retest')) await new Promise(go => { window.__go = () => { window.fetch = real; go(); }; });
        else if (window.__go && String(url).endsWith('/api/seccheck')) window.__looks += 1;
        return real(url, init); }; })()""")
    await press(page, ITEM, "Retest")
    held = f"[...({card}).querySelectorAll('button')].filter(b => b.textContent.startsWith('Run: ')).every(b => b.disabled)"
    await asyncio.sleep(2.5)
    results["while a retest runs the section holds its target and looks again, so Stop can show"] = await page.js(f"({held}) && window.__looks >= 2")
    await page.js("window.__go()")
    await page.until(f"({ITEM}).querySelectorAll('.sc-retests li').length === 1", "retest 1 after the held one", 30)
    results["the held retest is recorded once it is let go"] = await page.js(f"({ITEM}).querySelector('.sc-retests li').innerText.includes('Still there')")
    with open(config, "w") as f:
        f.write("GITHUB\0\n")
    await retested(2, "Not checked")
    results["a retest that could not read the place says so and leaves it open"] = await page.js(f"({ITEM}).innerText.includes('did not read the place') && ({ITEM}).innerText.includes('Open')")
    with open(config, "w") as f:
        f.write("GITHUB = None\n")
    await retested(3, "Not found any more")
    results["a retest that no longer finds it sets it fixed"] = await page.js(f"[...({ITEM}).querySelectorAll('.sc-head .ui-badge')].some(b => b.textContent === 'Fixed')")
    with open(config, "w") as f:
        f.write(kept)
    await retested(4, "Still there")
    results["the retests are listed newest first and each stays"] = await page.js(f"[...({ITEM}).querySelectorAll('.sc-retests li .ui-badge')].map(b => b.textContent).join('|') === 'Still there|Not found any more|Not checked|Still there'")
    results["what was found does not mix in the retests"] = await page.js(f"(async () => {{ const b = {button % (ITEM, json.dumps('Show what was found'))}; if (!b) return true; b.click(); await new Promise(r => setTimeout(r, 800)); return !({ITEM}).querySelector('.sc-evidence').textContent.includes('result:'); }})()")

    make = button % (ITEM, json.dumps("Make a ticket"))
    results["no project is guessed: the ticket button waits for one"] = await page.js(f"({make}).disabled")
    await dd_set(page, SELECT, "inbox")
    await press(page, ITEM, "Make a ticket")
    await page.until(f"({ITEM}).innerText.includes('was made')", "the ticket")
    await press(page, ITEM, "Make a ticket")
    await page.until(f"({ITEM}).innerText.includes('already has an open ticket')", "the second click")
    request = urllib.request.Request(f"{base}/api/tickets", headers={"Authorization": f"Bearer {token}"})
    tickets = json.load(urllib.request.urlopen(request, timeout=10))["tickets"]
    text = json.dumps(tickets)
    results["one ticket, marked as from the checks, with no line of the evidence"] = (
        len(tickets) == 1 and tickets[0]["labels"] == ["seccheck"] and tickets[0]["outsideText"] is True
        and "Finding: `f_" in tickets[0]["description"] and secret not in text and "GITHUB =" not in text
    )
    results["the finding names its ticket"] = await page.js(f"({ITEM}).querySelector('.sc-ticket').textContent === 'Ticket: {tickets[0]['key']}'")


async def downloads(page, folder, results, press, target, secret):
    os.makedirs(folder, exist_ok=True)
    await page.send("Page.setDownloadBehavior", behavior="allow", downloadPath=folder)
    for scope, of in ((ITEM, "finding"), (target, "report")):
        texts = {}
        for name, ext in (("Markdown", "md"), ("JSON", "json"), ("CSV", "csv"), ("Zip", "zip")):
            await press(page, scope, name)
            path = await downloaded(folder, ext)
            if ext == "zip":
                results[f"the zip of the {of} opens and matches its manifest"] = archive_holds_its_manifest(path)
            else:
                with open(path, newline="") as f:
                    texts[ext] = f.read()
            os.remove(path)
        results[f"the {of} downloads as Markdown, JSON and CSV with the sentence and no secret"] = (
            all(NOTICE in t and secret not in t for t in texts.values()) and json.loads(texts["json"])["formatVersion"] == 1 and texts["csv"].startswith('"id","target",')
        )


async def guide(page, results, press, wait_text):
    detail = "document.querySelector('.settings-detail')"
    await press(page, detail, "Hardening guide")
    await page.until("document.querySelectorAll('.sc-guide > li').length > 0", "the guide")
    items = "[...document.querySelectorAll('.sc-guide > li')]"
    results["the guide lists its points, each with a check or by hand"] = await page.js(f"{items}.length === 24 && {items}.filter(li => li.querySelector('.ui-badge').textContent === 'By hand').length === 10")
    said = await page.js("[...document.querySelectorAll('.sc-guide > li ul li')].map(li => li.textContent)")
    results["a covered point shows each target's last result, never safe"] = any("shop" in s and "last run found" in s for s in said) and any(s.endswith(": not run") for s in said) and not any("safe" in s.lower() for s in said)
    results["a label in the guide is text"] = await page.js("!document.querySelector('.sc-guide b')")


async def leave_guide(page, press):
    await press(page, "document.querySelector('.settings-detail')", "Back to the checks")
    await page.until("!!document.querySelector('.sc-finding') && !document.querySelector('.sc-guide')", "the checks again")
