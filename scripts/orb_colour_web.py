"""The colours of the voice orb (brand.md section 5.1), a part of test-voice-daemon-web.py: the daemon's levels hub is the fake microphone
signal (`STATE["levels"]` = who is heard), and the colour is read from the pixels the orb draws."""
import json

# The median colour of the canvas's drawn pixels, the white of the glass and its waveform left out.
ORB_COLOUR = """(() => { const c = document.querySelector('canvas.orb'); if (!c) return null; const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data; const ch = [[], [], []];
  for (let i = 0; i < d.length; i += 4) if (d[i + 3] >= 40 && Math.min(d[i], d[i + 1], d[i + 2]) < 200) for (let k = 0; k < 3; k++) ch[k].push(d[i + k]);
  return ch[0].length ? ch.map((v) => v.sort((a, b) => a - b)[v.length >> 1]) : null; })()"""
CYAN, ICE, HEARD, AMBER, BAD = "#00e0ff", "#00824f", "#33a677", "#ffb547", "#ff6b7d"
KAGENT_ICE, KAGENT_HEARD = "#7cc4ff", "#4fd1a5"
# The widget's colours of the owner's voice, as the browser computes them: the si green, the KAgent skin's own values.
SI_WIDGET = {"the listening text": "rgb(51, 166, 119)", "the owner's name on a line": "rgb(51, 166, 119)", "the connecting dot": "rgb(51, 166, 119)"}
KAGENT_WIDGET = {"the listening text": "rgb(126, 226, 168)", "the owner's name on a line": "rgb(126, 226, 168)", "the connecting dot": "rgb(88, 166, 255)"}
TALK = "document.querySelector('button.big')"


def near(rgb, hex_colour, tol=14):
    want = [int(hex_colour[i:i + 2], 16) for i in (1, 3, 5)]
    return bool(rgb) and all(abs(a - b) <= tol for a, b in zip(rgb, want))


async def becomes(page, hex_colour, name):
    """Wait until the orb is drawn in `hex_colour`; False (with what it was) when it never is."""
    try:
        await page.until(f"(() => {{ const m = {ORB_COLOUR}; const w = {json.dumps([int(hex_colour[i:i + 2], 16) for i in (1, 3, 5)])}; return !!m && w.every((v, i) => Math.abs(v - m[i]) <= 14); }})()", name, 4)
        return True
    except RuntimeError:
        print(f"  {name}: the orb is {await page.js(ORB_COLOUR)}, expected {hex_colour}")
        return False


def emit(frame):
    return f"window.__emit({json.dumps({'type': 'voiceFrame', 'sessionId': 'sd1', 'frame': frame})})"


async def session(env, state, theme, init, hash="&view=voice", query="", ready=".voice-stage"):
    state.update(running=True, levels=None)
    await env.open(theme, query=query, hash=hash, ready=ready, init=init, sessions={"sd1": {}})
    await env.page.until("!!document.querySelector('canvas.orb')", "the orb")


async def widget_colours(page):
    """The computed colours of the compact widget's voice parts while it listens, then while it connects."""
    style = lambda sel, prop: f"(() => {{ const e = document.querySelector({json.dumps(sel)}); return e && getComputedStyle(e).{prop}; }})()"
    await page.js(emit({"type": "status", "status": "live", "detail": ""}))
    await page.js(emit({"type": "transcript", "who": "user", "text": "hello"}))
    await page.until("!!document.querySelector('.widget-status.st-live') && !!document.querySelector('.wl.user b')", "the listening widget")
    got = {"the listening text": await page.js(style(".widget-status.st-live", "color")), "the owner's name on a line": await page.js(style(".wl.user b", "color"))}
    await page.js(emit({"type": "status", "status": "connecting", "detail": ""}))
    await page.until("!!document.querySelector('.widget-status.st-connecting .sdot')", "the connecting widget")
    got["the connecting dot"] = await page.js(style(".widget-status.st-connecting .sdot", "backgroundColor"))
    return got


async def orb_colours(env, results, state, set_voice, init):
    page = env.page
    await env.size(1200, 820)
    set_voice(audio="daemon", engine="pipeline")
    await session(env, state, "dark", init)
    await page.until(f"{TALK}.textContent.includes('Stop talking')", "the running session")
    await page.js(emit({"type": "status", "status": "live", "detail": ""}))
    results["si: a quiet orb is Pine (--ice)"] = await becomes(page, ICE, "quiet")
    state["levels"] = "user"
    heard = await becomes(page, HEARD, "hearing")
    await page.shot("orb-hearing")
    results["si: the orb that hears the owner is the lighter green (--ok-light)"] = heard
    results["si: the orb that hears the owner is not the old blue"] = not near(await page.js(ORB_COLOUR), CYAN, 60)
    state["levels"] = "assistant"
    results["si: the speaking orb is Pine (--ice)"] = await becomes(page, ICE, "speaking")
    state["levels"] = "user"
    await page.js("window.dispatchEvent(new CustomEvent('kagent-theme', {detail: 'light'}))")
    results["si light: hearing is the same lighter green"] = await becomes(page, HEARD, "hearing, light")
    await page.js("window.dispatchEvent(new CustomEvent('kagent-theme', {detail: 'dark'}))")
    await page.js("window.dispatchEvent(new CustomEvent('kagent-skin', {detail: 'kagent'}))")
    results["another skin picked without a reload: the orb takes its colour"] = await becomes(page, KAGENT_HEARD, "skin switched")
    await page.js("window.dispatchEvent(new CustomEvent('kagent-skin', {detail: 'si'}))")
    results["back to si without a reload: lighter green again"] = await becomes(page, HEARD, "skin switched back")
    state["levels"] = None
    await page.js("[...document.querySelectorAll('.voice-controls button')].find(b => b.textContent === 'Mute mic').click()")
    results["si: a muted orb is amber (--signal)"] = await becomes(page, AMBER, "muted")
    await page.js(emit({"type": "status", "status": "error", "detail": "no"}))
    results["si: a failed orb is red (--bad)"] = await becomes(page, BAD, "error")

    await session(env, state, "dark", init + " try { localStorage.setItem('kagent.skin', 'kagent'); } catch (e) {}")
    await page.js(emit({"type": "status", "status": "live", "detail": ""}))
    results["KAgent skin: a quiet orb keeps its ice blue"] = await becomes(page, KAGENT_ICE, "quiet, kagent")
    state["levels"] = "user"
    results["KAgent skin: hearing keeps its green"] = await becomes(page, KAGENT_HEARD, "hearing, kagent")

    # The widget (?compact) draws the same orb.
    await session(env, state, "dark", init, hash="", query="?compact", ready=".widget-status")
    results["si widget: a quiet orb is Pine"] = await becomes(page, ICE, "quiet, widget")
    for skin, want, extra in (("si", SI_WIDGET, ""), ("KAgent skin", KAGENT_WIDGET, " try { localStorage.setItem('kagent.skin', 'kagent'); } catch (e) {}")):
        await session(env, state, "dark", init + extra, hash="", query="?compact", ready=".widget-status")
        got = await widget_colours(page)
        for part, colour in want.items():
            results[f"{skin} widget: {part} is {colour}"] = got[part] == colour
            if got[part] != colour:
                print(f"  {skin} widget, {part}: {got[part]}")
    state.update(running=False, levels=None)
