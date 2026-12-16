"""The network by voice in scripts/test-live.py (network-guard.md section 13): N5 reading, N7 acting.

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
        n in names for n in ("network_now", "network_threats", "network_device", "network_blocks", "network_quarantine", "guard_pause")) and "router_block_ip" not in names
    # Blocking an address is a tool of the group `router`: the owner chooses it for voice too.
    api("PUT", "/api/settings", {"voice": {"toolGroups": ["desktop", "tasks", "system", "network", "router"]}})
    h.state["recv"].clear()
    block = {"address": "203.0.113.9", "minutes": 60}
    question = "I want to do this: block 203.0.113.9 at the router for 1 hour. Say confirm to go ahead, or no."

    async def drive(ws, browser):
        # N7, full: KAgent's sentence, the card first.
        put(("hear", "block 203.0.113.9 for an hour"))
        put(("call", ("g1", "router_block_ip", block)))
        g1 = await got("g1", "the question of the block")
        c1 = await card(lambda c: c["tool"] == "router_block_ip", "the card of the block")
        res["network: in full a block is asked with KAgent's sentence, its card up first"] = (
            g1.get("status") == "needs_confirmation" and g1.get("say") == question
            and c1["summary"] == "block 203.0.113.9 at the router for 1 hour" and c1["rootAction"] and c1["voiceOk"])
        put(("speak", question))
        # A bare yes runs nothing; the next call is asked again, saying why.
        put(("hear", "yes"))
        put(("call", ("g2", "router_block_ip", block)))
        g2 = await got("g2", "the answer after a bare yes")
        put(("speak", "Say confirm."))
        put(("call", ("g3", "router_block_ip", block)))
        g3 = await got("g3", "the question after the void")
        res["network: a bare yes does not run it, and the question is asked again"] = (
            g2.get("status") == "needs_confirmation" and g3.get("status") == "needs_confirmation"
            and g3.get("say", "").startswith("A yes does not count for this one: only the word confirm does."))
        await card(lambda c: c["tool"] == "router_block_ip" and c["requestId"] != c1["requestId"], "the fresh card")
        put(("speak", question))
        # A spoken card answer never comes from the transcript: "confirm" alone leaves the card waiting until the repeated call.
        put(("hear", "confirm"))
        await asyncio.sleep(0.6)
        waiting_after_confirm = any(c["tool"] == "router_block_ip" for c in pending())
        put(("call", ("g4", "router_block_ip", block)))
        g4 = await got("g4", "the result of the confirmed block")
        put(("done", None))
        await asyncio.sleep(0.3)
        ran = [m for m in h.messages(session) if m[0] == "tool" and m[3] == "router_block_ip"]
        res["network: confirm then the repeated call runs it exactly once"] = (
            waiting_after_confirm and g4.get("status") not in ("needs_confirmation", "denied", "duplicate")
            and len(ran) == 1 and not any(c["tool"] == "router_block_ip" for c in pending()))
        # A second target asks again; words between the question and the repeated call void it.
        other = {"address": "203.0.113.10", "minutes": 60}
        put(("hear", "and block 203.0.113.10 too"))
        put(("call", ("g5", "router_block_ip", other)))
        g5 = await got("g5", "the question of the second target")
        put(("speak", "Say confirm."))
        put(("hear", "what is the weather tomorrow"))
        put(("done", None))
        put(("hear", "confirm"))
        put(("call", ("g6", "router_block_ip", other)))
        g6 = await got("g6", "the answer after other words")
        res["network: a second target asks again, and other words between void the question"] = (
            g5.get("say", "").startswith("I want to do this: block 203.0.113.10 at the router for 1 hour.")
            and g6.get("status") == "needs_confirmation" and g6.get("say", "").startswith("Something else was said after my question")
            and len([m for m in h.messages(session) if m[0] == "tool" and m[3] == "router_block_ip"]) == 1)
        put(("done", None))
        for c in pending():
            api("POST", f"/api/approvals/{c['requestId']}", {"decision": "deny"})
        # An address the owner did not say (from an alert) and a /24: the card only, with the [SAY] frame; his confirm answers nothing.
        before = len(says(h))
        put(("hear", "block the address from that alert"))
        put(("call", ("g7", "router_block_ip", {"address": "198.51.100.7"})))
        c7 = await card(lambda c: c["tool"] == "router_block_ip", "the card of the alert's address")
        await h.wait_state(lambda: len(says(h)) > before, "the [SAY] frame of the card")
        put(("done", None))
        put(("hear", "confirm"))
        await asyncio.sleep(0.6)
        still = any(c["requestId"] == c7["requestId"] for c in pending())
        api("POST", f"/api/approvals/{c7['requestId']}", {"decision": "deny"})
        g7 = await got("g7", "the denied card")
        put(("done", None))
        put(("hear", "block 203.0.113.0/24"))
        put(("call", ("g8", "router_block_ip", {"address": "203.0.113.0/24"})))
        c8 = await card(lambda c: c["tool"] == "router_block_ip", "the card of the /24")
        api("POST", f"/api/approvals/{c8['requestId']}", {"decision": "deny"})
        g8 = await got("g8", "the denied /24")
        frame = "It is on the screen: click Allow to block it, or Deny. A spoken yes does not count for this one."
        res["network: an address from an alert and a /24 are card only with the [SAY] frame, and a spoken confirm answers nothing"] = (
            not c7["voiceOk"] and not c8["voiceOk"] and still and says(h).count(frame) == 2
            and g7.get("status") == "denied" and g8.get("status") == "denied")
        put(("done", None))
        # guard_pause: a plain yes.
        put(("hear", "pause the guard for an hour"))
        put(("call", ("p1", "guard_pause", {"minutes": 60})))
        p1 = await got("p1", "the question of the pause")
        put(("speak", "Say yes."))
        put(("hear", "yes"))
        put(("call", ("p2", "guard_pause", {"minutes": 60})))
        p2 = await got("p2", "the pause")
        res["network: guard_pause runs after a plain yes"] = (
            p1.get("say") == "I want to do this: pause the network guard's alerts for 1 hour. Say yes to go ahead, or no."
            and p2.get("status") == "ok" and api("GET", "/api/netguard")["pauseUntil"] > 0)
        put(("done", None))
        # Ask mode: the card appears and only a click answers it.
        api("PUT", "/api/settings", {"permissionMode": "ask"})
        put(("hear", "block 203.0.113.11 for an hour"))
        put(("call", ("a1", "router_block_ip", {"address": "203.0.113.11", "minutes": 60})))
        ca = await card(lambda c: c["tool"] == "router_block_ip", "the card in ask mode")
        put(("done", None))
        put(("hear", "confirm"))
        await asyncio.sleep(0.6)
        still = any(c["requestId"] == ca["requestId"] for c in pending())
        api("POST", f"/api/approvals/{ca['requestId']}", {"decision": "deny"})
        a1 = await got("a1", "the denied card in ask mode")
        res["network: in ask mode the card appears and a spoken confirm does nothing"] = (not ca["voiceOk"] and still and a1.get("status") == "denied")
        put(("end", None))

    await h.live_session(session, "network", drive)
    api("PUT", "/api/settings", {"toolGroups": groups, "permissionMode": "ask", "netguard": {"blocking": {"enabled": False}}, "voice": {"toolGroups": ["desktop", "tasks", "system", "network"]}})
    return res
