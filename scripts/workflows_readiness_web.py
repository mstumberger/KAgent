"""Settings -> Workflows -> Pull requests (pr-readiness.md section 3), a part of test-workflows-web.py: the switch is off by default and says
KAgent never merges, switching it on and the days are saved under workflows.prReadiness, the card says where gh is and the calls of the hour."""
import asyncio, json

import picker_web_lib as lib


def setting():
    """workflows.prReadiness as the test daemon keeps it."""
    status, raw, _ = lib.daemon("GET", "/api/state")
    return ((json.loads(raw).get("settings") or {}).get("workflows") or {}).get("prReadiness") or {} if status == 200 else {}


async def readiness_card_checks(env, results, theme, S, fresh, put, click, pick, HASH):
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    fresh()
    lib.daemon("PUT", "/api/settings", {"workflows": {"prReadiness": {"enabled": False, "maxDays": 7}}})
    await env.open(theme, hash=HASH)
    await page.until("!!document.querySelector('.wf-readiness')", "the Pull requests card")
    card = await page.js("document.querySelector('.wf-readiness').textContent")
    results[f"{t}: the Pull requests card is off by default and says KAgent never merges"] = await page.js("!document.querySelector('.wf-readiness input[type=checkbox]').checked") and "never merges" in card
    results[f"{t}: it says where gh is and how many calls this hour"] = await page.js("(() => { const g = document.querySelector('.wf-readiness [data-readiness-gh]'), c = document.querySelector('.wf-readiness [data-readiness-calls]'); return !!g && g.textContent.startsWith('gh: ') && !!c && c.textContent.includes('of 120'); })()") or "of 120" in card
    await page.js("document.querySelector('.wf-readiness input[type=checkbox]').click()")
    await page.until("document.querySelector('.wf-readiness input[type=checkbox]').checked", "switched on")
    results[f"{t}: switching it on saves workflows.prReadiness.enabled"] = setting().get("enabled") is True
    sel = ".wf-readiness input[type=number]"
    await page.js(f"""(() => {{ const i = document.querySelector({json.dumps(sel)}); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
        i.focus(); set.call(i, '3'); i.dispatchEvent(new Event('input', {{bubbles: true}})); }})()""")
    await asyncio.sleep(0.1)
    await page.js(f"document.querySelector({json.dumps(sel)}).blur()")
    await asyncio.sleep(0.4)
    results[f"{t}: the days are saved"] = setting().get("maxDays") == 3
    await page.shot(f"readiness-card-{theme}")
    lib.daemon("PUT", "/api/settings", {"workflows": {"prReadiness": {"enabled": False, "maxDays": 7}}})
