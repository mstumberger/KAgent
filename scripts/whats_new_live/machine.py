"""The machine: the health check and the Disk page over the walk's own temporary home folder."""
import os

from whats_new_live.harness import check


async def health_disk(s):
    home = os.path.join(s.home, "home")
    movie = os.path.join(home, "big", "deeper", "movie.bin")
    cache = os.path.join(home, ".cache", "pip", "http", "blob")
    for path, size in ((movie, 6000), (cache, 3000)):
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "wb") as f:
            f.write(os.urandom(1024) * size)
    await s.open("/system", ready="main")
    await s.click("Health check", "button")
    await s.sees("not scanned yet", "weekly check")
    await s.click("Scan", "button.primary")
    await s.page.until("!document.body.innerText.includes('Not scanned yet') && [...document.querySelectorAll('button.primary')].some(b => /scan/i.test(b.textContent) && !b.disabled)", "the health scan to end", 60)
    await s.shot("health-disk-check")
    await s.click("Disk", "button")
    await s.sees("file systems")
    await s.click("Scan the home folder", "button")
    await s.sees("largest folders", "big/deeper/movie.bin", seconds=30)
    box = f"document.querySelector('g.dk-rect[data-path={chr(34)}{home}/big{chr(34)}]')"
    await s.page.js(f"{box}.dispatchEvent(new MouseEvent('click', {{bubbles: true}}))")
    await s.page.until("!!document.querySelector('g.dk-rect[data-path$=\"/big/deeper\"]')", "the map to show the folder inside", 8)
    await s.click("Developer caches", ".cl-head")
    await s.click("List", ".cl-list")
    await s.sees("pip cache", "nothing is ticked for you", seconds=30)
    check(os.path.exists(cache), "listing removes nothing")
    await s.page.js("document.querySelector('input[aria-label=\"Remove pip cache\"]').click()")
    await s.click("Remove 1 item", ".cl-remove")
    await s.page.until("!!document.querySelector('[role=dialog]')", "the confirmation", 8)
    check(os.path.exists(cache), "nothing is removed before the confirmation")
    await s.page.js("[...document.querySelectorAll('[role=dialog] button')].filter(b => !/cancel/i.test(b.textContent)).at(-1).click()")
    await s.wait(lambda: not os.path.exists(cache), "the ticked cache to be removed", 30)
    check(os.path.exists(movie), "nothing that was not ticked is touched")
    return "the health check runs, the map of the home folder goes a level deeper, only the ticked cache is removed after the confirmation"


WALKS = {"health-disk": health_disk}
