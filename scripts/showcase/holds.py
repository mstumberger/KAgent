"""Showcase scenes of the area Settings and safety and Other programs: instruction files of other agents, a captured page that waits for
review, and the Telegram line for a card nobody answered. The answers are those of the UI suites; the suites' hostile test text
(a script tag, a tracking image) is replaced by ordinary text, because a picture shows the happy flow."""
import json
from showcase import borrow, scene

ins, INS_ROUTES = borrow("test-instructions-import-web.py")
imports, _ = borrow("test-mcp-import-web.py")
tg, TG_ROUTES = borrow("test-telegram-web.py")
PREVIEWS = {"1111111111111111": ["Always answer in Slovene.", "Keep answers short.", "Ask before you delete anything."], "2222222222222222": ["Run the gate before a pull request.", "Tests live next to the code."]}


def offers():
    imports.SCAN.update(imports.scan_of(True))
    ins.fresh()
    for f in ins.STATE["files"]:
        if f["key"] in PREVIEWS:
            f.update(preview=PREVIEWS[f["key"]], refs=[], ignored=[], secrets=0, hidden=0, cut=0)
        if f["key"] == "4444444444444444":
            f.update(refusal="holds text that looks like a secret after masking: KAgent keeps no secret in memory")


async def look(page):
    await page.until("!!document.querySelector('[data-instruction-note]')", "the instruction files card")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent.trim() === 'Look for instruction files').click()")
    await page.until("document.querySelectorAll('[data-instruction-offer]').length === 4", "four files")
    await page.js("document.querySelector('[data-instruction-note]').closest('.ui-card').scrollIntoView({block: 'start'})")


def captured():
    ins.fresh()
    m = ins.capture_mem()
    m.update(content="> The zebra vault opens with a key and a quiet word.\n\nSource: Zebra vault, example.org", stale=False, description="Zebra vault")
    ins.STATE["memories"] = [m]


async def open_capture(page):
    await page.until("!!document.querySelector('.mem-folder')", "the memory tree")
    await page.js("document.querySelector('.mem-folder[data-folder=\"review\"] .mem-folder-row').click()")
    leaf = f"document.querySelector('.mem-leaf[data-memory={ins.CAP}]')"
    await page.until(f"!!{leaf}", "the capture under Needs review")
    await page.js(f"{leaf}.click()")
    await page.until("!![...document.querySelectorAll('.mem-actions button')].find(b => b.textContent.trim() === 'Accept')", "Accept")


def telegram():
    tg.STATE.update(paired=True, strangers=0, last=None, token=True, enabled=True)
    tg.view_owner = None


SETTINGS = {"telegram": {"enabled": True, "notifyUnanswered": True}}


async def to_telegram(page):
    await page.until("!!document.querySelector('.tg-status')", "the Telegram page")
    await page.until("!!document.querySelector('[data-fact=owner]')", "the owner line")
    await page.js("""(() => { const sc = document.querySelector('.ui-section-scroll'); const t = [...document.querySelectorAll('[title], [aria-label]')].find(e => (e.getAttribute('title') || e.getAttribute('aria-label')) === 'Tell me about a card nobody answered');
        sc.scrollTop += t.getBoundingClientRect().top - sc.getBoundingClientRect().top - 200; })()""")


def no_notes(method, path, body):
    """The suite's note about a link that is not followed reads like an error in a picture: the files only."""
    out = INS_ROUTES[0](method, path, body)
    if out and path == "/api/import/instructions" and method == "GET":
        out = (out[0], dict(out[1], notes=[]))
    return out


def alex(method, path, body):
    out = tg.route(method, path, body)
    if out and path == "/api/telegram" and method == "GET" and out[1].get("owner"):
        out = (out[0], dict(out[1], owner={"firstName": "Alex", "userId": 42}))
    return out


SCENES = [
    scene("import-instructions-1", "Nothing in these files is followed", hash="&view=settings&section=import", ready=".ui-section-scroll", before=offers, after=look, handlers=[no_notes, imports.import_route]),
    scene("capture-held-1", "Zebra vault", hash="&view=settings&section=memory", ready=".ui-row", before=captured, after=open_capture, handlers=INS_ROUTES),
    scene("telegram-unanswered-1", "Tell me about a card nobody answered", hash="&view=settings&section=telegram", ready=".tg-status", before=telegram, after=to_telegram,
          handlers=[alex], settings=SETTINGS),
]
