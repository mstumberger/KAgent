"""The showcase scene of What's new itself: the page with the list this tree ships (docs/whats-new/list.json) and the pictures made so far.
It runs last, so the cards show the pictures of the other scenes."""
import json, os
from showcase import scene

LIST = os.path.join(os.getcwd(), "docs", "whats-new", "list.json")
PICTURES = os.path.join(os.getcwd(), "web", "public", "whats-new")


def whats_new(method, path, body):
    if path == "/api/whats-new" and method == "GET":
        return 200, json.load(open(LIST, encoding="utf-8"))
    if path.startswith("/whats-new/") and path.endswith(".png"):
        file = os.path.join(PICTURES, os.path.basename(path))
        if os.path.isfile(file):
            return 200, open(file, "rb").read(), "image/png"
    return None


async def to_top(page):
    await page.until("document.querySelectorAll('.wn-feature').length > 1", "the feature cards")
    await page.js("document.querySelector('.ui-section-scroll')?.scrollTo(0, 0)")


SCENES = [
    scene("whats-new-1", "Installed", hash="&view=settings&section=whats-new", ready=".wn-version", after=to_top, handlers=[whats_new]),
]
