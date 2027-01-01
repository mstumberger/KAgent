"""The part of test-seccheck-web.py for security-checks.md section 19.8: the decoy paths of a watched server, the lines for robots.txt
and nginx, the questions before they are replaced or removed, and that a snapshot of the page (what the `ui` tool gives a model) holds
no path. Nothing is sent to any server."""
import json
import re

# Keeps the page's sockets, so a `uiCommand` can be handed to the page as the daemon would send it, and the snapshot it answers with.
TAP = """(() => {
  window.__socks = []; window.__snaps = [];
  const W = window.WebSocket;
  window.WebSocket = class extends W { constructor(...a) { super(...a); window.__socks.push(this); } };
  const f = window.fetch;
  window.fetch = (url, init) => { if (String(url).includes('/api/ui/snapshot/')) window.__snaps.push(String(init?.body)); return f(url, init); };
})()"""

PATH = re.compile(r"^/(backup|old|export|private|staging|internal|archive|dump)-[a-z0-9]{12}(/|\.zip|\.sql|\.bak)$")
DIALOG = "document.querySelector('[role=alertdialog]')"


async def lines(page, box, label):
    return await page.js(f"""(() => {{ const b = ({box}).querySelector('button[aria-label="Copy: {label}"]'); return b ? b.previousElementSibling.textContent.split('\\n') : []; }})()""")


async def snapshot(page):
    """The text of the page as the daemon would get it."""
    await page.js("""(() => { window.__snaps.length = 0; const s = window.__socks.filter(x => x.url.includes('/ws')).pop();
        s.dispatchEvent(new MessageEvent('message', { data: JSON.stringify({ type: 'uiCommand', command: 'snapshot', args: { requestId: 'suite' } }) })); })()""")
    await page.until("window.__snaps.length === 1", "the snapshot")
    return json.loads(await page.js("window.__snaps[0]"))["text"]


async def run(page, results, press, server):
    box = f"({server}).querySelector('.sc-decoys')"
    await page.until(f"!!({box})", "the decoy box")
    results["a watched server is offered decoy paths, none made by itself"] = await page.js(f"({box}).innerText.includes('Make decoy paths') && !({box}).querySelector('code')")
    await press(page, box, "Make decoy paths")
    await page.until(f"({box})?.querySelectorAll('code').length === 2", "the lines")
    robots = await lines(page, box, "Lines for robots.txt")
    paths = [line.removeprefix("Disallow: ") for line in robots[1:]]
    results["four decoys in the lines for robots.txt"] = robots[0] == "User-agent: *" and len(paths) == 4 and len(set(paths)) == 4 and all(PATH.match(p) for p in paths)
    nginx = await lines(page, box, "Lines for nginx")
    want = [f'location = {p} {{ default_type text/plain; return 403 "Automated testing of this site is not authorised. Stop.\\n"; }}' for p in paths]
    results["one nginx line for each, with the notice"] = nginx == want
    said = await page.js(f"({box}).innerText")
    results["the page says how to try it and that the lines were not tried"] = "To try it" in said and "not tried on a" in said
    results["the page says the first look reads nothing and when the alert comes"] = "the first look after switching on reads nothing" in said and "at the next look (5 to 20 minutes)" in said
    # The suite has the feature off and the server behind a proxy here.
    results["the box says that nothing is being read, and why"] = "Nothing is being read right now" in said and "security checks are off" in said
    results["behind a proxy: one open alert covers later touches"] = "One open alert covers every later touch until you acknowledge it." in said
    text = await snapshot(page)
    results["a snapshot of the page holds the box and no decoy path"] = "Decoy paths" in text and not any(p.strip("/") in text for p in paths) and "Disallow" not in text
    results["the lines stay on the page after a snapshot"] = await lines(page, box, "Lines for robots.txt") == robots
    await page.send("Page.reload")
    await page.until(f"!!({server}) && ({box})?.querySelectorAll('code').length === 2", "the decoys again")
    results["the decoys are kept"] = await lines(page, box, "Lines for robots.txt") == robots
    await press(page, box, "Make new ones")
    await page.until(f"!!{DIALOG}", "the question")
    results["new decoys are asked about first"] = await page.js(f"{DIALOG}.innerText.includes('stop raising alerts')")
    await press(page, DIALOG, "Cancel")
    results["Cancel keeps them"] = await lines(page, box, "Lines for robots.txt") == robots
    await press(page, box, "Make new ones")
    await page.until(f"!!{DIALOG}", "the question")
    await press(page, DIALOG, "Make new ones")
    changed = f"""(() => {{ const c = ({box})?.querySelector('code'); return !!c && !c.textContent.includes({json.dumps(paths[0])}); }})()"""
    await page.until(changed, "new decoys")
    results["new ones replace the old"] = not set(await lines(page, box, "Lines for robots.txt")) & set(robots[1:])


async def leave(page, results, press, server):
    box = f"({server}).querySelector('.sc-decoys')"
    await press(page, box, "Remove decoy paths")
    await page.until(f"!!{DIALOG}", "the question")
    await press(page, DIALOG, "Remove")
    await page.until(f"!!({box}) && !({box}).querySelector('code')", "removed")
    results["Remove takes the decoys away"] = await page.js(f"({box}).innerText.includes('Make decoy paths')")
