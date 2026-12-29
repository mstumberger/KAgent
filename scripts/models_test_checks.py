"""The result of testing a model (models.md section 17) in headless Chrome: one toast per provider and model that changes state, the reasons,
the Test button's spinner, the mark of the row, and Test all. Part of test-providers-web.py (`h` is that script's module: its builders and
`open_models`). The mock answers `POST /api/providers/gw/test` from ANSWERS and holds a model's answer while its gate is shut.
Every wait is an `until`; the one fixed wait is the 8 s a failure toast stays, which is what is tested."""
import asyncio, re, threading, time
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
    await page.js("[...document.querySelectorAll('.ui-section-actions button')].find(b => b.textContent.includes('Test connection')).click()")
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


async def until_python(check, what, seconds=10):
    end = time.time() + seconds
    while time.time() < end:
        if check():
            return
        await asyncio.sleep(0.1)
    raise RuntimeError(f"timeout: {what}")


def buttons(label):
    return f"[...document.querySelectorAll('.pv-models-head button')].find(b => b.textContent.trim().startsWith('{label}'))"


def mark_of(mid):
    return f"(() => {{ const m = {row_button(mid)}.querySelector('.pv-mark'); return m ? [m.classList.contains('ok') ? 'ok' : 'bad', m.title] : null; }})()"


async def all_checks(env, results, theme, h):
    """The marks of the rows, Test all (one at a time, with its count and its summary) and Stop."""
    page = env.page
    t = theme
    reset()
    ANSWERS["a-2"] = {"ok": False, "latencyMs": 40, "error": {"code": "auth", "message": "bad key"}}
    rows = [h.row("a-1"), h.row("a-2"), h.row("a-3"), h.row("off-1", enabled=False), h.row("embed-1", roles=(), details={"kind": "embedding", "free": False, "gated": False}), h.row("live-1", roles=("live",))]
    provider = h.provider("gw", NAME, rows, template="custom")
    await h.open_models(env, theme, [provider])
    await page.until("document.querySelectorAll('.pv-model').length === 6", "the rows")
    # The mark of a row after one test, kept when its toast is gone.
    await page.js(click_test("a-1"))
    await page.until(f"{mark_of('a-1')} !== null", "the mark of a-1")
    results[f"{t}: a passed test leaves a green mark with the time and the reply as its title"] = await page.js(mark_of("a-1")) == ["ok", '80 ms, "OK"']
    await page.js(click_test("a-2"))
    await page.until(f"{mark_of('a-2')} !== null", "the mark of a-2")
    results[f"{t}: a failed test leaves a red mark with the reason as its title"] = await page.js(mark_of("a-2")) == ["bad", "Authentication failed: bad key"]
    await page.js("document.querySelectorAll('.toast-close').forEach(b => b.click())")
    await page.until("document.querySelectorAll('.toast').length === 0", "the toasts closed")
    results[f"{t}: the marks stay when the toasts are gone"] = await page.js(mark_of("a-1")) is not None and await page.js(mark_of("a-2")) is not None
    await page.shot(f"modeltest-marks-{theme}")
    await h.open_models(env, theme, [provider])
    await page.until("document.querySelectorAll('.pv-model').length === 6", "the rows after a reload")
    results[f"{t}: the marks are gone when the page is left"] = await page.js("document.querySelectorAll('.pv-mark').length === 0")
    # Test all: the count first, Cancel does nothing.
    reset()
    ANSWERS["a-2"] = {"ok": False, "latencyMs": 40, "error": {"code": "auth", "message": "bad key"}}
    await page.js(f"{buttons('Test all')}.click()")
    await page.until("!!document.querySelector('.ui-confirm')", "the question")
    asked = await page.js("document.body.innerText")
    results[f"{t}: Test all says how many requests it makes before it starts"] = "makes 3 requests" in asked
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent.trim() === 'Cancel').click()")
    await page.until("!document.body.innerText.includes('makes 3 requests')", "the question closed")
    results[f"{t}: Cancel makes no request"] = RUN["order"] == []
    await page.js(f"{buttons('Test all')}.click()")
    await page.until("document.body.innerText.includes('makes 3 requests')", "the question again")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent.trim() === 'Test all' && b.closest('.ui-confirm')).click()")
    await page.until(f"{text_of('model-test:gw:all')} !== null", "the summary toast", seconds=15)
    results[f"{t}: Test all tests the enabled chat models one after another, in order, never two at once"] = RUN["order"] == ["a-1", "a-2", "a-3"] and RUN["max"] == 1
    results[f"{t}: it ends with one summary toast: 2 connected, 1 failed"] = await page.js(text_of("model-test:gw:all")) == f"{NAME}: 2 connected, 1 failed"
    results[f"{t}: the summary of a failure is an error toast"] = await page.js(f"{toast('model-test:gw:all')}.classList.contains('error')")
    results[f"{t}: each model has its mark"] = [await page.js(mark_of(m)) for m in ("a-1", "a-2", "a-3")] == [["ok", '80 ms, "OK"'], ["bad", "Authentication failed: bad key"], ["ok", '80 ms, "OK"']]
    results[f"{t}: the disabled, embedding and live-only rows were not tested"] = all([await page.js(mark_of(m)) is None for m in ("off-1", "embed-1", "live-1")])
    await page.shot(f"modeltest-all-{theme}")
    await page.js("document.querySelectorAll('.toast-close').forEach(b => b.click())")
    # Stop: the model that runs finishes, the rest is not tested, the summary says so.
    reset(**{"a-2": 1})
    await page.js(f"{buttons('Test all')}.click()")
    await page.until("document.body.innerText.includes('makes 3 requests')", "the question for Stop")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent.trim() === 'Test all' && b.closest('.ui-confirm')).click()")
    await page.until(f"!!{buttons('Stop')}", "the Stop button")
    await until_python(lambda: "a-2" in RUN["order"], "a-2 requested")
    results[f"{t}: while it runs the button is Stop with the count"] = (await page.js(f"{buttons('Stop')}.textContent")).strip() == "Stop (1 of 3)"
    await page.js(f"{buttons('Stop')}.click()")
    await page.until(f"{buttons('Stopping')}?.disabled === true", "Stopping")
    GATES["a-2"].set()
    await page.until(f"{text_of('model-test:gw:all')} !== null", "the summary after Stop", seconds=15)
    results[f"{t}: Stop ends it after the running request; the summary counts what was not tested"] = RUN["order"] == ["a-1", "a-2"] and await page.js(text_of("model-test:gw:all")) == f"{NAME}: 2 connected, 0 failed, 1 not tested"
    results[f"{t}: the Test all button is back after the end"] = await page.js(f"!!{buttons('Test all')}")


LONG_ID = "vendor/" + "an-extremely-long-model-name-" * 2 + "preview-20261228-thinking"
# One row's measures: its height, the name's widths and title, and whether Test and the menu button stand on its line and inside it.
ROW = """((mid) => { const row = [...document.querySelectorAll('.pv-model')].find(r => r.querySelector('.pv-model-id').title === mid);
  const name = row.querySelector('.pv-model-id'), r = row.getBoundingClientRect(), n = name.getBoundingClientRect();
  const buttons = [...row.querySelectorAll('.pv-test, .pv-iconbtn')].map(b => b.getBoundingClientRect());
  const marks = row.querySelector('.pv-marks'), k = marks.getBoundingClientRect();
  const cut = [...marks.children].map(b => b.getBoundingClientRect()).filter(b => b.top < k.bottom - 1 && b.right > k.right + 1).length;
  return {cut, height: r.height, client: name.clientWidth, scroll: name.scrollWidth, title: name.title, buttons: buttons.length,
    inside: buttons.every(b => b.left >= r.left - 1 && b.right <= r.right + 1 && b.top >= r.top && b.bottom <= r.bottom),
    line: buttons.every(b => Math.abs((b.top + b.bottom) / 2 - (n.top + n.bottom) / 2) <= 4)}; })"""


async def long_name_checks(env, results, theme, h):
    """A long model name stays on one line, cut with "...", and the row's buttons stay on it (also a gated row, with its badge and price)."""
    page = env.page
    t = theme
    extra = {"kind": "chat", "free": False, "gated": False, "inputPrice": 1.07, "outputPrice": 8.5}
    gated, tagged = LONG_ID + "-free", LONG_ID + "-tags"
    rows = [h.row("m-short"), h.row(LONG_ID, details=extra, supportsImage=True, contextWindow=1000000), h.row(gated, details={**extra, "free": True, "gated": True}),
            h.row(tagged, details=extra, supportsImage=True)]
    rows[2]["locked"] = True
    rows[3]["tags"] = ["coding", "local-only", "long-context", "quantized", "thinking", "tools", "vision", "red-team"]  # 8: the most a row keeps (models.md section 14.0)
    assert len(LONG_ID) >= 90
    for w, h_ in ((1200, 820), (360, 640)):
        await env.size(w, h_)
        await h.open_models(env, theme, [h.provider("gw", NAME, rows, template="custom")])
        await env.size(w, h_)
        await page.until("document.querySelectorAll('.pv-model').length === 4", "the rows")
        await asyncio.sleep(0.3)
        short = await page.js(f"({ROW})('m-short')")
        for what, mid in (("a long name", LONG_ID), ("a long name of a gated model", gated), ("a long name with eight tags", tagged)):
            m = await page.js(f"({ROW})({mid!r})")
            checks = {"the name is cut": m["scroll"] > m["client"], "its title holds the full id": m["title"] == mid,
                      "Test and the menu are inside the row": m["buttons"] == 2 and m["inside"],
                      "the name keeps at least 60 px": m["client"] >= 60,
                      "no badge is cut in half": m["cut"] == 0}
            checks["the row is as high as a short one"] = abs(m["height"] - short["height"]) < 1
            checks["Test and the menu are on its line"] = m["line"]
            if mid == tagged:
                checks["the tag that warns is the first badge"] = await page.js(f"[...document.querySelectorAll('.pv-model')].find(r => r.querySelector('.pv-model-id').title === {mid!r}).querySelector('.pv-marks .ui-badge').textContent") == "red-team"
            for k, v in checks.items():
                results[f"{t}: {w} px, {what}: {k}"] = v
            if not all(checks.values()):
                print("  ", t, w, what, m, short)
        await page.js("document.querySelector('.pv-models').scrollIntoView({block: 'start'})")
        await page.shot(f"long-name-{w}-{theme}")
    await env.size(1200, 820)
