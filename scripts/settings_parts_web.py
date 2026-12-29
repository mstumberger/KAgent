"""The shared rows and frames of a page with sub-pages (ui-settings.md section 4), on the harness; called by test-settings-form-web.py."""
import asyncio, json

LONG = "hf.co/some-organisation/An-Extremely-Long-Model-Name-35B-A3B-Instruct-GGUF:UD-IQ4_XS-00001"

# The first row of the list: its height, whether the name is cut and keeps its tooltip, and whether every control is inside the row.
ROW = """(() => { const li = document.querySelector('#card-items li'); const r = li.getBoundingClientRect(); const n = li.querySelector('.ui-item-name');
  const controls = [...li.querySelectorAll('button, .ui-toggle')].filter(c => c !== n);
  const mid = [...li.children].filter(c => c.getBoundingClientRect().width > 1).map(c => { const b = c.getBoundingClientRect(); return b.top + b.height / 2; });
  return {height: r.height, oneLine: Math.max(...mid) - Math.min(...mid) <= 2, cut: n.scrollWidth > n.clientWidth, title: n.title,
    inside: controls.every(c => { const b = c.getBoundingClientRect(); return b.width > 0 && b.left >= r.left - 1 && b.right <= r.right + 1; }), controls: controls.length,
    info: getComputedStyle(li.querySelector('.ui-item-info')).display !== 'none', sideways: document.documentElement.scrollWidth > innerWidth + 1}; })()"""


async def parts(env, results, harness, ax, tab_to, log, press, button):
    page = env.page
    for skin, theme in (("si", "dark"), ("si", "light"), ("kagent", "dark"), ("kagent", "light")):
        await harness(env, skin, theme)
        for w, h in ((1200, 820), (360, 640)):
            await env.size(w, h)
            await asyncio.sleep(0.4)
            row = await page.js(ROW)
            ok = row["oneLine"] and row["height"] <= 46 and row["cut"] and row["title"] == LONG and row["inside"] and row["controls"] == 4 and not row["sideways"]
            if not ok:
                print("  ", skin, theme, w, row)
            results[f"{skin} {theme} {w} px: a 90-character name keeps its row one line high, cut with a tooltip, every control inside"] = ok
            results[f"{skin} {theme} {w} px: the secondary text is shown only in a wide list"] = row["info"] == (w > 600)
    await harness(env)
    results["an empty list says so and draws no list"] = await page.js("document.querySelector('#card-items .ui-items-empty').textContent === 'No item yet.' && document.querySelectorAll('#card-items ul').length === 1")
    results["a status card: its name, the state in words, the facts and the action"] = await page.js(
        "(c => c.querySelector('h3').textContent === 'Router' && c.querySelector('.ui-badge').textContent === 'Running' && [...c.querySelectorAll('dt, dd')].map(x => x.textContent).join('|') === 'Version|b6123|Address|127.0.0.1:8080' && !!c.querySelector('.ui-status-action button'))(document.querySelector('.ui-status-card[aria-label=Router]'))")
    bars = await page.js("[...document.querySelectorAll('#card-progress [role=progressbar]')].map(b => [b.getAttribute('aria-label'), b.getAttribute('aria-valuenow'), b.getAttribute('aria-valuemax'), b.getAttribute('aria-valuetext')])")
    results["a progress bar has a name and its values"] = bars[:2] == [["alpha", "250", "1000", "250 MB of 1000 MB"], ["beta", "500", "1000", "500 MB of 1000 MB"]]
    results["an unknown total has no percentage and no value"] = bars[2] == [LONG, None, None, "30 MB so far"] and await page.js(
        "(r => !r.textContent.includes('%') && !r.querySelector('.ui-bar > i'))(document.querySelectorAll('#card-progress .ui-progress')[2])")
    results["pause, resume and cancel follow the state, and each names its item"] = await page.js(
        "[...document.querySelectorAll('#card-progress .ui-progress')].slice(0, 2).map(r => [...r.querySelectorAll('button')].map(b => b.getAttribute('aria-label')).join())") == ["Pause alpha,Cancel alpha", "Resume beta,Cancel beta"]
    meter = await page.js("(m => [m.getAttribute('aria-label'), m.getAttribute('aria-valuenow'), m.getAttribute('aria-valuemax'), m.getAttribute('aria-valuetext'), m.closest('.ui-meter').textContent.includes('9 GB of 12 GB')])(document.querySelector('[role=meter]'))")
    results["a meter has a name, its values and the numbers as text"] = meter == ["Graphics memory", "9", "12", "9 GB of 12 GB", True]
    results["the row's switch is named, its name opens the item"] = (await ax(page, "#card-items li input[type=checkbox]"))[0] == f"{LONG} on"
    await page.js("document.querySelector('#card-items li button.pv-grip').focus()")
    reached = []
    for label in ("checkbox", "name", "Edit", "Remove"):
        await page.key("Tab", "Tab", 9)
        reached.append(await page.js("(a => a.type === 'checkbox' ? 'checkbox' : a.classList.contains('ui-item-name') ? 'name' : (a.getAttribute('aria-label') || '').split(' ')[0])(document.activeElement)"))
    results["Tab reaches the handle, the switch, the name and each action in turn"] = reached == ["checkbox", "name", "Edit", "Remove"]
    await press(page, "document.querySelector('#card-items li button.ui-item-name')")
    await press(page, "document.querySelector('#card-progress button[aria-label=\"Resume beta\"]')")
    results["a click on the name and on an action reaches the caller"] = await log(page, "open") == [LONG] and await log(page, "resume") == [None]
    link = "document.querySelector('.ui-link-row a')"
    results["a link row is a link to the page's address"] = await page.js(f"{link}.getAttribute('href') === '/settings/watchers' && {link}.textContent === 'Watchers'")
    await press(page, link)
    results["and opens it without loading the page again"] = await page.js("document.querySelector('[data-testid=section]').textContent") == "watchers" and await page.js("!!window.__log.length")
    await press(page, "document.querySelector('[data-testid=detail]')")
    results["a detail page: Back above the title, the state beside it, the actions"] = await page.js(
        "(h => h.querySelector('.ui-back').textContent === 'Back to providers' && h.querySelector('h2').textContent === 'One provider' && h.querySelector('.ui-section-title .ui-badge').textContent === 'Connected' && h.querySelector('.ui-section-actions button').textContent === 'Test' && h.querySelector('.ui-back').getBoundingClientRect().bottom <= h.querySelector('h2').getBoundingClientRect().top + 1)(document.querySelector('.ui-section-head'))")
    await press(page, "document.querySelector('.ui-back')")
    results["Back calls the page's own way back"] = await page.js("!!document.querySelector('#card-items')")
