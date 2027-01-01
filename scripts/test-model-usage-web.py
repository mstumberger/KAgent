#!/usr/bin/env python3
"""models.md section 7.4 and usage.md section 18: the row of a model (Test and "..."), its menu, and the dialog with the usage of one
model, in headless Chrome against a mocked API (`report` of `reset` is GET /api/usage/report). The unit checks of the pure parts
(scripts/model_usage_unit.mjs, run with node) are counted with them. Screenshots go to /tmp/kagent-model-usage-shots/. Run from the repo
root after a build of web/ (KAGENT_DIST=<dir> names a build elsewhere)."""
import asyncio, datetime, os, subprocess, sys, tempfile
import picker_web_lib as lib
from picker_web_lib import Env, calls, model_menu, report, usage_set
from models_web_lib import open_provider

SHOTS = tempfile.gettempdir() + "/kagent-model-usage-shots"
HASH = "&view=settings&section=models"
TODAY = datetime.date.today()
ago = lambda n: (TODAY - datetime.timedelta(days=n)).isoformat()
STATE = {"providers": [], "puts": []}


def price(source="owner", i="1.00", o="4.00"):
    return {"source": source, "price": {"inputPerMTok": i, "outputPerMTok": o, "currency": "USD"}}


def model(mid, token_price):
    c = {"enabled": True, "contextWindow": 128000, "maxOutputTokens": 8192, "supportsToolCall": True, "supportsImage": False, "reasoningLevels": [],
         "reasoningPatches": {}, "supportsLive": False, "supportsJsonSchema": False, "liveProtocol": None, "requestPatch": {}, "roles": ["chat"]}
    return {"id": mid, "name": "", "enabled": True, "roles": ["chat"], "smart": True, "apiType": None, "effectiveApiType": "openai-chat-completions",
            "config": {}, "inherited": c, "effective": c, "tokenPrice": token_price}


def provider(pid, name, models, local=False):
    return {"id": pid, "name": name, "templateId": "custom", "enabled": True, "local": local, "tightestLimit": None,
            "api": {"type": "openai-chat-completions", "baseUrl": "https://x.example/v1", "headers": {}}, "apiKeyMasked": "sk-...abcd", "hasKey": True,
            "models": models, "modelsFetchedAt": None, "lastError": ""}


def providers():
    return [provider("gw", "Gateway", [model("m", price()), model("m-mini", price()), model("nop", None), model("rep", price("list")), model("two", price()), model("m-idle", price("template"))]),
            provider("loc", "Local box", [model("qwen", {"local": True})], local=True)]


def row(day, prov, mid, source, requests, i, o, cost, currency="USD", estimated=0):
    return {"day": day, "provider": prov, "providerName": prov, "model": mid, "source": source, "requests": requests, "inputTokens": i, "outputTokens": o,
            "costUsd": cost if currency in ("USD", "") else None, "cost": cost, "currency": "" if cost is None else currency, "estimated": estimated,
            "unpriced": requests if cost is None else 0}


ROWS = [
    row(ago(0), "gw", "m", "chat", 10, 1000, 200, 0.40, estimated=10),
    row(ago(1), "gw#work", "m", "task", 2, 300, 30, 0.02),
    row(ago(2), "gw", "m", "voice", 1, 100, 10, None),
    row(ago(0), "gw", "m-mini", "chat", 99, 9000, 900, 9.0),
    row(ago(0), "other", "m", "chat", 50, 500, 50, 5.0),
    row(ago(0), "gw", "nop", "chat", 3, 30, 3, None),
    row(ago(0), "gw", "rep", "chat", 4, 40, 4, 0.5),
    row(ago(0), "gw", "two", "chat", 1, 10, 1, 1.0),
    row(ago(1), "gw", "two", "chat", 1, 10, 1, 2.0, currency="EUR"),
    row(ago(0), "loc", "qwen", "subagent", 6, 60, 6, 0.0, currency=""),
]


def usage(requests):
    totals = {"requests": requests, "inputTokens": 1, "outputTokens": 1}
    return {"providers": [{"id": "gw", "name": "Gateway", "local": False, "limits": [], "tightest": None, "today": totals, "month": totals, "models": [], "knownLimits": [], "checkedAt": None}]}


def route(method, path, body):
    if path == "/api/providers" and method == "GET":
        return 200, {"providers": STATE["providers"]}
    if path.startswith("/api/providers/") and method == "PUT":
        STATE["puts"].append(body)
        p = next(p for p in STATE["providers"] if p["id"] == path.rsplit("/", 1)[1])
        p["models"] = [m for m in p["models"] if m["id"] not in (body or {}).get("removeModels", [])]
        return 200, p
    return None


lib.ROUTES.append(route)

DIALOG = "document.querySelector('.ui-dialog')"
MORE = lambda m: f"document.querySelector(\"button[aria-label='More for {m}']\")"
REPORTS = lambda: [c for c in calls() if c.startswith("GET /api/usage/report")]
MENU_ITEMS = "[...document.querySelectorAll('.menu [role=menuitem]')].map(e => e.textContent)"
BAR = lambda day, key="total": f"Number(document.querySelector('.ui-dialog .up-bar[data-day=\"{day}\"]').dataset.{key})"
TITLE = lambda day: f"document.querySelector('.ui-dialog .up-bar[data-day=\"{day}\"] title').textContent"


async def open_page(env, theme, **cfg):
    STATE["providers"], STATE["puts"] = providers(), []
    cfg.setdefault("report", ROWS)
    await env.open(theme, hash=HASH, ready=".pv-providers", **cfg)
    await open_provider(env.page)
    await env.page.until(f"!!{MORE('m')}", "the rows")


async def text(page, sel):
    return await page.js(f"(() => {{ const e = document.querySelector({sel!r}); return e ? e.textContent : null; }})()")


async def close_dialog(page):
    await page.key("Escape", "Escape", 27)
    await page.until("!document.querySelector('.ui-dialog')", "the dialog closed")


async def open_usage(page, mid):
    await model_menu(page, mid, "Usage")
    await page.until("!!document.querySelector('.ui-dialog [data-price]') && !document.querySelector('.ui-dialog [data-state=loading]')", f"the usage of {mid}")


async def cost_metric(page):
    await page.js("document.querySelector('.ui-dialog [data-metric=cost]').click()")
    await asyncio.sleep(0.2)


async def menu_checks(env, results, t, theme):
    page = env.page
    await open_page(env, theme)
    buttons = await page.js(f"[...{MORE('m')}.closest('.pv-model').querySelectorAll('button')].map(b => b.getAttribute('aria-label') || b.textContent)")
    results[f"{t}: the row has Test and '...' and no pencil or trash"] = "Test" in buttons and "More for m" in buttons and not any(b.startswith(("Edit", "Remove")) for b in buttons)
    results[f"{t}: '...' says it has a menu and that it is closed"] = await page.js(f"{MORE('m')}.getAttribute('aria-haspopup') === 'menu' && {MORE('m')}.getAttribute('aria-expanded') === 'false'")
    await page.js(f"{MORE('m')}.click()")
    await page.until("!!document.querySelector('.menu')", "the menu")
    results[f"{t}: the menu has Edit, Edit tags, Usage and Delete in that order"] = await page.js(MENU_ITEMS) == ["Edit", "Edit tags", "Usage", "Delete"]
    results[f"{t}: Delete is under a line, in the destructive colour, and '...' says open"] = await page.js(f"(() => {{ const d = [...document.querySelectorAll('.menu [role=menuitem]')][3]; return d.classList.contains('danger') && d.previousElementSibling.getAttribute('role') === 'separator' && {MORE('m')}.getAttribute('aria-expanded') === 'true'; }})()")
    await page.shot(f"menu-{t.replace(' ', '-')}")
    await page.key("Escape", "Escape", 27)
    await page.until("!document.querySelector('.menu')", "the menu closed")
    results[f"{t}: Escape closes it and the focus is back on '...'"] = await page.js(f"document.activeElement === {MORE('m')} && {MORE('m')}.getAttribute('aria-expanded') === 'false'")
    await page.key("Enter", "Enter", 13, text="\r")
    await page.until("!!document.querySelector('.menu')", "the menu by Enter")
    await page.key("ArrowDown", "ArrowDown", 40)
    await page.key("ArrowUp", "ArrowUp", 38)
    await page.key("Enter", "Enter", 13)
    await page.until("!!document.querySelector('.md-form')", "Edit by the keyboard")
    results[f"{t}: arrow keys and Enter open Edit"] = await page.js(f"{DIALOG}.querySelector('h3').textContent") == "Edit model"
    await close_dialog(page)
    await page.js(f"{MORE('m')}.click()")
    await page.js(f"{MORE('nop')}.dispatchEvent(new MouseEvent('mousedown', {{bubbles: true}})); {MORE('nop')}.click()")
    await asyncio.sleep(0.2)
    results[f"{t}: one menu is open at a time"] = await page.js("document.querySelectorAll('.menu').length") == 1 and await page.js("document.querySelector('.menu').getAttribute('aria-label')") == "Actions for nop"
    await page.key("Escape", "Escape", 27)
    await model_menu(page, "m-idle", "Delete")
    await page.until("!!document.querySelector('[role=alertdialog], .ui-confirm')", "the confirm")
    results[f"{t}: Delete asks first and has removed nothing yet"] = STATE["puts"] == [] and "Remove m-idle?" in await page.js("document.querySelector('.ui-confirm-backdrop').textContent")
    await page.js("[...document.querySelectorAll('.ui-confirm-backdrop button')].find(b => b.textContent === 'Cancel').click()")
    await asyncio.sleep(0.2)
    results[f"{t}: Cancel removes nothing"] = STATE["puts"] == [] and await page.js(f"!!{MORE('m-idle')}")
    await model_menu(page, "m-idle", "Delete")
    await page.click_text_when(".ui-confirm-backdrop", "button", "Remove", "the Remove of the confirm")
    await page.until(f"!{MORE('m-idle')}", "the row gone")
    results[f"{t}: after the confirm the model is removed"] = STATE["puts"] == [{"removeModels": ["m-idle"]}]


async def usage_checks(env, results, t, theme):
    page = env.page
    await open_page(env, theme, usage=usage(1))
    await open_usage(page, "m")
    results[f"{t}: Usage opens a dialog for the model, with its provider"] = await page.js(f"{DIALOG}.querySelector('h3').textContent") == "Usage of m" and "Gateway" in await page.js(f"{DIALOG}.querySelector('.ui-dialog-body > .hint').textContent")
    results[f"{t}: the range is 30 days by default and that is what is asked"] = REPORTS()[-1] == f"GET /api/usage/report {ago(29)} {ago(0)}" and await page.js(f"{DIALOG}.querySelector('[data-range=\"30d\"]').getAttribute('aria-pressed')") == "true"
    totals = [await text(page, f".ui-dialog [data-total={k}]") for k in ("requests", "input", "output")]
    results[f"{t}: the totals are this model's alone, a named credential's counted and a longer id not"] = totals == ["13 requests", "1400 tokens in", "240 tokens out"]
    results[f"{t}: an estimated cost shows the sum with ≈ and the words"] = await text(page, ".ui-dialog [data-total=cost]") == "≈ $0.42 spent, estimated from the price"
    results[f"{t}: requests with no price are counted, with Set a price"] = await text(page, ".ui-dialog [data-unpriced]") == "1 request has no price Set a price"
    results[f"{t}: the chart has a bar for each of 30 days, with the requests of the three"] = await page.js(f"{DIALOG}.querySelectorAll('.up-bar').length") == 30 and [await page.js(BAR(ago(n))) for n in (0, 1, 2, 3)] == [10, 2, 1, 0]
    table = await page.js("[...document.querySelectorAll('.ui-dialog [data-by-source] tbody tr')].map(r => [...r.cells].map(c => c.textContent))")
    results[f"{t}: by source: a row for each source that had a request"] = table == [["Chat", "10", "1000 in, 200 out", "≈ $0.40"], ["Voice", "1", "100 in, 10 out", "unknown (1)"], ["Tasks", "2", "300 in, 30 out", "$0.02"]]
    results[f"{t}: the price now is the row's, with where it comes from"] = await text(page, ".ui-dialog [data-price]") == "Price: $1.00 / $4.00 per million tokens (yours)."
    await page.shot(f"usage-{t.replace(' ', '-')}")
    await cost_metric(page)
    results[f"{t}: Cost draws the dollars of each day"] = [round(await page.js(BAR(ago(n))), 2) for n in (0, 1, 2)] == [0.40, 0.02, 0]
    results[f"{t}: an estimate is marked in the bar's title, a day of unknown cost is never $0.00"] = (await page.js(TITLE(ago(0)))).endswith("≈ $0.40") and (await page.js(TITLE(ago(2)))).endswith("1 request of unknown cost") and "$" not in await page.js(TITLE(ago(2)))
    await page.shot(f"usage-cost-{t.replace(' ', '-')}")
    results[f"{t}: the dialog does not scroll sideways"] = await page.js("(() => { const b = document.querySelector('.ui-dialog-body'); return b.scrollWidth <= b.clientWidth + 1; })()")
    before = len(REPORTS())
    usage_set(usage(2))
    await page.js("window.__emit({type: 'usageChanged', provider: 'gw'})")
    await asyncio.sleep(1)
    results[f"{t}: a usageChanged reads the report again"] = len(REPORTS()) == before + 1
    await page.js("document.querySelector('.ui-dialog [data-range=today]').click()")
    await asyncio.sleep(0.5)
    results[f"{t}: another range is asked for and shown"] = REPORTS()[-1] == f"GET /api/usage/report {ago(0)} {ago(0)}" and await text(page, ".ui-dialog [data-total=requests]") == "10 requests"
    await close_dialog(page)
    results[f"{t}: closing gives the focus back to '...'"] = await page.js(f"document.activeElement === {MORE('m')}")
    before = len(REPORTS())
    usage_set(usage(3))
    await page.js("window.__emit({type: 'usageChanged', provider: 'gw'})")
    await asyncio.sleep(1)
    results[f"{t}: a closed dialog reads nothing"] = len(REPORTS()) == before
    await open_usage(page, "m-mini")
    results[f"{t}: the longer id has its own rows only"] = await text(page, ".ui-dialog [data-total=requests]") == "99 requests"
    await close_dialog(page)
    await open_usage(page, "rep")
    results[f"{t}: a reported cost says so, with no ≈"] = await text(page, ".ui-dialog [data-total=cost]") == "$0.50 spent, reported by the provider"
    await close_dialog(page)
    await open_usage(page, "two")
    results[f"{t}: two currencies are two sums"] = await page.js("[...document.querySelectorAll('.ui-dialog [data-total=cost]')].map(e => e.textContent)") == ["2.00 EUR spent, reported by the provider", "$1.00 spent, reported by the provider"]
    await cost_metric(page)
    results[f"{t}: and their cost is not drawn, in words"] = await text(page, ".ui-dialog [data-cost=currencies]") == "Costs in more than one currency are not drawn: 2.00 EUR, $1.00." and await page.js(f"!{DIALOG}.querySelector('.up-bar')")
    await close_dialog(page)
    await open_usage(page, "nop")
    results[f"{t}: an unpriced model has no sum and says its requests have no price"] = await page.js(f"!{DIALOG}.querySelector('[data-total=cost]')") and (await text(page, ".ui-dialog [data-unpriced]")).startswith("3 requests have no price") and await text(page, ".ui-dialog [data-price]") == "No price set Set a price"
    await cost_metric(page)
    results[f"{t}: and its cost is unknown, never $0.00"] = await text(page, ".ui-dialog [data-cost=none]") == "No cost is known in this range." and "$0.00" not in await page.js(f"{DIALOG}.textContent")
    await page.shot(f"usage-unpriced-{t.replace(' ', '-')}")
    await page.js("document.querySelector('.ui-dialog [data-unpriced] [data-set-price]').click()")
    await page.until("!!document.querySelector('.md-form')", "Edit from Set a price")
    results[f"{t}: Set a price closes the dialog and opens Edit of that model"] = await page.js("document.querySelectorAll('.ui-dialog').length === 1 && document.querySelector('.md-form [data-field=id]').value === 'nop'")
    results[f"{t}: and it does so on the provider's own screen"] = await page.js("location.pathname.startsWith('/settings/models/') && !!document.querySelector('.pv-provider')")
    await close_dialog(page)
    await open_provider(page, "Local box")
    await page.until(f"!!{MORE('qwen')}", "the local provider's row")
    await open_usage(page, "qwen")
    results[f"{t}: a local model costs nothing and has no Spent"] = await text(page, ".ui-dialog [data-free]") == "A local model costs nothing." and await page.js(f"!{DIALOG}.querySelector('[data-total=cost], [data-set-price]')") and await text(page, ".ui-dialog [data-by-source] tbody [data-col=cost]") == "free"
    await page.js("document.querySelector('.ui-dialog [data-usage-link]').click()")
    await page.until("!document.querySelector('.ui-dialog') && !!document.querySelector('[data-export=csv]')", "the Usage page")
    results[f"{t}: the link opens the Usage page, from the provider's own screen, at the page's address"] = await page.js("location.pathname") == "/settings/usage"


async def state_checks(env, results, t, theme):
    page = env.page
    await open_page(env, theme, report=[])
    await open_usage(page, "m")
    results[f"{t}: an empty range says so, with no chart, and keeps the price"] = await text(page, ".ui-dialog [data-state=empty]") == "Nothing used in this range yet." and await page.js(f"!{DIALOG}.querySelector('.up-chart')")
    await open_page(env, theme, report_delay=1.2)
    await model_menu(page, "m", "Usage")
    results[f"{t}: while the report is read the dialog says so"] = await text(page, ".ui-dialog [data-state=loading]") == "Reading the usage..."
    await page.until("!!document.querySelector('.ui-dialog [data-totals]')", "the totals after the delay")
    await open_page(env, theme, report_fail_first=1)
    await model_menu(page, "m", "Usage")
    await page.until("!!document.querySelector('.ui-dialog [data-state=error]')", "the error")
    results[f"{t}: a failed read says why and offers Retry"] = "the usage counters are busy" in await text(page, ".ui-dialog [data-state=error]")
    await page.js("document.querySelector('.ui-dialog [data-state=error] button').click()")
    await page.until("!!document.querySelector('.ui-dialog [data-totals]')", "the totals after Retry")
    results[f"{t}: Retry reads again"] = await page.js(f"!{DIALOG}.querySelector('[data-state=error]')")


def unit_checks(results):
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    done = subprocess.run(["node", os.path.join(root, "scripts", "model_usage_unit.mjs")], capture_output=True, text=True, timeout=60)
    for line in done.stdout.splitlines():
        word, _, name = line.partition(" ")
        results[name] = word == "PASS"
    results["unit: the checks ran to their end"] = done.returncode == 0
    if done.returncode != 0:
        print(done.stdout, done.stderr)


async def main():
    results = {}
    unit_checks(results)
    async with Env("kagent-model-usage", SHOTS) as env:
        for w, h in ((1200, 820), (340, 460)):
            await env.size(w, h)
            for theme in ("dark", "light"):
                t = f"{theme} {w}x{h}"
                await menu_checks(env, results, t, theme)
                await usage_checks(env, results, t, theme)
                await state_checks(env, results, t, theme)
        errors = [e for e in env.page.errors if "status of 500" not in e]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
