"""Models -> Providers (ui-settings.md section 29), for the suites that work on one provider: it is a screen of its own,
opened from the list."""
import asyncio
import json

ROWS = "[...document.querySelectorAll('.pv-providers .ui-item')]"


async def open_provider(page, name=None):
    """Open the provider whose name holds `name` (the first one without it); from another provider's screen, by way of the list."""
    if await page.js("!document.querySelector('.pv-providers') && !!document.querySelector('.pv-provider')"):
        await page.js("document.querySelector('.ui-back').click()")
    pick = f"[...document.querySelectorAll('.pv-providers button.ui-item-name')].find(b => b.textContent.includes({json.dumps(name or '')}))"
    await page.until(f"!!{pick}", f"the row of the provider {name}")
    await page.js(f"{pick}.click()")
    await page.until("!!document.querySelector('.pv-provider')", f"the screen of the provider {name}")
    await asyncio.sleep(0.3)
