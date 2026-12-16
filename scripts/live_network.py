"""The network by voice in scripts/test-live.py (network-guard.md section 13): N5 reading.

The fake Gemini relays what the browser side tells it (hear, speak, call, done), like live_return.make_script. The daemon has no
router: a read answers that the router is not reachable, and a confirmed block runs and is refused at the router step (no pinned
HTTPS router, S-19). What is checked is the voice's part: what is asked, what only a click answers, and that a confirmed call ran once.
"""
import asyncio
import json


def make_script(h):
    async def script(ws, conn, got):
        async def reader():
            async for raw in ws:
                got.append(h.received(json.loads(raw)))

        rt = asyncio.create_task(reader())
        try:
            while True:
                kind, arg = await h.state["cmds"].get()
                if kind == "end":
                    break
                if kind == "call":
                    await h.call(ws, *arg)
                elif kind == "done":
                    await h.send(ws, {"serverContent": {"turnComplete": True}})
                else:
                    await {"hear": h.hear, "speak": h.speak}[kind](ws, arg)
        finally:
            rt.cancel()
            await asyncio.gather(rt, return_exceptions=True)
    return script


def says(h):
    return [t[6:] for t in h.client_content(h.state["recv"]) if t.startswith("[SAY] ")]


async def scenario(h):
    res = {}
    h.state["cmds"] = asyncio.Queue()
    put = h.state["cmds"].put_nowait
    api = h.api
    pending = lambda: api("GET", "/api/state")["pendingApprovals"]
    answer = lambda cid: h.state["tool_responses"].get(cid)

    async def got(cid, what):
        await h.wait_state(lambda: cid in h.state["tool_responses"], what, 15)
        return h.state["tool_responses"][cid]

    async def card(pred, what):
        await h.wait_state(lambda: any(pred(c) for c in pending()), what, 15)
        return next(c for c in pending() if pred(c))

    # The owner turns the group on for chat too (a voice group that is off for chat gives none); voice.toolGroups keeps its default.
    groups = api("GET", "/api/state")["settings"]["toolGroups"]
    api("PUT", "/api/settings", {"toolGroups": groups + ["network", "router"], "voice": {"brain": "live"}, "permissionMode": "full",
                                 "netguard": {"blocking": {"enabled": True}}})
    session = api("POST", "/api/sessions", {"title": "network by voice"})["id"]
    h.state["setups"].clear(); h.state["recv"].clear(); h.state["tool_responses"].clear()

    async def read(ws, browser):
        # N5: "what is on my network" runs network_now at once, no question, no card.
        put(("hear", "what is on my network"))
        put(("call", ("r1", "network_now", {})))
        r1 = await got("r1", "the answer of network_now")
        res["network: what is on my network runs network_now with no question and no card"] = (
            r1.get("status") not in ("needs_confirmation", "denied") and not pending())
        put(("speak", "Nothing is reachable."))
        put(("end", None))

    await h.live_session(session, "network", read)
    names = h.declared(h.state["setups"][0]["setup"])
    res["network: the tools of the group are declared by default, the router group's only when chosen"] = all(
        n in names for n in ("network_now", "network_threats", "network_device", "network_blocks", "network_quarantine")) and "router_block_ip" not in names
    api("PUT", "/api/settings", {"toolGroups": groups, "permissionMode": "ask", "netguard": {"blocking": {"enabled": False}}})
    return res
