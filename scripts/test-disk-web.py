#!/usr/bin/env python3
"""The cleanup groups of the Disk page (health.md section 7.1 to 7.5): six collapsible cards, List on a press, ticks, the confirm, the result,
the states. The mock and the page driver are picker_web_lib.py (its cleanup routes). Dark at 1200x820 (layout and colour in both themes), and 700x500; screenshots go to
/tmp/kagent-v003-disk-shots/. Run from the repo root with KAGENT_DIST set to a build of web/ (`npx vite build --outDir <dir>`)."""
import tempfile
import asyncio, json, sys, time
import picker_web_lib as lib
from picker_web_lib import Env, calls, report
import footprint_web_mock  # answers /api/footprint/growth for the card of Overview

HASH = "&view=system"
H = "/home/me"
DISK = {"home": H, "filesystems": []}


def item(id, title, bytes, state="warn", how="moved to the trash", removable=True, warning=None, detail="", path=None, last=None):
    return {"id": id, "kind": "k", "title": title, "detail": detail, "path": path, "bytes": bytes, "lastUsed": last, "state": state, "warning": warning, "how": how, "removable": removable}


def lst(items, **kw):
    base = {"listedAt": int(time.time()), "tookMs": 2300, "items": items, "totalBytes": sum(i["bytes"] for i in items), "removableBytes": sum(i["bytes"] for i in items if i["removable"]),
            "shown": len(items), "found": len(items), "partial": False, "partialReason": None, "unavailable": None, "ownerCommands": [], "note": None}
    base.update(kw)
    return base


NOW = int(time.time())
DEV = lst([item("dev:npm", "npm cache", 2_000_000_000, "safe", "npm cache clean --force", path=H + "/.npm/_cacache", last=NOW - 86400 * 3),
           item("dev:cargo-registry-cache", "cargo: downloaded crates", 3_000_000_000, "warn", warning="The next build downloads the crates again (needs the network).", last=NOW - 86400 * 9),
           item("dev:cargo-target:/home/me/src/old/target", "old build folder", 5_000_000_000, "warn", "cargo clean --manifest-path /home/me/src/old/Cargo.toml --target-dir /home/me/src/old/target", detail="idle for 60 days or more", last=NOW - 86400 * 100)])
EVIL = '<img src=x onerror="window.__xss=1">'
DOCKER = lst([item("docker:image:docker:3f1e7c0d8a2b", "image 3f1e7c0d8a2b (dangling)", 1_240_000_000, "safe", "docker image rm 3f1e7c0d8a2b"),
              item("docker:image:docker:9a8b7c6d5e4f", "image 9a8b7c6d5e4f (dangling)", 312_000_000, "inUse", "", False, "used by the container web"),
              dict(item("docker:volume:docker:pgdata", "volume pgdata", 52_428_800, "listOnly", "", False, "A volume is data, so KAgent never removes one. To remove it yourself, run: docker volume rm pgdata"), kind="volume"),
              item("docker:container:docker:bbbbbbbbbbbb", "container " + EVIL, 1000, "warn", "docker container rm bbbbbbbbbbbb")])
MODELS = lst([item("models:ollama:qwen2.5:7b-instruct", "qwen2.5:7b-instruct", 4_700_000_000, "inUse", "", False, "in use by KAgent: a model in the settings is qwen2.5:7b-instruct"),
              item("models:hf:models--org--small", "org/small (model)", 800_000_000, "warn", warning="Downloaded again at the model's size, if you want it back.")], partial=True, partialReason="time limit")
VMS = lst([item("vms:/home/me/.local/share/libvirt/images/a.qcow2", "a.qcow2", 20_000_000_000, "listOnly", "", False, "A virtual machine is too easy to destroy to be removed from here.", detail="libvirt (user session)", last=NOW - 86400 * 40),
           item("vms:/home/me/Downloads/big.iso", "big.iso", 4_000_000_000, "listOnly", "", False, "A virtual machine is too easy to destroy to be removed from here.")], note="Remove it where it was made: virt-manager, GNOME Boxes or VirtualBox Manager.")
OLD = lst([item("old:/home/me/Videos/big.mkv", "big.mkv", 2_000_000_000, "warn", warning="Moved to the trash: gone for good once the trash is emptied.", detail="~/Videos", last=NOW - 86400 * 500)], note="more than 200 found: showing the largest 200 of 340")
BROWSERS = lst([item("browsers:/home/me/.cache/BraveSoftware/Brave-Browser/Default/Cache", "Brave - Default - Cache", 900_000_000, "inUse", "", False, "Brave is running (pid 42): close it first", detail="Brave", last=NOW - 3600),
                item("browsers:/home/me/.cache/mozilla/firefox/abcd1234.default/cache2", "Firefox - abcd1234.default - cache2", 300_000_000, "safe", "moved to the trash", detail="Firefox", last=NOW - 86400)], note="Brave 900 MB, Firefox 300 MB")
NONE = lst([])
NA = lst([], unavailable="not available: docker needs root or the docker group here (permission denied while trying to connect to the Docker daemon socket)",
          ownerCommands=[{"text": "sudo docker image prune"}, {"text": "sudo docker container prune"}, {"text": "sudo docker builder prune"}])
CFG = {"dev": {"list": DEV}, "docker": {"list": DOCKER, "errors": {"docker:container:docker:bbbbbbbbbbbb": "Error response from daemon: container is in use"}}, "models": {"list": MODELS}, "vms": {"list": VMS}, "old": {"list": OLD}, "browsers": {"list": BROWSERS}}


async def open_disk(env, theme, cleanup=None, **cfg):
    await env.open(theme, hash=HASH, disk=DISK, health=None, cleanup=cleanup or CFG, **cfg)
    await env.page.until("!!document.querySelector('.sys-tabs')", "the System tabs")
    await env.page.js("document.querySelector('.sys-tabs [data-tab=disk]').click()")
    await env.page.until("document.querySelectorAll('.cl-card').length === 6", "the six cards")


async def open_card(page, g):
    await page.js(f"document.querySelector('.cl-card[data-group={g}] .cl-head').click()")
    await page.until(f"!!document.querySelector('.cl-card[data-group={g}] .cl-body')", f"the {g} card open")


async def press_list(page, g):
    await page.js(f"document.querySelector('.cl-card[data-group={g}] .cl-list').click()")
    await page.until(f"!!document.querySelector('.cl-card[data-group={g}] .cl-row') || !!document.querySelector('.cl-card[data-group={g}] .cl-empty') || !!document.querySelector('.cl-card[data-group={g}] .cl-na')", f"the {g} list")


async def checks(env, results, theme):
    page = env.page
    t = f"{theme} 1200x820 cleanup"
    await env.size(1200, 820)
    await open_disk(env, theme)
    results[f"{t}: six cards in the order dev, docker, models, vms, old, browsers, closed, none listed, and no request but the read of the state"] = (
        await page.js("[...document.querySelectorAll('.cl-card')].map(c => c.dataset.group).join()") == "dev,docker,models,vms,old,browsers"
        and await page.js("[...document.querySelectorAll('.cl-head')].every(h => h.getAttribute('aria-expanded') === 'false') && !document.querySelector('.cl-body')")
        and await page.js("[...document.querySelectorAll('.cl-state')].every(s => s.textContent === 'not listed yet')")
        and not [c for c in calls() if "cleanup" in c])
    results[f"{t}: the heading and the intro say a group is read only on List and nothing is removed without a tick and a confirm"] = await page.js("""(() => { const s = document.querySelector('.dk-cleanup'); return s.querySelector('h3').textContent.includes('Developer caches') && s.querySelector('.cl-intro').textContent.includes('only when you press List') && s.querySelector('.cl-intro').textContent.includes('confirm'); })()""")
    # --- open a card: still no request; List posts once with the days
    await open_card(page, "dev")
    results[f"{t}: opening a card starts nothing; it offers List, the idle days (60) and an explanation"] = (
        not [c for c in calls() if "cleanup" in c] and await page.js("document.querySelector('.cl-card[data-group=dev] .cl-list').textContent") == "List"
        and await page.js("document.querySelector('.cl-card[data-group=dev] .cl-days').value") == "60" and await page.js("document.querySelector('.cl-card[data-group=dev] .cl-never').textContent.includes('Not listed yet')"))
    await page.js("document.querySelector('.cl-card[data-group=dev] .cl-list').click()")
    await page.until("document.querySelector('.cl-card[data-group=dev]').dataset.phase === 'running'", "listing")
    results[f"{t}: List is one POST with the days; while it runs the card says listing and offers Cancel"] = calls().count('POST /api/disk/cleanup/dev/list {"days": 60}') == 1 and await page.js("document.querySelector('.cl-card[data-group=dev] .cl-state').textContent") == "listing" and await page.js("!!document.querySelector('.cl-card[data-group=dev] .cl-cancel')")
    await page.until("document.querySelectorAll('.cl-card[data-group=dev] .cl-row').length === 3", "the dev items")
    results[f"{t}: the items show title, size, last use, a badge and the warning; the header shows the total and the count"] = await page.js("""(() => { const c = document.querySelector('.cl-card[data-group=dev]'); const r = c.querySelector('[data-id="dev:cargo-registry-cache"]'); return c.querySelector('.cl-total').textContent === '10.0 GB' && c.querySelector('.cl-state').textContent === '3 items' && r.querySelector('.cl-size').textContent === '3.0 GB' && r.querySelector('.cl-used').textContent === '9 days ago' && r.querySelector('.cl-badge').textContent === 'warning' && r.textContent.includes('downloads the crates again') && c.querySelector('[data-id="dev:npm"] .cl-badge').textContent === 'safe'; })()""")
    results[f"{t}: nothing is ticked, and Remove is disabled"] = await page.js("[...document.querySelectorAll('.cl-card[data-group=dev] .cl-tick')].every(c => !c.checked) && document.querySelector('.cl-card[data-group=dev] .cl-remove').disabled && document.querySelector('.cl-card[data-group=dev] .cl-remove').textContent === 'Remove...'")
    results[f"{t}: there is no select-all"] = await page.js("![...document.querySelectorAll('.dk-cleanup button, .dk-cleanup label')].some(b => /select all|all items|everything/i.test(b.textContent))")
    await page.shot(f"cleanup-list-{theme}")
    # --- tick, the confirm, Escape, then confirm
    await page.js("document.querySelector('.cl-card[data-group=dev] [data-id=\"dev:npm\"] .cl-tick').click(); document.querySelector('.cl-card[data-group=dev] [data-id=\"dev:cargo-registry-cache\"] .cl-tick').click()")
    results[f"{t}: ticking names the count and the total on the button"] = await page.js("document.querySelector('.cl-card[data-group=dev] .cl-remove').textContent") == "Remove 2 items (5.0 GB)..."
    await page.js("document.querySelector('.cl-card[data-group=dev] .cl-remove').click()")
    await page.until("!!document.querySelector('.cl-dialog')", "the confirm")
    results[f"{t}: the confirm names the count and the total, each item with how it goes, and which can be undone"] = await page.js("""(() => { const d = document.querySelector('.cl-dialog'); return d.querySelector('.cl-title').textContent === 'Remove 2 items (5.0 GB)?' && d.querySelectorAll('li').length === 2 && d.textContent.includes('npm cache clean --force') && d.textContent.includes('moved to the trash') && d.querySelector('.cl-undo').textContent.includes('1 go to the trash and can be undone from Changes') && d.querySelector('.cl-undo').textContent.includes('1 are removed by a command and cannot be undone') && d.getAttribute('aria-modal') === 'true'; })()""")
    await page.shot(f"cleanup-confirm-{theme}")
    await page.send("Input.dispatchKeyEvent", type="keyDown", key="Escape", code="Escape", windowsVirtualKeyCode=27)
    await page.until("!document.querySelector('.cl-dialog')", "Escape closes")
    results[f"{t}: Escape closes the confirm and nothing is posted; the ticks stay"] = not [c for c in calls() if c.startswith("POST /api/disk/cleanup/dev/remove")] and await page.js("document.querySelectorAll('.cl-card[data-group=dev] .cl-tick:checked').length") == 2
    await page.js("document.querySelector('.cl-card[data-group=dev] .cl-remove').click()")
    await page.until("!!document.querySelector('.cl-dialog')", "the confirm again")
    await page.js("document.querySelector('.cl-do').click()")
    await page.until("!!document.querySelector('.cl-card[data-group=dev] .cl-result')", "the result")
    results[f"{t}: Remove posts the ids and the exact summary once"] = calls().count('POST /api/disk/cleanup/dev/remove {"ids": ["dev:npm", "dev:cargo-registry-cache"], "confirm": {"count": 2, "bytes": 5000000000}}') == 1
    results[f"{t}: the result says what was freed, measured again, and what went to the trash; the list has the rest"] = await page.js("""(() => { const c = document.querySelector('.cl-card[data-group=dev]'); const r = c.querySelector('.cl-result').textContent; return r.includes('Removed 2') && r.includes('Freed 5.0 GB') && r.includes('measured again') && r.includes('now 5.0 GB') && r.includes('Moved to the trash: 3.0 GB') && c.querySelectorAll('.cl-row').length === 1 && c.querySelector('.cl-total').textContent === '5.0 GB'; })()""")
    await page.shot(f"cleanup-result-{theme}")
    # --- docker: in use cannot be ticked, an error per item, markup shown as text
    await open_card(page, "docker")
    await press_list(page, "docker")
    results[f"{t}: an item in use has a disabled checkbox with the reason, and the badge says in use"] = await page.js("""(() => { const r = document.querySelector('[data-id="docker:image:docker:9a8b7c6d5e4f"]'); const k = r.querySelector('.cl-tick'); return k.disabled && k.title.includes('used by the container web') && r.querySelector('.cl-badge').textContent === 'in use'; })()""")
    results[f"{t}: a volume row has no checkbox and shows the command the owner runs himself"] = await page.js("""(() => { const r = document.querySelector('[data-id="docker:volume:docker:pgdata"]'); return !!r && !r.querySelector('.cl-tick') && r.textContent.includes('docker volume rm pgdata') && r.textContent.includes('never removes one') && r.querySelector('.cl-badge').textContent === 'list only'; })()""")
    results[f"{t}: a name from Docker is shown as text, never as markup"] = await page.js("!document.querySelector('.cl-card[data-group=docker] img') && document.querySelector('.cl-card[data-group=docker]').textContent.includes('<img src=x') && window.__xss === undefined")
    await page.js("document.querySelector('.cl-card[data-group=docker] [data-id=\"docker:container:docker:bbbbbbbbbbbb\"] .cl-tick').click(); document.querySelector('.cl-card[data-group=docker] [data-id=\"docker:image:docker:3f1e7c0d8a2b\"] .cl-tick').click(); document.querySelector('.cl-card[data-group=docker] .cl-remove').click()")
    await page.until("!!document.querySelector('.cl-dialog')", "the docker confirm")
    results[f"{t}: the confirm has no volume"] = await page.js("!document.querySelector('.cl-dialog').textContent.includes('volume')")
    await page.js("document.querySelector('.cl-do').click()")
    await page.until("!!document.querySelector('.cl-card[data-group=docker] .cl-result')", "the docker result")
    results[f"{t}: an item that failed is named with its error, the others went"] = await page.js("""(() => { const c = document.querySelector('.cl-card[data-group=docker]'); const e = c.querySelector('.cl-item-error'); return c.querySelector('.cl-result').textContent.includes('Removed 1, 1 failed') && e.dataset.id === 'docker:container:docker:bbbbbbbbbbbb' && e.textContent.includes('container is in use'); })()""")
    # --- models: partial note, in use; vms: no checkbox
    await open_card(page, "models")
    await press_list(page, "models")
    results[f"{t}: a cut listing says partial with the reason; the model in use cannot be ticked"] = await page.js("document.querySelector('.cl-card[data-group=models] .cl-meta').textContent.includes('Partial: time limit') && document.querySelector('.cl-card[data-group=models] [data-id=\"models:ollama:qwen2.5:7b-instruct\"] .cl-tick').disabled && document.querySelector('.cl-card[data-group=models] [data-id=\"models:ollama:qwen2.5:7b-instruct\"]').textContent.includes('in use by KAgent')")
    await open_card(page, "vms")
    await press_list(page, "vms")
    results[f"{t}: virtual machines are listed with no checkbox and no Remove, and say where to remove one"] = await page.js("""(() => { const c = document.querySelector('.cl-card[data-group=vms]'); return c.querySelectorAll('.cl-row').length === 2 && !c.querySelector('.cl-tick') && !c.querySelector('.cl-remove') && c.querySelector('.cl-vmnote').textContent.includes('virt-manager') && c.querySelector('.cl-badge').textContent === 'list only'; })()""")
    results[f"{t}: the virtual machine card offers only the size field"] = await page.js("!document.querySelector('.cl-card[data-group=vms] .cl-days') && document.querySelector('.cl-card[data-group=vms] .cl-mb').value === '1024'")
    # --- old: both fields and the cap
    await open_card(page, "browsers")
    await press_list(page, "browsers")
    results[f"{t}: browser caches: a running browser has no tick, the other one is tickable, sizes per browser in the note"] = await page.js("""(() => { const c = document.querySelector('.cl-card[data-group=browsers]'); const ticks = [...c.querySelectorAll('.cl-tick')]; return c.querySelectorAll('.cl-row').length === 2 && ticks.filter(t => !t.disabled).length === 1 && c.querySelector('.cl-meta').textContent.includes('Firefox 300 MB'); })()""")
    await open_card(page, "old")
    results[f"{t}: old files offer the days (365) and the size (500 MB)"] = await page.js("document.querySelector('.cl-card[data-group=old] .cl-days').value") == "365" and await page.js("document.querySelector('.cl-card[data-group=old] .cl-mb').value") == "500"
    await page.js("""(() => { const i = document.querySelector('.cl-card[data-group=old] .cl-days'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, '730'); i.dispatchEvent(new Event('input', {bubbles: true})); })()""")
    await press_list(page, "old")
    results[f"{t}: List sends both numbers; the cap is said"] = calls().count('POST /api/disk/cleanup/old/list {"days": 730, "minMb": 500}') == 1 and await page.js("document.querySelector('.cl-card[data-group=old] .cl-meta').textContent.includes('showing the largest 200 of 340')")
    await page.js("document.querySelector('.cl-card[data-group=old] .cl-tick').click(); document.querySelector('.cl-card[data-group=old] .cl-remove').click()")
    await page.until("!!document.querySelector('.cl-dialog')", "the old confirm")
    results[f"{t}: old files say they go to the trash and can be undone"] = await page.js("document.querySelector('.cl-undo').textContent.includes('1 go to the trash and can be undone')")
    await page.js("document.querySelector('.cl-cancel-dialog').click()")
    await page.shot(f"cleanup-all-{theme}")
    # --- states: empty, not available, a cancel
    await open_disk(env, theme, {"models": {"list": NONE}, "docker": {"list": NA}, "dev": {"list": DEV, "polls": 50}})
    await open_card(page, "models")
    await press_list(page, "models")
    results[f"{t}: an empty listing says nothing found, with no Remove button"] = await page.js("document.querySelector('.cl-card[data-group=models] .cl-empty').textContent === 'Nothing found.' && !document.querySelector('.cl-card[data-group=models] .cl-remove') && document.querySelector('.cl-card[data-group=models] .cl-state').textContent === 'nothing found'")
    await open_card(page, "docker")
    await press_list(page, "docker")
    results[f"{t}: a tool that is not usable says why and gives the commands to copy, with no checkbox"] = await page.js("""(() => { const c = document.querySelector('.cl-card[data-group=docker]'); return c.querySelector('.cl-na-text').textContent.startsWith('not available: docker needs root') && c.querySelectorAll('.hc-cmd pre').length === 3 && c.querySelector('.hc-cmd pre').textContent === 'sudo docker image prune' && !c.querySelector('.cl-tick') && c.querySelector('.cl-state').textContent === 'not available' && !c.querySelector('.cl-total'); })()""")
    await page.shot(f"cleanup-na-{theme}")
    await open_card(page, "dev")
    await page.js("document.querySelector('.cl-card[data-group=dev] .cl-list').click()")
    await page.until("!!document.querySelector('.cl-card[data-group=dev] .cl-cancel')", "Cancel")
    await page.js("document.querySelector('.cl-card[data-group=dev] .cl-cancel').click()")
    await page.until("document.querySelector('.cl-card[data-group=dev]').dataset.phase === 'done'", "cancelled")
    results[f"{t}: Cancel is one DELETE and keeps what was found, marked partial"] = calls().count("DELETE /api/disk/cleanup/dev/list") == 1 and await page.js("document.querySelector('.cl-card[data-group=dev] .cl-meta').textContent.includes('Partial: cancelled')")
    # --- a summary the daemon refuses
    await open_disk(env, theme, {"dev": {"list": DEV}})
    await open_card(page, "dev")
    await press_list(page, "dev")
    await page.js("document.querySelector('.cl-card[data-group=dev] .cl-tick').click(); document.querySelector('.cl-card[data-group=dev] .cl-remove').click()")
    await page.until("!!document.querySelector('.cl-dialog')", "the confirm")
    await page.js("window.fetch = ((f) => (u, o) => (o && o.method === 'POST' && String(u).endsWith('/remove') ? f(u, {...o, body: JSON.stringify({...JSON.parse(o.body), confirm: {count: 9, bytes: 1}})}) : f(u, o)))(window.fetch)")
    await page.js("document.querySelector('.cl-do').click()")
    await page.until("!!document.querySelector('.cl-card[data-group=dev] .cl-error')", "the refusal")
    results[f"{t}: a summary the daemon does not accept shows its sentence, closes the confirm and keeps the list"] = await page.js("document.querySelector('.cl-card[data-group=dev] .cl-error').textContent.includes('the list changed: look again') && !document.querySelector('.cl-dialog') && document.querySelectorAll('.cl-card[data-group=dev] .cl-row').length === 3")


async def narrow(env, results, theme):
    page = env.page
    t = f"{theme} 700x500 cleanup"
    await env.size(700, 500)
    await open_disk(env, theme)
    for g in ("dev", "docker", "vms"):
        await open_card(page, g)
        await press_list(page, g)
    await page.js("document.querySelector('.cl-card[data-group=dev] .cl-tick').click(); document.querySelector('.cl-card[data-group=dev] .cl-remove').click()")
    await page.until("!!document.querySelector('.cl-dialog')", "the confirm at 700")
    await lib.in_themes(page, results, f"{t}: no horizontal scroll with three cards open and the confirm, the dialog fits the window", "document.documentElement.scrollWidth <= innerWidth && document.querySelector('.cl-dialog').getBoundingClientRect().right <= innerWidth")
    await page.shot(f"cleanup-narrow-{theme}")
    await page.js("document.querySelector('.cl-cancel-dialog').click()")
    await env.size(1200, 820)


def dname(path, own=False):
    return {"path": path, "own": own}


DUP = {"groups": [{"sizeBytes": 4_000_000_000, "sha256": "ab" * 32, "wastedBytes": 4_000_000_000,
                   "copies": [{"names": [dname("/m/kagent/hf/acme/Big.gguf", True)]}, {"names": [dname("/m/other/" + EVIL + ".gguf")]}]}],
       "linked": [{"sizeBytes": 700_000_000, "names": [dname("/m/a/x.gguf"), dname("/m/b/x-link.gguf")]}],
       "skipped": [{"path": "/run/media/me/second/models", "reason": "the disk is not mounted"}], "notes": ["/m/z/gone.gguf was left out: it vanished while the search ran."],
       "wastedBytes": 4_000_000_000, "files": 6, "cancelled": False}
DUP_NONE = {"groups": [], "linked": [], "skipped": [], "notes": [], "wastedBytes": 0, "files": 3, "cancelled": False}


async def dupes(env, results, theme):
    """Find duplicate model files (models-folder.md section 7): the button, progress with Cancel, a result, an empty result. Read only."""
    page = env.page
    t = f"{theme} dupes"
    await env.size(1200, 820)
    await open_disk(env, theme, {"dev": {"list": DEV}}, dupes={"result": DUP, "polls": 1})
    btn = "document.querySelector('.dp-find')"
    results[f"{t}: the button is there, nothing is requested before the click, and the page says KAgent removes nothing here"] = (
        await page.js(f"{btn}.textContent") == "Find duplicate model files" and "POST /api/disk/model-dupes" not in calls()
        and await page.js("document.querySelector('.dp').textContent.includes('KAgent removes nothing here')"))
    await page.js(f"{btn}.click()")
    await page.until("!!document.querySelector('.dp-cancel')", "Cancel while it runs")
    results[f"{t}: while it runs: progress in bytes and the file, Cancel offered, the button off"] = (
        await page.js(f"{btn}.disabled") and "POST /api/disk/model-dupes" in calls() and await page.js("!!document.querySelector('.dp-progress .dk-bar')"))
    await page.until("!!document.querySelector('.dp-group')", "the result")
    results[f"{t}: a group shows size, the waste, both paths tagged KAgent's or another program's"] = await page.js("""(() => { const g = document.querySelector('.dp-group'); const t = g.textContent;
        return t.includes('4.0 GB') && t.includes('2 copies') && t.includes('/m/kagent/hf/acme/Big.gguf') && t.includes("KAgent's") && t.includes("another program's"); })()""")
    results[f"{t}: the summary says how much is stored twice; one file with several names is shown apart"] = await page.js("""(() => { const r = document.querySelector('.dp-result');
        return r.querySelector('.dp-summary').textContent.includes('4.0 GB stored twice') && r.querySelector('.dp-linked').textContent.includes('One file, several names') && r.querySelector('.dp-linked').textContent.includes('/m/b/x-link.gguf'); })()""")
    results[f"{t}: the skipped root shows its reason, and a note shows"] = await page.js("document.querySelector('.dp-skipped').textContent.includes('the disk is not mounted') && document.querySelector('.dp-note').textContent.includes('left out')")
    results[f"{t}: a hostile file name is text, and the result offers no remove, delete or link button"] = await page.js("""(() => { const r = document.querySelector('.dp');
        return !window.__xss && !r.querySelector('img') && r.textContent.includes('onerror') && ![...r.querySelectorAll('button')].some(b => /remove|delete|trash|link/i.test(b.textContent)); })()""")
    await page.shot(f"dupes-{theme}")
    # an empty result: the sentence says none were found, the files looked at are counted
    await open_disk(env, theme, {"dev": {"list": DEV}}, dupes={"result": DUP_NONE, "polls": 1})
    await page.js(f"{btn}.click()")
    await page.until("!!document.querySelector('.dp-summary')", "the empty result")
    results[f"{t}: an empty result says no duplicates were found and shows no group"] = await page.js("document.querySelector('.dp-summary').textContent.includes('No duplicate model files found') && !document.querySelector('.dp-group')")
    # Cancel: one DELETE, the search ends, the button is back
    await open_disk(env, theme, {"dev": {"list": DEV}}, dupes={"result": DUP, "polls": 1, "hold": True, "partial": dict(DUP_NONE, cancelled=True)})
    await page.js(f"{btn}.click()")
    await page.until("!!document.querySelector('.dp-cancel')", "Cancel")
    await page.js("document.querySelector('.dp-cancel').click()")
    await page.until("!document.querySelector('.dp-cancel') && !!document.querySelector('.dp-summary')", "cancelled")
    results[f"{t}: Cancel is one DELETE, and the partial result says it stopped early"] = calls().count("DELETE /api/disk/model-dupes") == 1 and await page.js("document.querySelector('.dp-summary').textContent.includes('stopped early') && !document.querySelector('.dp-find').disabled")
    await env.size(700, 500)
    await open_disk(env, theme, {"dev": {"list": DEV}}, dupes={"result": DUP, "polls": 1})
    await page.js(f"{btn}.click()")
    await page.until("!!document.querySelector('.dp-group')", "the result at 700")
    await lib.in_themes(page, results, f"{t}: at 700x500 nothing is wider than the window", "document.documentElement.scrollWidth <= innerWidth")
    await env.size(1200, 820)


async def main():
    results = {}
    async with Env("kagent-disk", tempfile.gettempdir() + "/kagent-v003-disk-shots", settle=True) as env:
        # Once, in the dark theme: what depends on the theme is measured in both by lib.in_themes (factory.md section 11.6).
        await checks(env, results, "dark")
        await narrow(env, results, "dark")
        await dupes(env, results, "dark")
        errors = [e for e in env.page.errors if "cleanup/dev/remove" not in e]  # the 409 the suite provokes on purpose
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
