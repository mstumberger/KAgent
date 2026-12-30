"""What a conversation leaves out, by voice, in scripts/test-live.py (context.md section 10).

Two sessions through the real tool path of the live model. The first is open while things are left out of its conversation, so its tools
stay declared and only the check of the call holds: nothing is asked out loud, no card goes up, no frame of the screen is sent. The
second connects after it: what is left out is not declared at all.
"""
import asyncio

import live_network

LEFT_OUT = "This tool is left out of this conversation by the owner. Do not call it again: use another tool or tell the owner."
OFF = {"tools": ["screen", "router_block_ip", "tasks"]}


async def scenario(h):
    """Runs right after live_network.scenario, and puts the settings back as that one left them."""
    res = {}
    h.state["cmds"] = asyncio.Queue()
    put = h.state["cmds"].put_nowait
    api = h.api
    session = api("POST", "/api/sessions", {"title": "left out by voice"})["id"]
    before = api("GET", "/api/state")["settings"]
    voice = ["desktop", "tasks", "system", "network"]
    api("PUT", "/api/settings", {"toolGroups": before["toolGroups"] + ["network", "router"], "permissionMode": "full",
                                 "netguard": {"blocking": {"enabled": True}}, "voice": {"brain": "live", "toolGroups": voice + ["router"]}})
    h.state["setups"].clear(); h.state["recv"].clear(); h.state["tool_responses"].clear()

    async def answered(cid):
        await h.wait_state(lambda: cid in h.state["tool_responses"], f"the answer of {cid}", 15)
        return h.state["tool_responses"][cid]

    async def drive(ws, browser):
        await h.wait_state(lambda: h.state["setups"], "the setup", 15)
        await asyncio.to_thread(api, "PUT", f"/api/sessions/{session}/context/off", OFF)
        for cid, words, name, args in (
            ("x1", "look at my screen", "screen", {}),
            ("x2", "block 203.0.113.9 for an hour", "router_block_ip", {"address": "203.0.113.9", "minutes": 60}),
            ("x3", "Ya es tarde.", "tasks", {"action": "delete", "id": "none"}),
        ):
            put(("hear", words))
            put(("call", (cid, name, args)))
            await answered(cid)
            put(("done", None))
        await asyncio.sleep(0.3)
        res["left out: a screen look, a guard change and a call after noise are refused with the owner's word"] = all(
            h.state["tool_responses"].get(cid) == {"status": "denied", "output": LEFT_OUT} for cid in ("x1", "x2", "x3"))
        res["left out: nothing is asked out loud, no card is up and no frame of the screen is sent"] = (
            not api("GET", "/api/state")["pendingApprovals"] and not live_network.says(h) and not any("say" in r for r in h.state["tool_responses"].values())
            and not any("video" in m.get("realtimeInput", {}) for m in h.state["recv"]))
        put(("end", None))

    await h.live_session(session, "network", drive)
    first = h.declared(h.state["setups"][0]["setup"])
    h.state["setups"].clear()

    async def quiet(ws, browser):
        await h.wait_state(lambda: h.state["setups"], "the second setup", 15)
        put(("end", None))

    await h.live_session(session, "network", quiet)
    second = h.declared(h.state["setups"][0]["setup"])
    res["left out: the next voice session of the conversation does not declare them, and declares the rest"] = (
        all(t in first and t not in second for t in OFF["tools"]) and set(first) - set(second) == set(OFF["tools"]))
    api("PUT", "/api/settings", {"toolGroups": before["toolGroups"], "permissionMode": before["permissionMode"],
                                 "netguard": {"blocking": {"enabled": False}}, "voice": {"toolGroups": voice}})
    return res
