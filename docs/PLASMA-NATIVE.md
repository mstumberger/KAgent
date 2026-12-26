# Plan: KAgent as a native Plasma app

Status: plan (2026-11-24); stage 0 built, stage 1a written (see "Stage 1 status"). Today the widget and the full window are a Chromium
`--app` window (`kagent-app`) driven by the daemon (frameless via KWin, dragged with
xdotool, mic permission pre-granted in its own profile). It works, but it is a browser
pretending to be an app: ~150 MB of Chromium, X11-only tricks for drag and focus, and
voice that needs a page to be open.

Goal: the widget, tray and main window become native Plasma 6 / Qt 6 components. The
Rust daemon stays the brain and its HTTP + WebSocket API stays the contract, so the
web UI keeps working (GNOME, other desktops, remote) and nothing in the agent changes.

## What changes and what stays

| Part | Today | Native target |
|---|---|---|
| Agent, tools, approvals, voice bridge, watchers | Rust daemon | unchanged |
| Voice audio (mic, playback, echo cancel) | browser (getUserMedia, WebAudio) | **daemon, PipeWire** (stage 0) |
| Tray icon + menu | ksni (StatusNotifierItem) | plasmoid in the system tray (KDE); ksni stays for GNOME |
| Small widget (orb, controls) | web page in Chromium | **plasmoid** (panel popup + desktop/floating) |
| Full window (chat, sessions, settings) | web page in Chromium | **Kirigami app** `kagent` |
| Approvals | cards in the page | cards in app/plasmoid + **notification actions** (Allow / Deny) |
| Push-to-talk, window focus, typing | xdotool, KWin scripts | KGlobalAccel shortcut, KWin scripts stay for other apps |
| Design tokens (night, glass, ice, signal) | CSS variables | Kirigami theme + QML constants |

## Stages

### Stage 0: voice in the daemon (prerequisite, ~3-4 days)
Without this, any native UI still needs a browser for the microphone.
- Capture and playback with PipeWire from Rust (`pipewire` crate, or `pw-cat` child
  processes first): 16 kHz mono in, 24 kHz out, into the existing Gemini Live bridge.
- Echo cancellation: route through PipeWire's `libpipewire-module-echo-cancel` (WebRTC
  AEC). Ship a user config snippet `~/.config/pipewire/pipewire.conf.d/kagent-aec.conf`
  (no root) and pick the `echo-cancel-source` / `-sink` nodes. Without AEC KAgent hears
  itself and interrupts itself.
- Voice state, levels and transcripts already go out on the event stream
  (`/api/voice/levels`, `LiveStatus`, transcripts): the UIs only display.
- New API: `POST /api/voice/{start,stop,mute}`, `volume`; the tray and plasmoid call
  these instead of telling a web page to start.
- Result: "Listen" works from the tray with no window at all; no browser permission.

### Stage 1: the widget as a plasmoid (~4-5 days)
Extend `plasmoid/org.kde.kagent.voice` (it already draws the waveform from the levels
API) into the full widget:
- Compact representation: tray/panel icon whose colour shows the state (idle, listening,
  speaking, muted, alerts), as the ksni icon does today.
- Full representation (popup, or on the desktop / floating): the orb, status, last
  exchange, talk / mute / volume / look, permission picker, expand-to-app button.
- Orb: QtQuick `ShaderEffect` (GLSL) for the glass sphere, corona and spectrum: the
  current canvas code ports almost 1:1 and runs on the GPU. Waveform from the levels
  endpoint (bands already computed in the daemon).
- Data: a small QML `WebSocket` client for events + `XMLHttpRequest` for commands
  (token from `~/.config/kagent/token`, as the current plasmoid does).
- Always-on-top floating: Plasma 6 desktop widgets can't float above windows; use a
  plasmoid popup pinned open, or a small Kirigami `ApplicationWindow` with
  `Qt.WindowStaysOnTopHint | Qt.FramelessWindowHint` (real native drag via
  `startSystemMove()`, works on Wayland too).

### Stage 1 status (2026-12-23)

Part 1a is written in `plasmoid/org.kde.kagent.voice/`. It is **written, not run on a real Plasma session**: no `qmllint`, `plasmoidviewer`
or Plasma session was available, so every QML file is unverified beyond careful reading. The facts it follows are from develop.kde.org
(Plasma 6 widget pages); what a page did not say is listed in the owner's checklist below.

| Part | State |
|---|---|
| Compact representation: microphone icon in the colour of the state (listening, speaking/thinking/tool, approval, idle, offline), muted icon, screen-watch eye, alert badge, waveform when the slot is wide | written, not run |
| Full popup: state line, "daemon not reachable" text instead of a stale state, Listen / Stop listening, Mute / Unmute (`/api/voice/start`, `stop`, `mute`), Open KAgent, Stop everything, the daemon's refusal as plain text, waveform | written, not run |
| Link to the daemon (`DaemonClient.qml`): loopback only (`127.0.0.1`, the port is the only address setting), the token read from the owner's token file and sent only in the `Authorization` header, every text from the daemon shown as plain text | written, not run |
| Fix found while reading: `main.qml` had a screen-watch request after the alert timer's one-line handler (a QML syntax error); it is inside the handler now | written, not run |
| Volume slider, permission picker, last exchange | not built: they need a route the widget can call with the owner token (`voice.volume` and permissions are protected settings, `last exchange` has no route) |
| 1b the orb | written, not run: Canvas (no `qsb` build dependency: the owner has not decided); `Waveform.qml` stays Canvas, see "Stage 1b" below |
| 1c always-on-top floating window | not built (after the owner has seen 1a) |

Owner's checklist for 1a (nothing here was run by the builder):

    # lint, if the Qt 6 QML tools are installed (Qt tools package of the distro)
    qmllint plasmoid/org.kde.kagent.voice/contents/ui/*.qml
    # try it in a window without touching the panel (plasma-sdk provides plasmoidviewer)
    plasmoidviewer -a plasmoid/org.kde.kagent.voice
    plasmoidviewer -a plasmoid/org.kde.kagent.voice -l topedge -f horizontal
    # install for the user (no root), then add "KAgent Voice" to a panel
    kpackagetool6 -t Plasma/Applet -u plasmoid/org.kde.kagent.voice || kpackagetool6 -t Plasma/Applet -i plasmoid/org.kde.kagent.voice
    # remove
    kpackagetool6 -t Plasma/Applet -r org.kde.kagent.voice

Not confirmed on a documentation page: the `kpackagetool6` flags (the install page returned 404), `PlasmaCore.Types.*Status` and
`PlasmaCore.Action` as QML names, the `Kirigami.Theme` colour names used, `xhr.timeout`, the `executable` data engine (used to read the token
file). Voice Listen needs `voice.audio = daemon` (the default is `page`: the daemon then answers 409 with a
sentence and the popup shows it).

### Stage 1b: the orb (2026-12-24)

Written, not run on a real Plasma session. Canvas only: no `ShaderEffect`, no `qsb`, no new dependency.

- Where: the popup (full representation) shows the orb above the buttons when the setting `popupLook` is `orb` (the default) and the old
  waveform when it is `waveform`. The panel icon (compact representation) does not change: the orb needs room.
- What it draws, a port of the web look `orb` (`web/src/voice/Orb.tsx:105-150`) with the daemon's levels instead of an analyser: a glass
  sphere whose radius follows the loudness, a halo, a ring of 48 thin strokes around it whose lengths are the last 48 envelope values
  (the levels are a time envelope, not a spectrum: the ring shows the last moments of voice, newest at the top, going clockwise), and the
  waveform inside the sphere (the last envelope values as a line, kept inside the sphere).
- Colour: whoever spoke in the newest frame. The agent is Signal `#00FF9F` (`docs/specs/brand.md:39`), the owner is Cyan `#00E0FF`
  (`brand.md:42`), approval is `#FFB547` (`brand.md:84`), offline is `Kirigami.Theme.disabledTextColor`. Thinking and tool: the sphere
  breathes and the ring sweeps slowly (as the scanner of `Waveform.qml`).
- Motion: repaint when new samples come (the fps setting) and, only while the popup is open and the state is not `offline`, a breathing
  timer at 10 per second. Nothing animates while the popup is closed. [U] not confirmed how Plasma reports reduced motion to a widget:
  `Kirigami.Units.longDuration === 0` is used as "no animation".
- Level: the client has two new properties, `level` (0..1: the highest `rms` of the frames of the last poll, smoothed, rise 0.5 and fall
  0.12 per tick) and `levelWho` (`user`, `assistant` or empty). The drawing rules are pure JavaScript in `contents/ui/orb.js`, tested
  with node by `scripts/test-plasmoid-orb.mjs` (run by `scripts/test-plasmoid.sh`, a suite of the gate).
- [U] Canvas `createRadialGradient` and `clip` are not confirmed for QML's Context2D (the installed type files do not list its methods).
  The build takes the fallback: the sphere is drawn with concentric `arc` fills of falling alpha and the inner line is kept inside the sphere
  by its amplitude, with no clip. If the owner finds both work, the gradient can replace the fills.
- Security: no route is added, the token is read and sent as in 1a (only in the `Authorization` header to 127.0.0.1). The test file
  `crates/kagentd/tests/plasmoid_files.rs` checks that, that the widget reaches only loopback, that every config entry is read and every
  read entry exists, and that the `.js` files are pure. Text from the daemon is shown as plain text.
- Not verified: everything on a real Plasma session (the owner's checklist below).

Owner's checklist for 1b (nothing here was run by the builder; do the 1a checklist above first; every flag is [U] not confirmed: read
`kpackagetool6 --help` and `plasmoidviewer --help` before):

    # the popup shows the orb: Listen and speak, the sphere grows, the ring moves, the colour follows who speaks
    plasmoidviewer -a plasmoid/org.kde.kagent.voice
    plasmoidviewer -a plasmoid/org.kde.kagent.voice --location=floating --formfactor=planar
    # the waveform demo without a voice session: right-click the widget -> Test waveform (POST /api/voice/demo)
    # widget settings -> Popup: Waveform brings the old view back
    # CPU of plasmashell with the popup open and closed (the orb must not animate while the popup is closed)
    top -b -n 3 -d 2 -p "$(pgrep -x plasmashell)"
    # install for the user (no root), then keep "KAgent Voice" on a panel
    kpackagetool6 -t Plasma/Applet -u plasmoid/org.kde.kagent.voice || kpackagetool6 -t Plasma/Applet -i plasmoid/org.kde.kagent.voice
    # remove
    kpackagetool6 -t Plasma/Applet -r org.kde.kagent.voice

Also to look at: the Canvas calls the orb uses all exist in QML's Context2D (`arc`, `fill`, `stroke`, `lineCap`), the colours (Signal for the
agent, Cyan for you, amber for approval), the popup's height in orb mode, and whether reduced motion is honoured.

### Stage 2: the main window as a Kirigami app (~2-3 weeks)
- `kagent` app: Kirigami `ApplicationWindow` with pages Chat, Voice, Alerts, Changes,
  Security, System, Providers, Tools, Settings (same as the web tabs).
- Language: **Rust with cxx-qt** for the models (sessions, messages, approvals, alerts
  as `QAbstractListModel`s over the daemon API) and QML for the views. Keeps one
  language in the repo; KDE's own stack (C++ + QML) is the fallback if cxx-qt blocks.
- Markdown in replies: `TextEdit { textFormat: TextEdit.MarkdownText }`; tool chips and
  approval cards as QML components; theme from Kirigami with KAgent accents.
- Frameless + own title bar with `startSystemMove()` / `startSystemResize()`: native
  drag and resize, no xdotool, works on X11 and Wayland.
- Packaging: CMake + `kde_package_app_templates` or `cargo` + `cxx-qt-build`; `.desktop`
  file, AppStream metadata; later Flatpak (KDE runtime) with the daemon on the host.

### Stage 3: deeper Plasma integration (~1 week)
- KNotifications with actions: approvals arrive as notifications with Allow / Deny
  (works when no KAgent window is open); alerts with Investigate / Acknowledge.
- KGlobalAccel: real global push-to-talk shortcut (hold to talk), registered by the app.
- KRunner (already native D-Bus runner) gains "open in KAgent".
- Plasma Activities: sessions tagged per activity.
- Wayland: no xdotool, no xprop. Window control for other apps stays in KWin scripts;
  synthetic input needs `ydotool` or the XDG RemoteDesktop portal (ask once).

### Stage 4: retire the Chromium windows (~2 days)
- Tray "Open KAgent" starts the Kirigami app; the widget is the plasmoid.
- Keep the web UI served by the daemon for GNOME, other desktops, remote access and
  as a fallback (`kagent --web`).
- Remove `appwin.rs` frameless/drag code paths that only existed for Chromium.

## Order and effort

| Stage | Effort | User-visible result |
|---|---|---|
| 0 voice in daemon | 3-4 days | listen from tray, no mic prompt, no window needed |
| 1 plasmoid widget | 4-5 days | native widget, GPU orb, Wayland-ready |
| 2 Kirigami app | 2-3 weeks | native main window, native drag/resize |
| 3 integration | ~1 week | approve from notifications, hold-to-talk |
| 4 retire Chromium | 2 days | ~150 MB less, one fewer moving part |

Stages 0 and 1 give most of the value; 2 can grow page by page (start with Chat and
Voice, embed the web view for Settings until ported, via `QtWebEngine` if needed).

## Risks

- **Echo cancellation quality** decides whether barge-in works without headphones; test
  the PipeWire AEC module on this machine first (one afternoon) before stage 0.
- **cxx-qt maturity** for list models and async: prototype one model (sessions) first.
- **Plasma API changes** between 6.x releases: keep the plasmoid thin (QML + API).
- **Wayland**: everything native is fine; automation of *other* apps (typing into
  Signal, focusing windows) needs portals or ydotool and stays the hard part.
- **Two UIs to maintain** (web + native): keep the daemon API as the single source of
  truth; no logic in either UI.

## First step when we start

One-afternoon spike: PipeWire echo-cancel module + `pw-cat` capture piped into the
existing Gemini bridge, talking with speakers on. If barge-in works, do stage 0.
