"""Models and providers (the chat side): the chooser, routes, usage, pictures a model makes, a llama.cpp server on this machine."""
import json

from whats_new_live.chat import chat_page
from whats_new_live.harness import CHAT_MODEL, Failed, check


async def model_chooser(s):
    sid = await chat_page(s, "chooser")
    await s.click("Model and effort", "button")
    await s.sees("fake-second", "free", "local", "vision", "tools")
    await s.fill('input[type=search][placeholder^="Search models"]', "third")
    await s.page.until("document.querySelectorAll('.mc-model').length === 1", "the search narrows the list to one model")
    await s.click("fake-third", ".mc-model")
    await s.wait(lambda: s.api("GET", f"/api/sessions/{sid}")["meta"]["model"] == "custom::fake-third", "the conversation to keep the model")
    s.model.say("which one", "Third.")
    await s.send("which one")
    await s.sees("third.", seconds=20)
    check(s.model.requests[-1]["model"] == "fake-third", "the request went to the picked model")
    return "search narrows to one model across providers, the pick is kept by the conversation and answers it"


async def routes(s):
    await s.settings("models")
    await s.fill('input[placeholder="name, for example main"]', "walkroute")
    await s.click("First model", "button")
    await s.click("fake-second", ".mc-model")
    await s.click("Create route", "button")
    await s.wait(lambda: s.api("GET", "/api/routes").get("routes"), "the route to be made")
    await s.sees("walkroute")
    await s.click("Add a model to walkroute", "button")
    await s.click("fake-third", ".mc-model")
    await s.wait(lambda: len(s.api("GET", "/api/routes")["routes"][0]["entries"]) == 2, "the second entry")
    await s.click("Move entry 2 up", "button")
    await s.wait(lambda: s.api("GET", "/api/routes")["routes"][0]["entries"][0]["model"] == "custom::fake-third", "the order to change")
    s.model.out_of_quota = {"fake-third"}
    s.model.say("over the route", "The next model of the route answers.")
    sid = await chat_page(s, "routes")
    await s.click("Model and effort", "button")
    await s.fill('input[type=search][placeholder^="Search models"]', "walkroute")
    await s.click("walkroute", ".mc-model")
    await s.wait(lambda: str(s.api("GET", f"/api/sessions/{sid}")["meta"]["model"]).startswith("route::"), "the route to be the conversation's model")
    try:
        await s.send("over the route")
        await s.sees("the next model of the route answers", seconds=40)
        used = [r["model"] for r in s.model.requests if "over the route" in json.dumps(r)]
        check(used[0] == "fake-third" and used[-1] == "fake-second", f"the first entry was tried, then the next: {used}")
    finally:
        s.model.out_of_quota = set()
    return "a route is made, ordered with Up, picked like a model, and goes on to the next when the first is out of quota"


async def usage_spend(s):
    sid = await chat_page(s, "usage")
    s.model.say("count me", "Counted.")
    await s.send("count me")
    await s.sees("counted.", seconds=20)
    await s.settings("usage")
    await s.sees("today", "7 days", "30 days")
    await s.click("Today", "button")
    await s.sees("fake-chat", seconds=20)
    await s.sees("requests", "tokens")
    await s.click("tokens", "button, [role=tab]")
    links = await s.page.js("[...document.querySelectorAll('a, button')].map(e => e.textContent.trim()).filter(t => /csv|json/i.test(t))")
    check(len(links) >= 2, f"CSV and JSON export: {links}")
    out = await s.page.js("""(async () => { const real = URL.createObjectURL; const seen = []; URL.createObjectURL = (b) => { seen.push(b); return real(b); };
      for (const e of [...document.querySelectorAll('a, button')].filter(e => /^(export )?(csv|json)$/i.test(e.textContent.trim()) || /csv|json/i.test(e.textContent))) { e.click(); await new Promise(r => setTimeout(r, 800)); }
      return await Promise.all(seen.map(b => b.text())); })()""")
    check(out and any("fake-chat" in t for t in out), f"the export holds the table: {[t[:100] for t in out]}")
    return "Settings -> Usage shows today's requests of the chat by model, switches to tokens and exports CSV and JSON"


async def media(s):
    # A picture model that is not on this machine, so it asks first: its address is reached through the fake model as the proxy.
    proxy = s.model.base[:-len("/v1")]
    await s.restart(HTTP_PROXY=proxy, http_proxy=proxy)
    pid = None
    try:
        pid = s.api("POST", "/api/providers", {"templateId": "custom", "name": "Cloud", "baseUrl": "http://images.invalid/v1", "apiKey": "fake-" + "key-111111"})["id"]
        s.api("POST", f"/api/providers/{pid}/fetch-models")
        s.api("PUT", f"/api/providers/{pid}", {"models": [{"id": "fake-third", "enabled": True, "capabilities": {"input": ["text"], "output": ["image"]}}]})
        await _media(s, pid)
    finally:
        s.api("PUT", "/api/settings", {"imageModel": ""})
        if pid:
            s.api("DELETE", f"/api/providers/{pid}")
        await s.restart(HTTP_PROXY=None, http_proxy=None)
    return "a price is typed for the picture model, the card names provider, model and estimate, two pictures come with Save and Save as recipe (speech and Telegram are not walked)"


async def _media(s, pid):
    await s.settings("models")
    await s.page.js("[...document.querySelectorAll('.pv-nav-main')].find(b => b.textContent.includes('Cloud')).click()")
    await s.page.until("document.querySelector('input[aria-label=\"Provider name\"]').value === 'Cloud'", "the Cloud provider's page")
    await s.click("Edit fake-third", "button")
    await s.fill('input[aria-label="Price amount"]', "0.04")
    await s.click("Save", "[role=dialog] button, .md-form button")
    await s.page.until("!document.querySelector('.md-form')", "the model saved")
    s.api("PUT", "/api/settings", {"imageModel": f"{pid}::fake-third"})
    s.model.tool("make a poster", "create_image", {"prompt": "a walk poster", "n": 2}, "Here are two posters.")
    await chat_page(s, "media")
    await s.send("make a poster, two versions")
    await s.sees("allow once", seconds=25)
    card = await s.page.js("(document.querySelector('.approval-card') || {}).textContent || ''")
    check("Cloud" in card and "fake-third" in card and "0.08" in card, f"the card names provider, model and the estimate of 2 pictures: {card[:400]}")
    await s.click("Allow once", "button")
    await s.page.until("document.querySelectorAll('.artifact-image img').length === 2", "two pictures", 30)
    await s.sees("save", "save as recipe", "here are two posters")
    check(s.model.images[-1]["n"] == 2, "the model was asked for two")


async def local_chat(s):
    # A provider the daemon has read nothing about yet: with the shared one the result depends on the walks before this one.
    made = s.api("POST", "/api/providers", {"templateId": "custom", "name": "Llama walk", "baseUrl": s.model.base, "apiKey": "fake-" + "key-111111"})
    pid = made.get("id") or made["provider"]["id"]
    s.api("POST", f"/api/providers/{pid}/fetch-models")
    s.api("PUT", f"/api/providers/{pid}", {"models": [{"id": "fake-chat", "enabled": True}]})
    s.api("PUT", "/api/settings", {"chatModel": f"{pid}::fake-chat"})
    try:
        return await read_window(s, f"{pid}::fake-chat")
    finally:
        s.api("PUT", "/api/settings", {"chatModel": CHAT_MODEL})


async def read_window(s, ref):
    sid = await chat_page(s, "local chat")
    s.model.say("think", "Thought about it.")
    await s.send("think it over")
    await s.sees("thought about it", seconds=20)
    s.model.say("think again", "Thought again.")
    await s.send("think again")
    await s.sees("thought again", seconds=20)
    await s.wait(lambda: s.api("GET", f"/api/sessions/{sid}/context")["window"] == 65536, "the window the server reports (65536)", 20)
    await s.click("context:", "button")
    await s.sees("65.5k")
    await s.shot("local-chat-window")
    await s.page.key("Escape", "Escape", 27)
    levels = lambda: next(m for m in s.api("GET", "/api/models")["chat"] if m["ref"] == ref)["config"]["reasoningLevels"]
    check(levels() == ["off", "low", "high", "xhigh"], f"the daemon offers the server's levels: {levels()}")
    await s.click("Model and effort", "button")
    # The chooser's row of this model: the one marked as chosen.
    row = "(document.querySelector('.mc-model') || {}).textContent || ''"
    try:
        await s.page.until(f"({row}).includes('4 levels') && ({row}).includes('65.5k')", "the chooser's row of the local model", 8)
    except Exception:
        await s.shot("local-chat-stale-levels")
        await s.open(f"/chat/{sid}")
        await s.click("Model and effort", "button")
        await s.page.until(f"({row}).includes('4 levels') && ({row}).includes('65.5k')", "the chooser's row after a reload", 8)
        raise Failed("product bug: the open window keeps the chooser's old 2 levels and 32.8k after the server's window and levels (off, low, high, xhigh) were read; only a reload shows 4 levels and 65.5k")
    return "the window the server reports (65.5k) is in the context view and its reasoning levels low, high, xhigh in the chooser"


async def local_chat_start(s):
    await s.restart()
    sid = await chat_page(s, "local start")
    s.model.say("first turn", "First turn answered.")
    await s.send("first turn")
    await s.sees("first turn answered", seconds=20)
    ctx = s.api("GET", f"/api/sessions/{sid}/context")
    check(ctx["window"] == 65536, f"the first turn is sized by the server's window: {ctx['window']}")
    times = json.dumps(s.model.requests[-1]["messages"]).count("Local time now")
    check(times == 1, f"the time is told once per turn: {times}")
    await s.click("context:", "button")
    await s.sees("65.5k")
    return "after a restart the window of the first turn is the server's own and the time is told once"


WALKS = {"model-chooser": model_chooser, "routes": routes, "usage-spend": usage_spend, "media": media, "local-chat": local_chat, "local-chat-start": local_chat_start}
