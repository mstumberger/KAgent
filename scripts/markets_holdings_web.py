"""The Holdings card of the Markets view (docs/specs/markets.md section 14.9), for scripts/test-markets-web.py: the mocked `/api/markets/holdings` routes
and the checks. The mock makes the numbers the way the daemon does (exact decimals, cents rounded half away from zero) so the page is checked against
real-looking amounts; invented positions only. Money is text, as the daemon sends it."""
import asyncio, json, re
from decimal import Decimal, ROUND_HALF_UP
import picker_web_lib as lib

NOW = 1_795_780_800
HOLD = {"lots": [], "stops": {}, "next": 1, "fail": False, "refuse": "", "fx": None}
PRICES = {"BTC": (Decimal("59654.9"), 20, False, Decimal("-2.5"), "Bitcoin"), "NVDA": (Decimal("183.41"), 5 * 86400, True, None, "Nvidia"), "ETH": (None, None, False, None, "Ethereum")}
SEED = [("BTC", "0.5", "40000", "2026-06-01", "first buy"), ("ETH", "2", "2500", "", ""), ("NVDA", "10", "120.5", "2026-03-02", "")]


def reset():
    HOLD.update(lots=[], stops={}, next=1, fail=False, refuse="", fx=None)


def seed():
    for t, q, p, d, n in SEED:
        add(t, q, p, d, n)


def add(t, q, p, d="", n=""):
    HOLD["lots"].append({"id": HOLD["next"], "ticker": t, "quantity": q, "price": p, "date": d, "note": n})
    HOLD["next"] += 1


def cents(x):
    return x.quantize(Decimal("0.01"), rounding=ROUND_HALF_UP)


def money(x):
    c = cents(x)
    return f"{c:,.2f}"


def amount(x):
    s = f"{x.quantize(Decimal('0.00000001'), rounding=ROUND_HALF_UP):f}"
    s = s.rstrip("0")
    whole, _, frac = s.partition(".")
    return f"{whole}.{frac.ljust(2, '0')}"


def position(t):
    lots = [l for l in HOLD["lots"] if l["ticker"] == t]
    qty = sum(Decimal(l["quantity"]) for l in lots)
    cost = sum(Decimal(l["quantity"]) * Decimal(l["price"]) for l in lots)
    price, age, delayed, chg, name = PRICES[t]
    current = price is not None and age <= (4 * 86400 if delayed else 900)
    value = qty * price if price is not None else None
    gain = value - cost if value is not None else None
    day = (value - value / (1 + chg / 100)) if current and chg is not None else None
    stop = HOLD["stops"].get(t)
    return {"ticker": t, "name": name, "class": "crypto", "currency": "USD", "onWatchlist": True, "quantity": amount(qty), "avgPrice": amount(cost / qty), "cost": money(cost), "stop": amount(Decimal(stop)) if stop else None,
            "lots": [{k: l[k] for k in ("id", "quantity", "price", "date", "note")} | {"quantity": amount(Decimal(l["quantity"])), "price": amount(Decimal(l["price"]))} for l in lots],
            "price": amount(price) if price is not None else None, "ageSecs": age, "current": current, "delayed": delayed and current, "note": "",
            "value": money(value) if value is not None else None, "gain": money(gain) if gain is not None else None, "gainPct": round(float(gain / cost * 100), 1) if gain is not None else None,
            "dayChange": money(day) if day is not None else None, "dayChangePct": float(chg) if day is not None else None,
            "stopDistancePct": round(float((price - Decimal(stop)) / Decimal(stop) * 100), 1) if stop and price is not None else None}


def state():
    tickers = sorted({l["ticker"] for l in HOLD["lots"]})
    ps = [position(t) for t in tickers]
    counted = [p for p in ps if p["current"]]
    cost = sum(Decimal(p["cost"].replace(",", "")) for p in counted)
    value = sum(Decimal(p["value"].replace(",", "")) for p in counted)
    day = sum(Decimal(p["dayChange"].replace(",", "")) for p in counted if p["dayChange"])
    totals = [{"currency": "USD", "positions": len(ps), "counted": len(counted), "notCounted": len(ps) - len(counted), "cost": money(cost), "value": money(value), "gain": money(value - cost),
               "gainPct": round(float((value - cost) / cost * 100), 1) if cost else None, "dayChange": money(day)}] if ps else []
    converted = None
    if HOLD["fx"] == "total" and ps:
        rate = Decimal("1.0733")
        t = totals[0]
        eur = lambda s: money(Decimal(s.replace(",", "")) / rate)
        converted = {"enabled": True, "currency": "EUR", "unknown": None, "total": {"currency": "EUR", "positions": t["positions"], "counted": t["counted"], "notCounted": t["notCounted"], "cost": eur(t["cost"]), "value": eur(t["value"]),
                     "gain": eur(t["gain"]), "gainPct": t["gainPct"], "dayChange": eur(t["dayChange"]), "rateDate": "2026-11-27", "rates": [{"currency": "USD", "perEur": "1.0733"}]}}
    elif HOLD["fx"] == "unknown":
        converted = {"enabled": True, "currency": "EUR", "total": None, "unknown": "the last ECB rate is of 2026-11-20, 7 days old: a total is not made from a rate that old"}
    return {"positions": ps, "totals": totals, "converted": converted, "limits": {"lots": 500, "perAsset": 50, "note": 120}}


def route(method, path, body):
    if not path.startswith("/api/markets/holdings"):
        return None
    lib.CALLS.append(f"{method} {path} {json.dumps(body, sort_keys=True)}" if body is not None else f"{method} {path}")
    if HOLD["fail"]:
        return 500, {"error": {"code": "internal", "message": "the holdings could not be read"}}
    if HOLD["refuse"] and method != "GET":
        return 400, {"error": {"code": "invalid_input", "message": HOLD["refuse"]}}
    if path == "/api/markets/holdings" and method == "GET":
        return 200, state()
    if path == "/api/markets/holdings" and method == "POST":
        add(body["ticker"], body["quantity"], body["price"], body.get("date", ""), body.get("note", ""))
        return 201, position(body["ticker"])
    m = re.match(r"^/api/markets/holdings/lots/(\d+)$", path)
    if m:
        lot = next((l for l in HOLD["lots"] if l["id"] == int(m.group(1))), None)
        if lot is None:
            return 404, {"error": {"code": "not_found", "message": "no lot"}}
        if method == "DELETE":
            HOLD["lots"].remove(lot)
            return 204, {}
        lot.update(quantity=body["quantity"], price=body["price"], date=body.get("date", ""), note=body.get("note", ""))
        return 200, position(lot["ticker"])
    m = re.match(r"^/api/markets/holdings/([A-Z.-]+)/stop$", path)
    if m and method == "PUT":
        if body["stop"] is None:
            HOLD["stops"].pop(m.group(1), None)
        else:
            HOLD["stops"][m.group(1)] = body["stop"]
        return 200, position(m.group(1))
    m = re.match(r"^/api/markets/holdings/([A-Z.-]+)$", path)
    if m and method == "DELETE":
        HOLD["lots"] = [l for l in HOLD["lots"] if l["ticker"] != m.group(1)]
        return 204, {}
    return None


async def check(env, results, theme, go, setv, pick, calls, forbidden, hash_alerts):
    page = env.page
    t = f"{theme} holdings"
    js = page.js

    async def open_card(w=1200, h=820):
        await go(env, theme, w, h, hash_alerts)
        await page.until("!!document.querySelector('.mk-tabs')", "tabs")
        await js("document.querySelector('.mk-tabs [data-tab=markets]').click()")
        await page.until("!!document.querySelector('[data-testid=holdings-card]') && !document.querySelector('[data-testid=holdings-card]').innerText.includes('loading')", "the holdings card")

    async def click(label, scope="[data-testid=holdings-card]"):
        await js(f"[...document.querySelectorAll('{scope} button')].find(b => b.textContent === '{label}').click()")

    reset()
    await js("try { localStorage.removeItem('kagent.markets.hideAmounts') } catch (e) {}")
    await open_card()
    results[f"{t}: with nothing typed in, the card says so and promises nothing leaves the computer"] = await js("(() => { const c = document.querySelector('[data-testid=holdings-card]').innerText; return c.includes('You have typed in no holdings') && c.includes('stays on this computer'); })()")
    seed()
    await js("localStorage.removeItem('kagent.markets.hideAmounts')")
    await open_card()
    await page.until("document.querySelectorAll('[data-position]').length === 3", "three positions")
    results[f"{t}: a position shows its quantity, average price, cost, value, gain with percent and the day"] = await js("""(() => { const p = document.querySelector('[data-position=BTC]'); const f = k => p.querySelector(`[data-f=${k}]`).textContent.replace(/\\s+/g, ' ').trim();
      return f('quantity') === '0.50' && f('avg') === '40000.00 USD' && f('cost') === '20,000.00 USD' && f('price').startsWith('59654.90 USD') && f('value') === '29,827.45 USD' && f('gain') === '+9,827.45 USD (+49.1 %)' && f('day') === '-764.81 USD'; })()""")
    results[f"{t}: a position with no quote says no price yet and shows no value or gain"] = await js("(() => { const p = document.querySelector('[data-position=ETH]'); return p.querySelector('[data-f=noprice]').innerText.includes('no price yet') && !p.querySelector('[data-f=value]') && !p.querySelector('[data-f=gain]'); })()")
    results[f"{t}: a stale price is marked, its value says how old it is and it is not drawn as a gain or a loss"] = await js("(() => { const p = document.querySelector('[data-position=NVDA]'); const v = p.querySelector('[data-f=value]').parentElement; return !!p.querySelector('[data-testid=stale-mark]') && v.innerText.includes('Value as of 5 days ago') && v.classList.contains('old') && !p.querySelector('[data-f=day]') && p.innerText.includes('Gain (not current)'); })()")
    results[f"{t}: the total is per currency, counts only current prices and says how many it left out"] = await js("(() => { const x = document.querySelector('[data-testid=total-USD]'); const f = k => x.querySelector(`[data-f=${k}]`).textContent; return f('t-value') === 'Value 29,827.45' && f('t-cost') === 'Cost 20,000.00' && f('t-gain') === 'Gain +9,827.45 (+49.1 %)' && x.querySelector('[data-testid=not-counted]').innerText.startsWith('2 of 3 not counted'); })()")
    await page.shot(f"holdings-{theme}")
    # The form
    await click("Add a holding")
    await page.until("!!document.querySelector('[data-testid=lot-form]')", "the form")
    await setv(page, "Lot quantity", "1e-7")
    await setv(page, "Lot price", "10")
    await js("document.querySelector('[data-testid=lot-form] button[type=submit]').click()")
    await page.until("!!document.querySelector('[data-testid=lot-problem]')", "the inline problem")
    results[f"{t}: the form says why before sending, with the daemon's sentence, and sends nothing"] = await js("document.querySelector('[data-testid=lot-problem]').innerText") == "quantity is a number above 0 with at most 8 decimals" and not any(c.startswith("POST /api/markets/holdings ") for c in calls())
    await setv(page, "Lot quantity", "0.00012345")
    await setv(page, "Lot date", "2999-01-01")
    await js("document.querySelector('[data-testid=lot-form] button[type=submit]').click()")
    results[f"{t}: a date in the future is refused inline"] = await js("document.querySelector('[data-testid=lot-problem]').innerText") == "date is a day like 2026-11-30, not in the future"
    await setv(page, "Lot date", "2026-11-20")
    await setv(page, "Lot note", "second buy")
    await js("document.querySelector('[data-testid=lot-form] button[type=submit]').click()")
    await page.until("!document.querySelector('[data-testid=lot-form]')", "saved")
    await page.until("document.querySelector('[data-position=BTC] [data-f=quantity]').textContent === '0.50012345'", "the new quantity")
    results[f"{t}: saving posts the amounts as text and the position grows by the lot"] = any(c.startswith("POST /api/markets/holdings ") and '"quantity": "0.00012345"' in c and '"price": "10"' in c and '"date": "2026-11-20"' in c and '"note": "second buy"' in c for c in calls())
    # Lots, edit, stop
    await js("document.querySelector('[data-position=BTC] details summary').click()")
    results[f"{t}: the lots are listed under the position with their dates and notes"] = await js("(() => { const l = document.querySelector('[data-position=BTC] .mk-lots').innerText; return l.includes('0.00012345 at 10.00, 2026-11-20') && l.includes('\\u201csecond buy\\u201d') && l.includes('0.50 at 40000.00, 2026-06-01'); })()")
    await js("[...document.querySelectorAll('[data-position=BTC] [data-lot] button')].find(b => b.textContent === 'Edit').click()")
    await page.until("!!document.querySelector('[data-testid=lot-form]')", "the edit form")
    results[f"{t}: editing a lot keeps its asset fixed"] = await js("document.querySelector('[data-testid=lot-form] [aria-label=\"Lot asset\"]').disabled || document.querySelector('[data-testid=lot-form] [aria-haspopup]') !== null")
    await setv(page, "Lot price", "45000")
    await js("document.querySelector('[data-testid=lot-form] button[type=submit]').click()")
    await page.until("!document.querySelector('[data-testid=lot-form]')", "edit saved")
    results[f"{t}: an edit puts the lot to its own route"] = any(c.startswith("PUT /api/markets/holdings/lots/1 ") and '"price": "45000"' in c for c in calls())
    await setv(page, "Stop for BTC", "0")
    await js("[...document.querySelectorAll('[data-position=BTC] .mk-stop button')].find(b => b.textContent === 'Set stop').click()")
    await page.until("!!document.querySelector('[data-testid=stop-problem]')", "the stop problem")
    results[f"{t}: a stop that is not a price above 0 is refused inline"] = await js("document.querySelector('[data-testid=stop-problem]').innerText") == "stop is a number above 0 with at most 8 decimals" and not any("/stop" in c for c in calls())
    await setv(page, "Stop for BTC", "50000")
    await js("[...document.querySelectorAll('[data-position=BTC] .mk-stop button')].find(b => b.textContent === 'Set stop').click()")
    await page.until("!!document.querySelector('[data-position=BTC] [data-f=stop]')", "the stop shown")
    results[f"{t}: a stop is put to its own route and shown with its distance from the price"] = any(c.startswith("PUT /api/markets/holdings/BTC/stop") and '"stop": "50000"' in c for c in calls()) and await js("document.querySelector('[data-position=BTC] [data-f=stop]').innerText.includes('50000.00') && document.querySelector('[data-position=BTC] [data-f=stop]').innerText.includes('+19.3 %')")
    await js("[...document.querySelectorAll('[data-position=BTC] [data-lot] button')].find(b => b.textContent === 'Delete lot').click()")
    await page.until("document.querySelectorAll('[data-position=BTC] [data-lot]').length === 1", "a lot deleted")
    results[f"{t}: Delete lot calls its own route"] = any(c.startswith("DELETE /api/markets/holdings/lots/") for c in calls())
    # Hide amounts
    await js("document.querySelector('[data-testid=hide-amounts]').click()")
    await page.until("document.querySelector('[data-position=BTC] [data-f=value]').textContent.includes('\\u2022')", "hidden")
    results[f"{t}: Hide amounts replaces every amount, percent and total with dots"] = await js("""(() => { const c = document.querySelector('[data-testid=holdings-card]'); const cells = [...c.querySelectorAll('[data-f]')].filter(e => !['noprice'].includes(e.dataset.f)); return cells.length > 8 && cells.every(e => !/\\d/.test(e.textContent.replace(/\\([^)]*\\)/g, ''))) && !/\\d{2,}[.,]\\d{2}/.test(c.querySelector('[data-testid=total-USD]').innerText); })()""")
    await page.shot(f"holdings-hidden-{theme}")
    await js("location.reload()")
    await page.until("!!document.querySelector('.mk-tabs')", "tabs after reload")
    await js("document.querySelector('.mk-tabs [data-tab=markets]').click()")
    await page.until("document.querySelectorAll('[data-position]').length === 3", "after reload")
    results[f"{t}: the choice is remembered in this browser"] = await js("document.querySelector('[data-testid=hide-amounts]').checked && document.querySelector('[data-position=BTC] [data-f=value]').textContent.includes('\\u2022')")
    await asyncio.sleep(0.4)
    await js("document.querySelector('[data-testid=hide-amounts]').click()")
    await page.until("!document.querySelector('[data-position=BTC] [data-f=value]').textContent.includes('\\u2022')", "shown again")
    # Delete a position, with a question first
    await js("[...document.querySelectorAll('[data-position=ETH] button')].find(b => b.textContent === 'Delete').click()")
    await page.until("!!document.querySelector('[data-position=ETH] [role=alertdialog]')", "the question")
    results[f"{t}: deleting a position asks first and nothing is sent until the owner says yes"] = not any(c.startswith("DELETE /api/markets/holdings/ETH") for c in calls())
    await js("document.querySelector('[data-position=ETH] [data-testid=confirm-delete]').click()")
    await page.until("!document.querySelector('[data-position=ETH]')", "deleted")
    results[f"{t}: Yes, delete removes it by its own route"] = any(c.startswith("DELETE /api/markets/holdings/ETH") for c in calls())
    # A refusal of the daemon and a card that cannot load
    HOLD["refuse"] = "at most 50 lots for one asset"
    await click("Add a holding")
    await setv(page, "Lot quantity", "1")
    await setv(page, "Lot price", "1")
    await js("document.querySelector('[data-testid=lot-form] button[type=submit]').click()")
    await page.until("!!document.querySelector('[data-testid=holdings-error]')", "the refusal")
    results[f"{t}: a refusal of the daemon is shown as it is said"] = await js("document.querySelector('[data-testid=holdings-error]').innerText") == "at most 50 lots for one asset"
    HOLD["refuse"] = ""
    # Narrow and words
    for w, h in ((700, 500), (340, 460)):
        await env.size(w, h)
        await asyncio.sleep(0.3)
        results[f"{t} {w}x{h}: the card does not scroll sideways"] = await js("document.documentElement.scrollWidth <= innerWidth + 1")
    await page.shot(f"holdings-narrow-{theme}")
    await env.size(1200, 820)
    results[f"{t}: no forbidden word and no advice to buy or sell is in the card's own words"] = not forbidden.search(await js("document.querySelector('[data-testid=holdings-card]').innerText.replace(/Not advice[^\\n]*/g, '')")) and not re.search(r"\b(buy|sell|take profit)\b", await js("document.querySelector('[data-testid=holdings-card]').innerText.replace(/\\u201c[^\\u201d]*\\u201d/g, '')"), re.I)
    HOLD["fail"] = True
    await env.open(theme, hash=hash_alerts)
    await js("document.querySelector('.mk-tabs [data-tab=markets]').click()")
    await page.until("!!document.querySelector('[data-testid=holdings-error]')", "the load error")
    results[f"{t}: a card that cannot load says why instead of staying blank"] = "could not be read" in await js("document.querySelector('[data-testid=holdings-error]').innerText")
    HOLD["fail"] = False
    # The rule form for a position
    reset()
    seed()
    await open_card()
    await js("[...document.querySelectorAll('.mk-rules button')].find(b => b.textContent === 'New rule').click()")
    await page.until("!!document.querySelector('[data-testid=rule-form]')", "the rule form")
    await pick(page, "document.querySelector('[aria-label=\"Rule condition\"]')", "the gain of my position (negative: loss) reaches")
    await setv(page, "Rule name", "BTC up")
    await setv(page, "Rule value", "0")
    await js("document.querySelector('[data-testid=rule-form] button[type=submit]').click()")
    await page.until("!!document.querySelector('[data-testid=rule-problem]')", "the rule problem")
    results[f"{t}: a rule on the position has no window and asks for a gain or a loss in the daemon's words"] = await js("!document.querySelector('[aria-label=\"Rule days\"]')") and await js("document.querySelector('[data-testid=rule-problem]').innerText") == "value for position_gain_pct is 0.5 to 1000 (a gain) or -95 to -0.5 (a loss), in percent"
    await setv(page, "Rule value", "-20")
    await js("document.querySelector('[data-testid=rule-form] button[type=submit]').click()")
    await page.until("!document.querySelector('[data-testid=rule-problem]')", "a loss is allowed")
    results[f"{t}: a negative value is a loss and is sent"] = any(c.startswith("POST /api/markets/rules ") and '"condition": "position_gain_pct"' in c and '"value": -20' in c for c in calls())
    # Totals in one currency (markets.md section 14.11): off shows nothing, a total names the date of the rate, an old rate says unknown
    results[f"{t}: with the conversion off there is no total in one currency and the hint says where to turn it on"] = await js("!document.querySelector('[data-testid=total-converted]') && document.querySelector('[data-testid=holdings-card]').innerText.includes('turn it on in Settings, Markets')")
    HOLD["fx"] = "total"
    await open_card()
    results[f"{t}: a converted total names its currency, the date of the rate and the source, and is not the per-currency total"] = await js("""(() => { const c = document.querySelector('[data-testid=total-converted]'); return !!c && c.innerText.includes('Total in EUR') && c.querySelector('[data-testid=rate-date]').innerText.includes('2026-11-27') && c.innerText.includes('European Central Bank') && c.querySelector('[data-f=c-value]').innerText !== document.querySelector('[data-testid=total-USD] [data-f=t-value]').innerText; })()""")
    await js("document.querySelector('[data-testid=total-converted]').scrollIntoView({block: 'center'})")
    await page.shot(f"holdings-converted-{theme}")
    await js("document.querySelector('[data-testid=hide-amounts]').click()")
    await asyncio.sleep(0.2)
    results[f"{t}: Hide amounts hides the converted total too"] = await js("(() => { const c = document.querySelector('[data-testid=total-converted]'); return [...c.querySelectorAll('[data-f]')].every(e => !/\\d/.test(e.textContent.replace(/\\([^)]*\\)/g, ''))); })()")
    await js("document.querySelector('[data-testid=hide-amounts]').click()")
    HOLD["fx"] = "unknown"
    await open_card()
    results[f"{t}: with an old rate the total is unknown, says why, and shows no number"] = await js("(() => { const c = document.querySelector('[data-testid=total-converted]'); return !!c && c.querySelector('[data-testid=converted-unknown]').innerText.includes('7 days old') && !c.querySelector('[data-f]') && !/\\d+[.,]\\d\\d/.test(c.innerText.replace(/2026-11-20|\\d+ days/g, '')); })()")
    for w, h in ((700, 500), (360, 460)):
        await env.size(w, h)
        await asyncio.sleep(0.3)
        results[f"{t} {w}x{h}: the converted line does not scroll sideways"] = await js("document.documentElement.scrollWidth <= innerWidth + 1")
    await js("document.querySelector('[data-testid=total-converted]').scrollIntoView({block: 'center'})")
    await page.shot(f"holdings-converted-narrow-{theme}")
    await env.size(1200, 820)
    HOLD["fx"] = None
