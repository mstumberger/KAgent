"""Settings -> Workflows -> Push (workflows.md section 30.3), a part of test-workflows-web.py: the switch is off by default and says each push asks,
the built-in protected branches are named, switching it on and the owner's extra protected branches are saved under workflows.push; dark, light,
360 px."""
import asyncio, json

import picker_web_lib as lib


def push_setting():
    """workflows.push as the test daemon keeps it."""
    status, raw, _ = lib.daemon("GET", "/api/state")
    return ((json.loads(raw).get("settings") or {}).get("workflows") or {}).get("push") or {} if status == 200 else {}


async def push_card_checks(env, results, theme, S, fresh, put, click, pick, HASH):
    page = env.page
    t = f"1200x820 {theme}"
    await env.size(1200, 820)
    fresh()
    lib.daemon("PUT", "/api/settings", {"workflows": {"push": {"enabled": False, "protected": []}}})
    await env.open(theme, hash=HASH)
    await page.until("!!document.querySelector('.wf-push')", "the Push card")
    card = await page.js("document.querySelector('.wf-push').textContent")
    results[f"{t}: the Push card is off by default and says each push asks"] = await page.js("!document.querySelector('.wf-push input[type=checkbox]').checked") and "each push asks you" in card
    results[f"{t}: it names the built-in protected branches"] = "Always protected: main, master, develop, release/*, trunk" in card
    await page.js("document.querySelector('.wf-push').scrollIntoView({block: 'start'})")
    await asyncio.sleep(0.3)
    await page.shot(f"push-card-{theme}")
    await page.js("document.querySelector('.wf-push input[type=checkbox]').click()")
    await page.until("document.querySelector('.wf-push input[type=checkbox]').checked", "switched on")
    results[f"{t}: switching it on saves workflows.push.enabled"] = push_setting().get("enabled") is True
    sel = ".wf-push input[placeholder='prod, hotfix/*']"
    await page.js(f"""(() => {{ const i = document.querySelector({json.dumps(sel)}); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
        i.focus(); set.call(i, 'prod, hotfix/*'); i.dispatchEvent(new Event('input', {{bubbles: true}})); }})()""")
    await asyncio.sleep(0.1)
    await page.js(f"document.querySelector({json.dumps(sel)}).blur()")
    await asyncio.sleep(0.4)
    results[f"{t}: the extra protected branches are saved as a list"] = push_setting().get("protected") == ["prod", "hotfix/*"]
    await env.size(360, 720)
    await page.js("window.dispatchEvent(new Event('resize'))")
    await asyncio.sleep(0.2)
    await lib.in_themes(page, results, f"{t.replace('1200x820', '360x720')}: the Push card fits a phone's width", "(() => { const r = document.querySelector('.wf-push').getBoundingClientRect(); return r.right <= innerWidth + 1 && r.width > 0; })()")
    lib.daemon("PUT", "/api/settings", {"workflows": {"push": {"enabled": False, "protected": []}}})
