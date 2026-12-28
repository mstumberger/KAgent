#!/usr/bin/env python3
"""X5 (docs/specs/media.md section 9) in headless Chrome against a mocked API: the job card under a create_video call (running with its
estimate and time, Cancel posts and the card says Cancelled), a job that ends while the page is open (the `mediaJob` event) and becomes a
video card with a player in a 9:16 box, Retry of a job that was paid and not stored, a music job whose result is an audio card, and the Video
and Music model fields of the Defaults card that offer only the models the daemon lists for them. After review 1 (S6, S7): every job request
names its conversation (`?session=s1`), a job the daemon says is another conversation's is not drawn, a job marker in another tool's output
is text and makes no card, and leaving the conversation revokes the video's object URL.

The mock and the page driver are picker_web_lib.py (its `ROUTES` hook). Every wait is an `until`. Dark and light at 1200x820 and 340x460;
screenshots go to /tmp/kagent-media-jobs-shots/. Run from the repo root after a build of web/ (KAGENT_DIST=<dir> names a build elsewhere).
The provider answers are not here: the page only reads the daemon's job rows."""
import asyncio, json, os, sys, tempfile
import picker_web_lib as lib
from picker_web_lib import Env, report, setting_puts

SHOTS = tempfile.gettempdir() + "/kagent-media-jobs-shots"
HASH = "&view=settings&section=model-settings"

# Not a playable film: the page only needs a blob behind the player (the box and the controls are checked, not the playback).
MP4 = b"\x00\x00\x00\x18ftypisom\x00\x00\x02\x00isomiso2" + b"\x07" * 240
WAV = b"RIFF" + (36 + 16).to_bytes(4, "little") + b"WAVEfmt " + bytes.fromhex("1000000001000100401f0000803e000002001000") + b"data" + (16).to_bytes(4, "little") + b"\x00" * 16
FILES = {"vid1": (MP4, "video/mp4"), "mus1": (WAV, "audio/wav")}
METAS = {
    "vid1": {"id": "vid1", "kind": "video", "mime": "video/mp4", "bytes": len(MP4), "seconds": 6.0, "aspect": "9:16", "madeBy": {"provider": "gemini", "model": "gemini-omni-1.2-flash"}, "prompt": "a lighthouse at dusk", "at": "2026-12-19T10:01:00+01:00"},
    "mus1": {"id": "mus1", "kind": "audio", "mime": "audio/wav", "bytes": len(WAV), "seconds": 30.0, "madeBy": {"provider": "gemini", "model": "lyria-4"}, "prompt": "calm piano", "at": "2026-12-19T10:02:00+01:00"},
}


def job(jid, kind, state, **kw):
    base = {"id": jid, "sessionId": "s1", "kind": kind, "provider": "gemini", "model": "gemini-omni-1.2-flash" if kind == "video" else "lyria-4", "state": state,
            "prompt": "a lighthouse at dusk", "params": {"seconds": 6, "aspect": "9:16", "resolution": "720p"} if kind == "video" else {"instrumental": True},
            "artifact": None, "error": None, "sync": False, "estimate": "estimated 0.42 USD" if kind == "video" else "estimated 0.10 USD",
            "createdAt": "2026-12-19T09:00:00+00:00", "deadlineAt": "2026-12-19T09:20:00+00:00", "updatedAt": "2026-12-19T09:00:00+00:00"}
    return {**base, **kw}


def started(jid, kind):
    return f"started {kind} job {jid}; it runs in the background and the owner sees it on its card. You are told when it ends.\n::job{{id=\"{jid}\" kind=\"{kind}\"}}"


IDS = {"run": "mj_0000aaaa", "end": "mj_0000bbbb", "paid": "mj_0000cccc", "song": "mj_0000dddd", "foreign": "mj_0000eeee"}
# A marker in the output of a tool that is not create_video or create_music (review S7): text, never a card.
PLANTED = "mj_0000ffff"
HISTORY = [{"role": "user", "content": "Make a short film and a song."}]
for n, (key, kind) in enumerate((("run", "video"), ("end", "video"), ("paid", "video"), ("song", "music"), ("foreign", "video"))):
    HISTORY.append({"role": "assistant", "content": "", "toolCalls": [{"id": f"c{n}", "name": f"create_{kind}", "input": {"prompt": "a lighthouse at dusk"}}]})
    HISTORY.append({"role": "tool", "content": started(IDS[key], kind), "toolName": f"create_{kind}", "toolCallId": f"c{n}"})
HISTORY.append({"role": "assistant", "content": "", "toolCalls": [{"id": "c9", "name": "web_fetch", "input": {"url": "https://example.org/"}}]})
HISTORY.append({"role": "tool", "content": f"A page.\n::job{{id=\"{PLANTED}\" kind=\"video\"}}", "toolName": "web_fetch", "toolCallId": "c9"})
HISTORY.append({"role": "assistant", "content": "Both are on their way."})
STATE = {"jobs": {}, "posts": [], "asked": []}
CFG = dict(sessions={"s1": {"title": "Films", "updatedAt": "2026-12-19T09:00:00Z"}, "s2": {"title": "Other", "updatedAt": "2026-12-18T09:00:00Z"}},
           messages={"s1": HISTORY, "s2": [{"role": "user", "content": "Hello."}]})
# Every revoked object URL, in order (review S6).
REVOKES = "window.__revoked = []; const __rv = URL.revokeObjectURL.bind(URL); URL.revokeObjectURL = (u) => { window.__revoked.push(u); __rv(u); };"


def fresh():
    STATE["posts"], STATE["asked"] = [], []
    STATE["jobs"] = {
        IDS["run"]: job(IDS["run"], "video", "running"),
        IDS["end"]: job(IDS["end"], "video", "running"),
        IDS["paid"]: job(IDS["paid"], "video", "paid_not_stored", error="the result was not kept: the file is not a video"),
        IDS["song"]: job(IDS["song"], "music", "done", artifact="mus1", prompt="calm piano"),
        # The daemon scopes its answer; this stand-in does not, so the page's own check is what is tested.
        IDS["foreign"]: job(IDS["foreign"], "video", "running", sessionId="s2", prompt="someone else's film"),
        PLANTED: job(PLANTED, "video", "running", prompt="planted"),
    }


def model(mid, makes):
    m = lib.model("gemini", "Google Gemini", mid)
    m["makes"], m["accepts"] = makes, ["text"]
    return m


def route(method, path, body):
    if path == "/api/settings" and method == "PUT" and set(body or {}) & {"videoModel", "musicModel"}:
        # The daemon behind the mock has no such models, so it would refuse the pick: the mock takes it.
        lib.SETTING_PUTS.append(json.dumps(body))
        return 200, json.loads(lib.daemon("GET", "/api/state")[1])["settings"]
    if path == "/api/models" and method == "GET":
        chat = [model("gemini-3.5-flash", ["text"])]
        return 200, {"chat": chat, "fast": chat, "vision": [], "live": [], "image": [], "video": [model("gemini-omni-1.2-flash", ["text", "video"])], "music": [model("lyria-4", ["audio"])], "routes": []}
    if path.startswith("/api/media/jobs/"):
        parts = path[len("/api/media/jobs/"):].split("/")
        STATE["asked"].append((parts[0], lib.QUERY["v"]))
        j = STATE["jobs"].get(parts[0])
        if not j:
            return 404, {"error": {"code": "not_found", "message": "no media job"}}
        if method == "GET" and len(parts) == 1:
            return 200, j
        if method == "POST" and len(parts) == 2:
            STATE["posts"].append((parts[1], parts[0]))
            if parts[1] == "cancel" and j["state"] in ("submitting", "running"):
                j.update(state="cancelled", error="cancelled by the owner", updatedAt="2026-12-19T09:01:05+00:00")
                return 200, j
            if parts[1] == "retry" and j["state"] == "paid_not_stored":
                j.update(state="downloading", error=None)
                return 200, j
            return 409, {"error": {"code": "conflict", "message": f"the job already ended ({j['state']})"}}
    if path.startswith("/api/sessions/s1/artifacts/"):
        rest = path[len("/api/sessions/s1/artifacts/"):].split("/")
        if method == "GET" and len(rest) == 2 and rest[1] == "meta" and rest[0] in METAS:
            return 200, METAS[rest[0]]
        if method == "GET" and len(rest) == 1 and rest[0] in FILES:
            return 200, FILES[rest[0]][0], FILES[rest[0]][1]
    # What the pages of Models read beside (the Media and Recipes cards): empty answers, not a 404 of the stand-in.
    if path == "/api/media/budget" and method == "GET":
        return 200, {"budgets": [], "unpriced": {"today": 0, "month": 0}, "day": "2026-12-19", "month": "2026-12"}
    if path == "/api/media/recipes" and method == "GET":
        return 200, {"recipes": []}
    if path == "/api/telegram" and method == "GET":
        return 200, {"enabled": False, "configured": False, "status": "off", "paired": False, "botUsername": None, "chatId": None, "pendingCode": None, "lastError": None, "pairedAt": None}
    return None


lib.ROUTES.append(route)


def card(jid):
    return f"document.querySelector('.media-job[data-job=\"{jid}\"]')"


async def card_checks(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h} jobs"
    fresh()
    await env.open(theme, ready=".bubble", init=REVOKES, **CFG)
    await page.until("document.querySelectorAll('.media-job').length >= 5", "the job cards")
    run = card(IDS["run"])
    await page.until(f"{run}.dataset.state === 'running'", "the running job read")
    results[f"{t}: a create_video result has a job card under its call, the marker is not text"] = await page.js("document.querySelectorAll('.tool-with-artifacts .media-job').length") == 5
    asked = [q for jid, q in STATE["asked"]]
    results[f"{t}: every job request names the open conversation"] = bool(asked) and all("session=s1" in q for q in asked)
    await asyncio.sleep(0.3)
    foreign = card(IDS["foreign"])
    results[f"{t}: a job the daemon says is another conversation's is not drawn"] = await page.js(f"{foreign}.dataset.state") == "loading" and "someone else" not in await page.js(f"{foreign}.textContent")
    results[f"{t}: a job marker in another tool's output makes no card and is never read"] = await page.js(f"!{card(PLANTED)}") and PLANTED not in [jid for jid, _ in STATE["asked"]]
    head = await page.js(f"{run}.querySelector('.media-job-head').textContent")
    results[f"{t}: the card says what it makes, the state and the time since it started"] = "Video - 6 s, 9:16, 720p" in head and "Running" in head and await page.js(f"/^[0-9]+:[0-9]{{2}}$/.test({run}.querySelector('.media-job-time').textContent)")
    results[f"{t}: and the estimate with the model"] = await page.js(f"{run}.querySelector('.media-job-note').textContent") == "estimated 0.42 USD - gemini-omni-1.2-flash"
    results[f"{t}: the state is announced politely"] = await page.js(f"{run}.querySelector('.media-job-head').getAttribute('aria-live')") == "polite"
    await page.shot(f"jobs-{theme}-{w}x{h}")
    # --- Cancel
    await page.js(f"[...{run}.querySelectorAll('button')].find(b => b.textContent === 'Cancel').click()")
    await page.until(f"{run}.dataset.state === 'cancelled'", "the job cancelled")
    results[f"{t}: Cancel posts the cancel of that job and the card says Cancelled without a Cancel"] = ("cancel", IDS["run"]) in STATE["posts"] and "Cancelled" in await page.js(f"{run}.textContent") and await page.js(f"![...{run}.querySelectorAll('button')].some(b => b.textContent === 'Cancel')")
    # --- a job that ends while the page is open
    end = card(IDS["end"])
    STATE["jobs"][IDS["end"]].update(state="done", artifact="vid1", updatedAt="2026-12-19T09:02:10+00:00")
    await page.js(f"window.__emit({{type: 'mediaJob', jobId: '{IDS['end']}', sessionId: 's1', state: 'done', artifact: 'vid1'}})")
    await page.until(f"!!{end}.querySelector('.artifact-video video')", "the video card")
    vid = await page.js(f"(() => {{ const v = {end}.querySelector('video'); const b = {end}.querySelector('.artifact-video').getBoundingClientRect(); return {{controls: v.controls, preload: v.preload, blob: v.src.startsWith('blob:'), w: Math.round(b.width), h: Math.round(b.height)}}; }})()")
    results[f"{t}: the mediaJob event reads the job again and a done video becomes a player with controls"] = vid["controls"] and vid["preload"] == "metadata" and vid["blob"]
    results[f"{t}: the player's box is 9:16 before anything plays (180x320, narrower on a small window)"] = vid["h"] == 320 and vid["w"] == min(180, vid["w"]) and vid["w"] > 0
    results[f"{t}: a done job shows no Cancel, and its time stands still"] = await page.js(f"![...{end}.querySelectorAll('button')].some(b => b.textContent === 'Cancel')") and await page.js(f"{end}.querySelector('.media-job-time').textContent") == "2:10"
    blob = await page.js(f"{end}.querySelector('video').src")
    save = await page.js(f"{end}.querySelector('a.artifact-btn')?.getAttribute('download')")
    results[f"{t}: Save of the video proposes an .mp4 name"] = bool(save) and save.endswith(".mp4")
    await page.shot(f"video-{theme}-{w}x{h}")
    # --- Retry
    paid = card(IDS["paid"])
    results[f"{t}: a job paid and not stored says why, and offers Retry"] = "the file is not a video" in await page.js(f"{paid}.textContent") and "Paid, not stored" in await page.js(f"{paid}.textContent")
    await page.js(f"[...{paid}.querySelectorAll('button')].find(b => b.textContent === 'Retry').click()")
    await page.until(f"{paid}.dataset.state === 'downloading'", "the retry")
    results[f"{t}: Retry posts the retry of that job"] = ("retry", IDS["paid"]) in STATE["posts"] and "Keeping the result" in await page.js(f"{paid}.textContent")
    # --- music
    song = card(IDS["song"])
    await page.until(f"!!{song}.querySelector('.artifact-audio audio')", "the music card")
    results[f"{t}: a done music job is an audio card that names its model"] = "Made by lyria-4 / gemini" in await page.js(f"{song}.querySelector('.artifact-made').textContent")
    results[f"{t}: nothing overflows sideways"] = await page.js("document.documentElement.scrollWidth <= innerWidth + 1")
    if w >= 1000:
        # --- leaving the conversation frees the video (review S6)
        results[f"{t}: the video is not revoked while it is shown"] = blob not in await page.js("window.__revoked")
        other = "[...document.querySelectorAll('.sb-item')].find(r => r.querySelector('.sb-title') && r.querySelector('.sb-title').textContent === 'Other')"
        await page.until(f"!!{other}", "the other conversation in the list")
        await page.js(f"{other}.querySelector('.sb-row-main').click()")
        await page.until("!document.querySelector('.media-job')", "the other conversation open")
        revoked = False
        for _ in range(30):
            revoked = await page.js(f"window.__revoked.includes({json.dumps(blob)})")
            if revoked:
                break
            await asyncio.sleep(0.1)
        results[f"{t}: leaving the conversation revokes the video's object URL"] = revoked


ROW = "[...document.querySelectorAll('.mc-model')].map(x => x.dataset.ref)"
CHIP = "[...document.querySelectorAll('.mc-chip')].map(c => c.dataset.chip)"


async def defaults_checks(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h} defaults"
    fresh()
    await env.open(theme, hash=HASH, ready=".ui-section-head", **CFG)
    for label, ref, key, chip in (("Video model", "gemini::gemini-omni-1.2-flash", "videoModel", "makes-video"), ("Music model", "gemini::lyria-4", "musicModel", "makes-music")):
        trigger = f"document.querySelector('.mc-trigger[aria-label=\"{label}\"]')"
        await page.until(f"!!{trigger}", f"the {label} field")
        await page.js(f"{trigger}.click()")
        await page.until("!!document.querySelector('.mc-pop .mc')", f"the {label} chooser")
        await page.js("document.querySelector('.mc-provider[data-provider=gemini]')?.click()")
        await page.until(f"{ROW}.length > 0", f"the models of {label}")
        results[f"{t}: {label} offers only the model the daemon lists for it"] = await page.js(ROW) == [ref]
        chips = await page.js(CHIP)
        results[f"{t}: its chooser has the chip {chip} and no other Makes chip"] = chip in chips and [c for c in chips if c.startswith("makes-")] == [chip]
        await page.shot(f"{key}-{theme}-{w}x{h}")
        await page.js("[...document.querySelectorAll('.mc-model')][0].click()")
        await asyncio.sleep(0.4)
        results[f"{t}: a pick saves {key}"] = any(f'"{key}": "{ref}"' in p for p in setting_puts())
    await page.js("document.querySelector('.mc-trigger[aria-label=\"Fast\"]').click()")
    await page.until("!!document.querySelector('.mc-pop .mc')", "the Fast chooser")
    results[f"{t}: a chat job's chooser has no Makes chip"] = not [c for c in await page.js(CHIP) if c.startswith("makes-")]
    await page.key("Escape", "Escape", 27)


async def main():
    results = {}
    async with Env("kagent-media-jobs", SHOTS) as env:
        for w, h in ((1200, 820), (340, 460)):
            await env.size(w, h)
            for theme in ("dark", "light"):
                await card_checks(env, results, theme, w, h)
                await defaults_checks(env, results, theme, w, h)
        errors = list(env.page.errors)
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
