# gate-needs: websockets 14
"""The sockets of a test daemon open with a one-time ticket (docs/specs/token-guard.md section 4.2): what test-live.py and
test-pipeline.py share. `socket_url()` is what the page does (a ticket asked for with the bearer header, then the address with the
ticket); `door_checks()` proves the doors of a running test daemon: once, bound, foreign origins, the old page, and the token in no
address, log line, command line or environment of the daemon."""
import asyncio, json, urllib.error, urllib.request

import websockets


def ticket(base, token, socket, session=None):
    body = {"socket": socket}
    if session:
        body["session"] = session
    req = urllib.request.Request(base + "/api/socket-ticket", method="POST", data=json.dumps(body).encode(),
                                 headers={"Authorization": f"Bearer {token}", "Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=10) as r:
        return json.loads(r.read())["ticket"]


def socket_url(base, port, token, socket, session=None):
    """The address the page opens: `/ws?ticket=` or `/live?ticket=&session=`; the token is never in it."""
    t = ticket(base, token, socket, session)
    path = "ws" if socket == "events" else "live"
    url = f"ws://127.0.0.1:{port}/{path}?ticket={t}" + (f"&session={session}" if session and socket == "live" else "")
    assert token not in url
    return url


async def status_of(url, origin=None):
    """What an upgrade gets: ("open", first message, close code) or ("refused", HTTP status)."""
    headers = {"Origin": origin} if origin else None
    try:
        async with websockets.connect(url, additional_headers=headers, open_timeout=5) as ws:
            first = await asyncio.wait_for(ws.recv(), 5)
            try:
                await asyncio.wait_for(ws.recv(), 1)
            except websockets.ConnectionClosed as e:
                return ("open", first, e.rcvd.code if e.rcvd else None)
            except asyncio.TimeoutError:
                pass  # an open socket that stays open (the events stream)
            return ("open", first, None)
    except websockets.InvalidStatus as e:
        return ("refused", e.response.status_code)


async def door_checks(base, port, token, session):
    """The doors of the two sockets on a running test daemon (no secret is printed: only names of checks and booleans)."""
    c = {}
    own = f"http://127.0.0.1:{port}"
    url = socket_url(base, port, token, "events")
    got = await status_of(url, own)
    c["sockets: /ws opens with its ticket from the daemon's own page"] = got[0] == "open" and json.loads(got[1]).get("type") == "hello"
    c["sockets: a replayed ticket is refused (401)"] = await status_of(url) == ("refused", 401)
    t = ticket(base, token, "events")
    c["sockets: an events ticket does not open voice (401)"] = await status_of(f"ws://127.0.0.1:{port}/live?ticket={t}&session={session}") == ("refused", 401)
    live = ticket(base, token, "live", session)
    c["sockets: a voice ticket is bound to its session (401 for another)"] = await status_of(f"ws://127.0.0.1:{port}/live?ticket={live}&session=other") == ("refused", 401)
    guessed = "0" * 64
    c["sockets: a guessed ticket is refused (401)"] = await status_of(f"ws://127.0.0.1:{port}/ws?ticket={guessed}") == ("refused", 401)
    for path, sock in (("ws", "events"), ("live", "live")):
        t = ticket(base, token, sock, session if sock == "live" else None)
        q = f"ticket={t}" + (f"&session={session}" if sock == "live" else "")
        foreign = [await status_of(f"ws://127.0.0.1:{port}/{path}?{q}", o) for o in ("https://evil.example", "http://127.0.0.1:5173", "null")]
        c[f"sockets: /{path} refuses a foreign origin (403)"] = all(f == ("refused", 403) for f in foreign)
        c[f"sockets: /{path} without a ticket is refused (401)"] = await status_of(f"ws://127.0.0.1:{port}/{path}") == ("refused", 401)
        # The old page: told to reload, the socket closed with 4001. The value is a stand-in, not the token: the daemon never compares it.
        old = await status_of(f"ws://127.0.0.1:{port}/{path}?token=old-page-stand-in" + (f"&session={session}" if sock == "live" else ""), own)
        c[f"sockets: an old page on /{path} is told to reload and closed (4001)"] = old[0] == "open" and "Reload it" in old[1] and old[2] == 4001
    return c


def token_nowhere(token, pid, log_path):
    """The token is in no log line of the daemon, nor in its command line or environment."""
    c = {}
    log = open(log_path, errors="replace").read()
    c["the token is in no log line of the test daemon"] = token not in log
    for part in ("cmdline", "environ"):
        try:
            text = open(f"/proc/{pid}/{part}", "rb").read().decode(errors="replace")
        except OSError:
            text = ""
        c[f"the token is not in the test daemon's {part}"] = bool(text) and token not in text
    return c
