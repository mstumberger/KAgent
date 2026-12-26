"""The restart and the outcomes of the pipeline voice suite (sections 13 and 14, moved from scripts/test-pipeline.py): the daemon is stopped and started again, then the owner's outcomes are told."""
import asyncio, json, os, subprocess, urllib.error, urllib.request

import socket_ticket_lib

from pipeline_lib import ROOT, DAEMON_PORT, S, HEARD_IT, until, open_session, settle_state, chat_texts, write_outcomes


async def restart_and_outcomes(h):
    daemon, page, home, env, log, session, checks = h.daemon, h.page, h.home, h.env, h.log, h.session, h.checks
    # 13. After a daemon restart the page connects again by itself: the token on disk is the same, a new ticket opens both sockets.
    daemon.terminate()
    daemon.wait(timeout=10)
    # Four outcomes wait while the daemon is stopped (factory.md section 6; written from the spec, not recorded): two made while no
    # voice session was open (the away block, which asks nothing), two made while one was (told one by one).
    write_outcomes(f"{home}/data/outcomes.json")
    daemon = subprocess.Popen([os.path.join(ROOT, "target/debug/kagentd"), "serve"], env=env, stdout=subprocess.DEVNULL, stderr=log)
    h.daemon = daemon
    for _ in range(100):
        try:
            urllib.request.urlopen(S["base"] + "/api/health", timeout=2)
            break
        except urllib.error.HTTPError:
            break
        except OSError:
            await asyncio.sleep(0.2)
    got = await socket_ticket_lib.status_of(socket_ticket_lib.socket_url(S["base"], DAEMON_PORT, S["token"], "events"), f"http://127.0.0.1:{DAEMON_PORT}")
    checks["after a daemon restart a new ticket opens the events socket"] = got[0] == "open" and json.loads(got[1]).get("type") == "hello"
    settle_state()
    page = await open_session(session)
    h.page = page
    await until(lambda: any(g.get("status") == "live" for g in page.got), "the live status after the restart")
    checks["after a daemon restart a new ticket opens voice"] = True

    # 14. The outcomes are told in pipeline voice: the away block first, KA-902's speech fails and it is given up with its toast, KA-903
    # follows at the next pause; "later" about it is answered by the subject, never by the Brain.
    await until(lambda: any(t.startswith("While you were away:") for t in S["tts"]), "the away block spoken", 15)
    await until(lambda: any("KA-903" in t for t in S["tts"]), "the outcome after the one given up", 25)
    away = [t for t in S["tts"] if t.startswith("While you were away:")]
    checks["outcomes: while you were away is said first, once, from the recorded sentence"] = (
        away == ['While you were away: The build of KA-900 "the tray" is parked in run r0: a usage limit was reached. The build of KA-901 "the parser" ended in run r1: 2 of 2 tasks done.'] and S["tts"].index(away[0]) < S["tts"].index(next(t for t in S["tts"] if "KA-902" in t)))
    kept = {o["key"]: o for o in json.load(open(f"{home}/data/outcomes.json"))}
    checks["outcomes: the one whose speech failed is given up with its toast, and the next follows"] = (
        kept["KA-902"]["told"] and kept["KA-902"]["toasted"] and kept["KA-901"]["told"] and kept["KA-900"]["told"]
        and 'The plan run of KA-903 "the cache" failed. Plan again on the ticket when you want.' in S["tts"])
    await until(lambda: {o["key"]: o for o in json.load(open(f"{home}/data/outcomes.json"))}["KA-903"]["told"], "KA-903 told on its audio", 10)
    await asyncio.sleep(HEARD_IT)
    await page.say("later")
    await until(lambda: "KA-903 waits on its ticket." in S["tts"], "the subject's answer to later", 10)
    checks["outcomes: each is told once, and later about the one told is the subject's, not the Brain's"] = (
        "later" not in chat_texts() and sum(1 for t in S["tts"] if "KA-903" in t and "failed" in t) == 1 and len(away) == 1)
    # KA-904 is cut off by his go before its audio: never heard, so the go is no answer to it (voice.md section 15.7), and it is
    # given up with its toast.
    S["tts_delay"] = 2.0
    await until(lambda: any("KA-904" in t for t in S["tts"]), "KA-904's speech asked for", 15)
    await page.say("go")
    await until(lambda: "go" in chat_texts(), "the go taken as words for the Brain", 10)
    S["tts_delay"] = 0.0
    await until(lambda: {o["key"]: o for o in json.load(open(f"{home}/data/outcomes.json"))}["KA-904"]["toasted"], "KA-904 given up with its toast", 20)
    checks["outcomes: one cut off before it was heard takes not his go, and gets its toast"] = sum(1 for t in S["tts"] if "KA-904" in t) == 1
    await page.close()
