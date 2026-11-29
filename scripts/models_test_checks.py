"""The result of testing a model (models.md section 17) in headless Chrome: one toast per provider and model that changes state, the reasons,
the Test button's spinner, the mark of the row, and Test all. Part of test-providers-web.py (`h` is that script's module: its builders and
`open_models`). The mock answers `POST /api/providers/gw/test` from ANSWERS and holds a model's answer while its gate is shut.
Every wait is an `until`; the one fixed wait is the 8 s a failure toast stays, which is what is tested."""
import re, threading, time
import picker_web_lib as lib
from picker_web_lib import calls

NAME = "Gateway"
CODES = {
    "auth": ("bad key", "Authentication failed: bad key"),
    "model_not_found": ("", "Model not found"),
    "rate_limit": ("quota of 50 requests per day reached", "Rate limited: quota of 50 requests per day reached"),
    "network": ("error sending request", "Network error: error sending request"),
    "server": ("boom", "Server error: boom"),
    "no_endpoint": ("the provider has no base URL; set one on its card", "No endpoint configured: the provider has no base URL; set one on its card"),
    "provider_unavailable": ("", "This provider is currently unavailable"),
    "model_unavailable": ("overloaded", "This model is currently unavailable: overloaded"),
    "unknown": ("", "Test failed"),
}
ANSWERS = {}
GATES = {}
LOCK = threading.Lock()
RUN = {"order": [], "now": 0, "max": 0}


def answer(mid):
    if mid in ANSWERS:
        return ANSWERS[mid]
    if mid.startswith("e-"):
        code = mid[2:]
        return {"ok": False, "latencyMs": 40, "error": {"code": code, "message": CODES[code][0]}}
    return {"ok": True, "latencyMs": 80, "reply": "OK"}


def route(method, path, body):
    if method != "POST" or path != "/api/providers/gw/test":
        return None
    mid = (body or {}).get("modelId") or "m-ok"
    with LOCK:
        RUN["order"].append(mid)
        RUN["now"] += 1
        RUN["max"] = max(RUN["max"], RUN["now"])
    try:
        gate = GATES.get(mid)
        if gate:
            gate.wait(15)
        return 200, answer(mid)
    finally:
        with LOCK:
            RUN["now"] -= 1


lib.ROUTES.append(route)


def reset(**gates):
    ANSWERS.clear()
    GATES.clear()
    GATES.update({k: threading.Event() for k in gates})
    RUN.update(order=[], now=0, max=0)


def toast(key):
    return f"document.querySelector('.toast[data-key=\"{key}\"]')"


def text_of(key):
    return f"(() => {{ const t = {toast(key)}; return t ? t.querySelector('.toast-text').textContent : null; }})()"


def row_button(mid, label="Test"):
    return f"[...document.querySelectorAll('.pv-model')].find(r => r.querySelector('.pv-model-id').textContent === '{mid}')"


def click_test(mid):
    return f"{row_button(mid)}.querySelector('.pv-test').click()"


async def toast_checks(env, results, theme, h):
    page = env.page
    t = theme
    models = ["m-ok", "m-slow", "m-other"] + [f"e-{c}" for c in CODES]
    reset(**{"m-slow": 1})
    await h.open_models(env, theme, [h.provider("gw", NAME, [h.row(m) for m in models], template="custom")])
    await page.until("document.querySelectorAll('.pv-model').length === 12", "the rows of the gateway")
    key = "model-test:gw:m-slow"
    # Pending: the text, a spinner, the button spins and is disabled, another model stays testable.
    await page.js(click_test("m-slow"))
    await page.until(f"{text_of(key)} === 'Testing {NAME} / m-slow'", "the pending toast")
    results[f"{t}: a test is a toast 'Testing <provider> / <model>' with a spinner"] = await page.js(f"!!{toast(key)}.querySelector('.spinner')")
    results[f"{t}: the pending toast can be closed and has its Dismiss button"] = await page.js(f"!!{toast(key)}.querySelector('.toast-close')")
    button = row_button("m-slow") + ".querySelector('.pv-test')"
    results[f"{t}: the model's Test button spins and is disabled while its test runs"] = await page.js(f"{button}.disabled && !!{button}.querySelector('.spinner')")
    results[f"{t}: another model's Test button stays enabled"] = await page.js(f"!{row_button('m-other')}.querySelector('.pv-test').disabled")
    await page.shot(f"modeltest-pending-{theme}")
    # Still pending after longer than a notice would stay: no timeout (the info toast is 6 s; this one waits for its answer).
    # (The wait is the point: the toast must outlive the 6 s of an info toast.)
    time.sleep(6.5)
    results[f"{t}: the pending toast has no timeout"] = await page.js(f"!!{toast(key)}")
    GATES["m-slow"].set()
    await page.until(f"{text_of(key)} === '{NAME} / m-slow connected'", "the success toast")
    results[f"{t}: the same toast becomes '<provider> / <model> connected' (one toast, no spinner)"] = await page.js(f"document.querySelectorAll('.toast[data-key=\"{key}\"]').length === 1 && !{toast(key)}.querySelector('.spinner')")
    results[f"{t}: the success toast's second line has the time and the first words of the reply"] = await page.js(f"{toast(key)}.querySelector('.toast-detail').textContent") == '80 ms, "OK"'
    results[f"{t}: the Test button is enabled again"] = await page.js(f"!{button}.disabled && !{button}.querySelector('.spinner')")
    await page.shot(f"modeltest-success-{theme}")
    await page.js(f"{toast(key)}.querySelector('.toast-close').click()")
    await page.until(f"!{toast(key)}", "the success toast closed")
    results[f"{t}: a success toast can be closed"] = True
    # The key: the same model replaces, another one adds.
    await page.js(click_test("m-ok"))
    await page.until(f"{text_of('model-test:gw:m-ok')} === '{NAME} / m-ok connected'", "m-ok connected")
    await page.js(click_test("m-ok"))
    await page.js(click_test("m-other"))
    await page.until(f"{text_of('model-test:gw:m-other')} === '{NAME} / m-other connected'", "m-other connected")
    results[f"{t}: a second test of the same model replaces its toast, another model's stands beside it"] = await page.js("document.querySelectorAll('.toast[data-key^=\"model-test:gw:m-\"]').length === 2")
    await page.js("document.querySelectorAll('.toast-close').forEach(b => b.click())")
    # Every reason, word for word.
    for code, (_, shown) in CODES.items():
        k = f"model-test:gw:e-{code}"
        await page.js(click_test(f"e-{code}"))
        await page.until(f"{text_of(k)} !== null && !{toast(k)}.classList.contains('pending')", f"the failure of {code}")
        got = await page.js(text_of(k))
        results[f"{t}: a {code} failure says why"] = got == f"Failed to connect {NAME} / e-{code}: {shown}"
        if got != f"Failed to connect {NAME} / e-{code}: {shown}":
            print("GOT", repr(got))
        await page.js(f"{toast(k)}.querySelector('.toast-close').click()")
    # The provider card's button uses the same toast with the provider's name alone.
    await page.js("[...document.querySelectorAll('.pv-form button')].find(b => b.textContent.includes('Test connection')).click()")
    await page.until(f"{text_of('model-test:gw')} === '{NAME} connected'", "the card's test")
    results[f"{t}: Test connection is the same toast, named by the provider alone"] = True
    await page.js("document.querySelectorAll('.toast-close').forEach(b => b.click())")
    # The failure stays 8 s: the wait is what is tested.
    await page.js(click_test("e-auth"))
    k = "model-test:gw:e-auth"
    await page.until(f"{text_of(k)} !== null && !{toast(k)}.classList.contains('pending')", "the failure to time")
    start = time.time()
    await page.until(f"!{toast(k)}", "the failure toast to go", seconds=14)
    gone = time.time() - start
    results[f"{t}: a failure toast goes after 8 s"] = 6.5 <= gone <= 9.5
    if not 6.5 <= gone <= 9.5:
        print("GONE AFTER", gone)
