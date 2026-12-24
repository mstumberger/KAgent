"""The heard-last scenario of the live voice suite (voice.md section 12): a card is answered only after the turn that says it (moved from scripts/test-live.py)."""
import asyncio

from live_lib import state, api, wait_state
from live_page import live_session, propose, cards, spoken_cards, proposal_state


async def heard_last_scenario(files):
    """voice.md section 12 (heard last, 2026-12-16): a card of another origin is answered only by an utterance begun after the turn that
    says it, and only while it is the question said last."""
    res = {}
    state["cmds"] = asyncio.Queue()
    session = api("POST", "/api/sessions", {"title": "heard last test"})["id"]
    # A token of its own: the announce scenario used most of the first token's 60 requests a minute (agent-integration.md).
    state["agent_token"] = api("POST", "/api/agent-tokens", {"name": "claude-code-heard", "allow": {"propose": ["files", "change", "services"]}})["token"]
    state["setups"].clear(); state["recv"].clear()
    api("PUT", "/api/settings", {"voice": {"brain": "live", "announceCards": True}, "watchers": {"quietHours": "none"}})
    said_of = lambda name: [t for t in spoken_cards() if name in t]

    async def drive(ws, got):
        say = state["cmds"].put_nowait
        # 1. A "yes" before the card's audio (his words, or a late transcript of words begun before it) answers nothing; the card is said
        #    again, and an ordinary quick yes after it approves it at the first try.
        say(("set", ("say_back", False)))
        a = propose(files, "heard-a.txt")
        await wait_state(lambda: said_of("heard-a.txt"), "the first card's frame", 15)
        say(("hear", "yes"))
        say(("set", ("say_back", True)))
        await asyncio.sleep(1.0)
        res["heard last: a yes before the card's audio answers nothing"] = a in cards()
        await wait_state(lambda: len(said_of("heard-a.txt")) >= 2, "the card said again", 15)
        await asyncio.sleep(0.3)
        say(("hear", "yes"))
        await wait_state(lambda: a not in cards(), "the quick yes after its audio", 5)
        res["heard last: the card is said again, and a quick yes after its audio approves it at the first try"] = proposal_state(a) == "approved"
        # 2. A yes to a newer question of the model is no answer to the card said before it; the card is said again.
        b = propose(files, "heard-b.txt")
        await wait_state(lambda: said_of("heard-b.txt"), "the second card said", 15)
        await asyncio.sleep(0.3)
        say(("speak", "Do you want me to play some music?"))
        await asyncio.sleep(0.3)
        say(("hear", "yes"))
        await asyncio.sleep(1.0)
        res["heard last: a yes to a newer question does not approve the card said before it"] = b in cards()
        await wait_state(lambda: len(said_of("heard-b.txt")) >= 2, "the card said again after the newer question", 15)
        await asyncio.sleep(0.3)
        say(("hear", "no"))
        await wait_state(lambda: b not in cards(), "the card denied once said again", 5)
        # 3. Words of two utterances never add up: "what should I do" ... "it is raining" is no "do it".
        c = propose(files, "heard-c.txt")
        await wait_state(lambda: said_of("heard-c.txt"), "the third card said", 15)
        await asyncio.sleep(0.3)
        say(("hear", " what should I do"))  # Gemini's transcript chunks begin with a space
        say(("done", ""))
        say(("hear", " it is raining"))
        await asyncio.sleep(1.0)
        res["heard last: words of two utterances do not add up to an answer"] = c in cards()
        say(("done", ""))
        say(("hear", " no"))
        await wait_state(lambda: c not in cards(), "the third card denied", 5)
        # 4. A late transcript that comes while the turn that says the card is still going on is no answer; after that turn, yes is.
        say(("set", ("say_back", False)))
        d = propose(files, "heard-d.txt")
        await wait_state(lambda: said_of("heard-d.txt"), "the fourth card's frame", 15)
        say(("audio", ""))
        say(("hear", "yes"))
        say(("done", ""))
        say(("set", ("say_back", True)))
        await asyncio.sleep(1.0)
        res["heard last: a transcript that comes while the card is being said answers nothing"] = d in cards()
        say(("hear", "yes"))
        await wait_state(lambda: d not in cards(), "the yes after the turn", 5)
        res["heard last: after the card's turn a quick yes approves it at the first try"] = proposal_state(d) == "approved" and len(said_of("heard-d.txt")) == 1
        # 5. He cuts into the card while it is being said: he did not hear it, so his "yes" over it approves nothing; it is said again.
        say(("set", ("say_back", False)))
        e = propose(files, "heard-e.txt")
        await wait_state(lambda: said_of("heard-e.txt"), "the fifth card's frame", 15)
        say(("audio", ""))
        say(("interrupted", ""))
        say(("hear", "yes"))
        say(("set", ("say_back", True)))
        await asyncio.sleep(1.0)
        res["heard last: a yes over the card he cut off approves nothing"] = e in cards()
        await wait_state(lambda: len(said_of("heard-e.txt")) >= 2, "the card cut off said again", 15)
        await asyncio.sleep(0.4)
        say(("hear", "yes"))
        await wait_state(lambda: e not in cards(), "the yes after the card said again", 5)
        res["heard last: the card cut off is said again and a yes after it approves it"] = proposal_state(e) == "approved"
        # 6. A yes right after the turn's end, before the page reported that its playback ended, may be a late transcript: no answer.
        state["page_reports"] = False
        f = propose(files, "heard-f.txt")
        await wait_state(lambda: said_of("heard-f.txt"), "the sixth card said", 15)
        await asyncio.sleep(0.15)  # its turn (audio, turnComplete) is through; his yes comes 0.15 s after
        say(("hear", "yes"))
        await asyncio.sleep(1.0)
        res["heard last: a yes within a second of the turn's end with no end of playback reported answers nothing"] = f in cards()
        state["page_reports"] = True
        await wait_state(lambda: len(said_of("heard-f.txt")) >= 2, "the sixth card said again", 15)
        await asyncio.sleep(0.4)
        say(("hear", "yes"))
        await wait_state(lambda: f not in cards(), "the yes after the end of playback", 5)
        res["heard last: after the reported end of playback a quick yes approves it"] = proposal_state(f) == "approved"
        say(("end", ""))

    await live_session(session, "announce", drive)
    return res
