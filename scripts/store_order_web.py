"""api.md section 4: an older answer never replaces newer state in the store (the state, the open conversation, its task text, its subagents).

A module of test-loop-web.py. Each check keeps one GET's answer in the page (`window.fetch` is wrapped: `HOLD`), lets something newer happen, then
lets the answer go and reads what the page shows."""
import asyncio, json
import picker_web_lib as lib

# `__hold = <path>`: the next GET of that path reaches the daemon and its answer stays in the page until `__release()`. `__answered` counts the
# answers the page got of each path, so a check can wait for a later read.
HOLD = """(() => {
  const real = window.fetch;
  window.__answered = {};
  window.fetch = async (url, init) => {
    const path = new URL(url, location.href).pathname, get = (init?.method ?? 'GET') === 'GET';
    const hold = get && window.__hold === path;
    if (hold) window.__hold = null;
    const answer = await real(url, init);
    if (hold) await new Promise((go) => { window.__release = go; });
    if (get) window.__answered[path] = (window.__answered[path] ?? 0) + 1;
    return answer;
  };
})()"""
SESSIONS = {"s1": {"title": "Order", "updatedAt": "2026-11-28T09:00:00Z"}}
STATE, S1 = "/api/state", "/api/sessions/s1"
CARD = {"requestId": "r1", "sessionId": "s1", "tool": "shell", "kind": "tool", "input": {"command": "true"}, "summary": "run true", "reason": "a test", "risk": "medium",
        "privileged": False, "canRemember": False, "ruleKey": ""}
CARDS = "document.querySelectorAll('.approval-card').length"
WORK = "(document.querySelector('.work-capsule')?.getAttribute('aria-label') ?? '')"
TEXTS = "[...document.querySelectorAll('.bubble.user, .bubble.assistant')].map(b => b.textContent.trim())"
ALERT = {"type": "alertRaised", "alert": {}}
FINISHED = {"type": "turnFinished", "sessionId": "s1", "turnId": "t1", "status": "completed", "usage": {"inputTokens": 0, "outputTokens": 0}}
STARTED = {"type": "turnStarted", "sessionId": "s1", "turnId": "t2", "input": "x"}
TASK = "# Where it is\nGoal: g\n## Done\n1. a: ok\n2. b: ok\n"


def user(text):
    return {"role": "user", "content": text}


def answer_route(method, path, body):
    """The owner's answer to the card r1, as the daemon takes it."""
    if method == "POST" and path == "/api/approvals/r1":
        lib.APPROVALS[:] = []
        return 200, {}
    return None


async def order_checks(env, results, theme, label):
    page, t = env.page, f"{label} {theme} order"
    lib.ROUTES.append(answer_route)

    async def start(**kw):
        await env.open(theme, **{"sessions": SESSIONS, "messages": {"s1": [user("one")]}, **kw})
        await page.until(f"{TEXTS}.length >= 1", "the conversation")
        await page.js(HOLD)

    async def emit(ev):
        await page.js(f"window.__emit({json.dumps(ev)})")

    async def hold(path, cause):
        """`cause` makes the page read `path`; the daemon has answered and the answer is still on its way."""
        await page.js(f"window.__release = null; window.__hold = {json.dumps(path)}")
        await emit(cause)
        await page.until("!!window.__release", f"the held answer of {path}")

    async def later(path, cause):
        """A later read of `path` is answered and applied."""
        before = await page.js(f"window.__answered[{json.dumps(path)}] ?? 0")
        await emit(cause)
        await page.until(f"(window.__answered[{json.dumps(path)}] ?? 0) > {before}", f"a later answer of {path}")
        await asyncio.sleep(0.2)

    async def late():
        """The held answer arrives; the time is for what must not happen."""
        await page.js("window.__release()")
        await asyncio.sleep(0.4)

    # ---- GET /api/state
    await start(approvals=[dict(CARD)])
    await page.until(f"{CARDS} === 1", "the card")
    await hold(STATE, ALERT)
    lib.APPROVALS[:] = []
    await later(STATE, {"type": "approvalResolved", "requestId": "r1", "decision": "deny"})
    await late()
    results[f"{t}: a state read from before approvalResolved does not bring the answered card back"] = await page.js(CARDS) == 0

    await start(approvals=[dict(CARD)])
    await page.until(f"{CARDS} === 1", "the card")
    await hold(STATE, ALERT)
    await page.js("[...document.querySelectorAll('.approval-card button')].find(b => b.textContent.trim().startsWith('Deny')).click()")
    await page.until(f"{CARDS} === 0", "the card answered")
    await late()
    results[f"{t}: a state read from before the owner's answer does not bring the card back"] = await page.js(CARDS) == 0

    await start()
    await hold(STATE, ALERT)
    lib.APPROVALS[:] = [dict(CARD)]
    await later(STATE, {"type": "approvalRequested", **CARD})
    await page.until(f"{CARDS} === 1", "the waiting card")
    await late()
    results[f"{t}: a state read from before approvalRequested does not remove the waiting card"] = await page.js(CARDS) == 1

    await start(alerts=0)
    await emit({"type": "taskUpdated", "sessionId": "s1", "text": TASK})
    lib.CFG["alerts"] = 7
    await hold(STATE, ALERT)
    await emit(STARTED)
    await page.until(f"{WORK}.includes('2 steps done')", "the running turn")
    full = dict(json.loads(lib.daemon("GET", "/api/state")[1])["settings"], permissionMode="full")
    await emit({"type": "settingsChanged", "settings": full})
    await page.until("!!document.querySelector('.perm-full')", "the new mode")
    await late()
    results[f"{t}: a state read from before turnStarted does not end the turn on the page"] = "2 steps done" in await page.js(WORK)
    results[f"{t}: a state read from before settingsChanged does not bring the old settings back"] = await page.js("!!document.querySelector('.perm-full')")
    results[f"{t}: what only that answer carried is applied (the open alerts)"] = await page.js("/\\b7\\b/.test(document.querySelector('#sidebar').innerText)")

    # ---- GET /api/sessions/:id
    await start()
    await hold(S1, FINISHED)
    await emit({"type": "messageAppended", "sessionId": "s1", "message": user("two")})
    await page.until(f"{TEXTS}.length === 2", "the new message")
    await emit({"type": "todoUpdated", "sessionId": "s1", "items": [{"content": "a", "status": "pending", "priority": "medium"}]})
    await emit({"type": "planUpdated", "sessionId": "s1", "active": True})
    await late()
    results[f"{t}: a history read from before messageAppended does not remove the message"] = await page.js(TEXTS) == ["one", "two"]
    work = await page.js(WORK)
    results[f"{t}: nor the newer todo list and plan flag"] = "1 of 1 to do" in work and "planning" in work

    await start()
    await hold(S1, FINISHED)
    await emit({"type": "messageAppended", "sessionId": "s1", "message": user("one")})
    await late()
    results[f"{t}: a message with the words of the one before it stays too"] = await page.js(TEXTS) == ["one", "one"]

    await start()
    lib.MESSAGES["s1"] = [user("one"), user("two"), user("three")]
    await hold(S1, FINISHED)
    await emit({"type": "messageAppended", "sessionId": "s1", "message": user("two")})
    await late()
    results[f"{t}: a message that the answer has already is shown once"] = await page.js(TEXTS) == ["one", "two", "three"]

    await start()
    await hold(S1, FINISHED)
    lib.MESSAGES["s1"] = [user("one"), user("two")]
    await later(S1, FINISHED)
    await late()
    results[f"{t}: of two history reads the later one stays when the first answer comes last"] = await page.js(TEXTS) == ["one", "two"]

    # ---- GET /api/sessions/:id/task and /subagents
    await start()
    await hold(f"{S1}/task", FINISHED)
    await emit(STARTED)
    await emit({"type": "taskUpdated", "sessionId": "s1", "text": TASK})
    await page.until(f"{WORK}.includes('2 steps done')", "the task text")
    await late()
    results[f"{t}: a task text read from before taskUpdated does not replace it"] = "2 steps done" in await page.js(WORK)

    await start()
    await hold(f"{S1}/subagents", FINISHED)
    child = {"id": "c1", "title": "Disk usage", "profile": "explore", "startedAt": "2026-11-28T09:00:00Z"}
    await emit({"type": "subagentUpdated", "sessionId": "s1", "child": child, "status": "running"})
    await page.until(f"{WORK}.includes('1 agent')", "the subagent")
    await late()
    results[f"{t}: a read of the subagents from before subagentUpdated does not remove the new one"] = "1 agent" in await page.js(WORK)
    lib.ROUTES.remove(answer_route)
