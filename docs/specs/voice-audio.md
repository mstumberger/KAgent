# Voice audio in the daemon (A-r6, footprint R6)

Security and privacy work: this opens the owner's microphone from the daemon. Status: built in v0.0.3, `voice.audio` defaults to `page`
until the owner has checked real hardware (section 9). Sections 1 to 3 say what and how, 4 the safety rules, 5 to 8 the parts, 9 what is
not verified.

## 1. What and why

A voice session keeps its audio in the page today (the microphone, the playback, the browser's echo cancellation), so a hidden window
could not be closed during a call (`footprint.md` section 8.1). With `voice.audio = daemon` the daemon records the microphone and plays
the answer itself, and feeds the same two engines (live and pipeline: `voice.md` section 15.1). The page, when open, only displays.

| `voice.audio` | microphone and speaker | window |
|---|---|---|
| `page` (default) | the page, as before | a hidden window with a voice session is left open |
| `daemon` | `kagentd` through PipeWire's programs | a hidden window is closed even while the session runs |

The engines do not change. Their input is one stream of `PeerMsg` (section 5) and their output is the JSON frames of `/live` (api.md
section 5); a socket is one peer, the daemon's audio is another.

## 2. The route

PipeWire's command-line programs as children of the daemon: `pw-record` (capture) and `pw-play` (playback). No new crate, no header,
nothing installed. Chosen over `cpal` (new dependency tree, poor device choice under PipeWire) and the `pipewire` crate (needs headers
that are not installed). The programs are found on `PATH` (`kagent_core::platform::audio::find`); when `pw-record` or `pw-play` is
missing the session is refused with a sentence ("Voice in KAgent needs pw-record and pw-play (the pipewire package)"). `parec` and
`pacat` are the pair for a PulseAudio-only machine, chosen only when `pw-record` is absent. There is NO silent fallback to the page.

- Capture: `pw-record --raw --rate 16000 --channels 1 --format s16 --latency 20ms -P '{ application.name=KAgent media.name="KAgent voice" }' [--target <node>] -`.
  The last argument is `-` (standard output): the argument list has no path. Frames of 640 samples (40 ms) go to the engine.
- Playback: `pw-play --raw --rate <r> --channels 1 --format s16 -P '{ application.name=KAgent media.name="KAgent voice" }' [--target <node>] -`,
  fed from standard input, paced so that at most 200 ms are queued in the pipe. A flush (barge-in, stop) kills the player (process group,
  SIGKILL after 1 s); the next audio starts a new one.
- Children are started with `footprint::tokio_command` (counted by the spawn counter), `kill_on_drop(true)`, their own process group,
  stderr kept to the last 2 KB for the error sentence. A capture child that exits ends the session with `status: error` and is never
  restarted by itself.
- In a debug build the programs are looked up ONLY in the folder named by the seam `KAGENT_AUDIO_BIN_DIR` (`seams.rs`), and the session
  is refused when the seam is not set: a test can never reach the real microphone or sound card. A release build ignores the seam.

## 3. Echo cancellation

For the session only, KAgent loads PipeWire's echo-cancel module (WebRTC AEC) with `pactl load-module module-echo-cancel
aec_method=webrtc source_name=kagent_aec_source sink_name=kagent_aec_sink`, reads the module index from its output, waits (2 s at most)
until `pactl list short sources` and `sinks` show the two nodes, and targets them: capture from `kagent_aec_source`, playback to
`kagent_aec_sink`. The module is unloaded by index at the session's end, when the session task is dropped (also on a panic: the guard's
`Drop`), and at the daemon's start every module whose arguments contain `kagent_aec_` is unloaded (a crash's leftover).

Without the module (`voice.echoCancel` off, `pactl` missing, the load fails) the session is HALF DUPLEX: frames are replaced by silence
(`audio::duplex::gate`) while KAgent speaks and for 300 ms after, so barge-in is off, and the Voice view says "No echo cancellation:
barge-in is off, headphones recommended". Quality of the module on real speakers is not verified (section 9).

## 4. Safety rules (the owner's microphone)

1. **Only an owner gesture opens it.** `audio::session::start` takes an `OwnerStart`, a type whose constructor is called in exactly three
   places: the tray's Listen (`audio/tray.rs`, called by `tray.rs`), `POST /api/voice/start` (owner token; an agent token is refused by the bearer layer with 403 on
   every `/api` route outside `/api/agent/*`), and listen on start after its checks (`listen_start/start.rs`). A walk test fails on a
   fourth call site. Never a model's tool call, a task, a workflow, a hook, a subagent, the Telegram bot or the MCP server: they have no
   path to those three.
   **Ways round it through a process a model can start, all named** (`safety/talk.rs`, one reason `mic_reason` used by the shell and by text
   typed into a terminal): (a) the Talk launchers (`kagent-overlay.sh --talk`, the `kagent-talk` launcher, `gtk-launch`, `xdg-open` or
   `gio launch` of KAgent's Talk desktop entry), read on the PARSED command (unquoted, unescaped words, the bodies of `sh -c`, env and path
   prefixes) as well as on the text;
   (b) a RECORDER or a capture run directly from the shell, on the parsed command: `pw-record`, `pw-cat --record|-r` (also in a cluster, `-rv`),
   `arecord`, `parec`, `parecord`, `pacat --record|-r`, `ffmpeg` or `avconv` with an input after `-f pulse|alsa|pipewire|jack|oss|sndio|openal`,
   `rec`, `sox` whose first input is `-d` or `-t alsa|pulseaudio|pulse|oss` (`sox in.wav -d` plays and does not ask), `gst-launch` with the
   element `pulsesrc|pipewiresrc|alsasrc|autoaudiosrc`; LOADING AN AUDIO MODULE that can capture or send the microphone (`pactl` or `pacmd`
   `load-module`, `pw-cli load-module|create-node|create-link|ln`, `pw-loopback`, `pw-link` making a link); and a player or converter (any
   program) given a capture address (`pulse://`, `alsa://`, `pipewire://`, `jack://`, `oss://`, `av://pulse`, `av://alsa`). Reading is left
   alone: `pactl list|info|get-*|set-sink-volume`, `pw-cli ls`, ffmpeg, mpv and vlc on files.
   (c) the shell talking to KAgent's own D-Bus names or its tray item
   (`busctl`, `dbus-send`, `qdbus*`, `gdbus` with a word that names `kagent`, `StatusNotifierItem` or `dbusmenu`), which is how another
   process would press the tray's Listen. All three are a card every time, in every mode including Full, only where the owner is
   (`full_asks`, `owner_only`), never remembered, through the same machinery as an install (`shell_ask.rs`; an allow-list entry does not
   answer them), and refused at execution the same way: there is no path round the card through `sh -c`, an env wrapper or a path prefix.
   The wrappers the parser unwraps include `env nice nohup time exec xargs command builtin stdbuf timeout ionice chrt taskset setsid watch`
   and `systemd-run flock unbuffer chroot strace ltrace firejail torsocks proxychains pw-jack padsp pasuspender flatpak-spawn runuser
   unshare dbus-run-session systemd-inhibit`; the recorder behind any of them is recognised.
   **THE SHELL IS NOT A SANDBOX AGAINST RECORDING.** The families above are the ones caught; ANY OTHER PROGRAM with access to the audio
   server (a media player with another address spelling, a script, a program the model writes or builds, a program that talks to PipeWire or
   PulseAudio through a library) is NOT caught, and `full` mode means the owner trusts the model with the shell. The list is closed: more
   families are not added after this review.
   (d) the `open` tool refuses KAgent's Talk entry, in every spelling; (e) the `input` tool refuses the hotkeys (rule 12 below).
   **NOT caught, stated here**: any indirection of the text matching (a copy or a link of a launcher or a recorder under another name, a
   variable, a glob, an encoded name, a name built at run time), a program or a script the model writes and then runs (an interpreter
   that opens the device through a library), and a D-Bus client library in such a script. A hostile program in a root-owned folder needs
   root and is out of scope.
2. **The `ui` tool cannot start the microphone.** `voice_start` is not in the tool's `action` enum and `call` answers an error for it
   (decision 4); `voice_stop` stays. Before, the tool asked the owner on a card (`ui/mic.rs`); with the daemon's audio a card is not enough,
   because the page would post to the daemon on a model's word.
3. **The settings are protected keys**: `voice.audio`, `voice.micDevice`, `voice.speakerDevice`, `voice.echoCancel` cannot be changed by
   the `settings` tool (`settings_tool/keys.rs`). Device names are checked on a patch (no control characters, at most 200 characters,
   no leading `-`, so a name is never an option of the program).
4. **Visible.** The tray shows the daemon session as listening (from the daemon's own state; tooltip "KAgent: microphone on (no
   window)"). The capture node names itself KAgent in the desktop's microphone indicator. The desktop notification "KAgent is
   listening" with the action Stop is shown WHENEVER no KAgent window is visible (not merely "no window process"): at the start, and
   also when the window is hidden or closed during the session. It is ONE notice with a finite expiry (`--expire-time 10000`): none is left
   standing, so a killed `notify-send` (a window showing, the session ending) leaves at most a notice that goes by itself within 10 s;
   its Stop does nothing then and the owner sees the tray (listening or not) and the session view. The installed `notify-send` is not
   documented here to take `--print-id` or `--replace-id`, so it is not replaced in place: one that ends without Stop (it expired, or it was
   closed: `notify-send --wait` cannot tell them apart) comes back after 30 s while no window is visible and the session runs, never
   while one is still up, and nothing is shown again once the session has ended. If it cannot be shown (desktop notifications off, no
   trusted `notify-send`, it fails to start) the session still runs (the tray shows it), a warning is logged and the session view says "no
   notification could be shown". Desktop notifications switched on during a session are used from then on (the sentence is said again
   when they go off).
5. **Hard stop**, each ends the capture child within 1 s: the tray's Stop listening; `POST /api/voice/stop`; `POST /api/stop-all` and the
   tray's Stop all; the stop phrases; the session task's drop; the daemon's shutdown; **the screen lock** (decision 3: the session ends, the
   microphone closes; a start while locked is refused); a capture child that exits. **The lock check fails closed** (`audio/lock.rs`, not
   `screen::live::is_locked`, which fails open for the other readers): the user's own session (`XDG_SESSION_ID`, else the `Display` session
   of the user, as `listen_start/login.rs`), 2 s at most, the program killed when dropped. A state that cannot be read (no `loginctl`, a
   non-zero exit, an odd answer, no answer in time) counts as LOCKED: a start is refused with "The lock state cannot be read, so the
   microphone stays off." (checked at the start and once more right before the recorder opens), and a running session ends with
   "the lock state cannot be read: the microphone is closed". The first read of a session is at once; a read in progress never holds back a stop.
6. **Nothing to disk.** PCM lives in memory. No frame, no transcript beyond today's lines is logged. The capture argument list has no path
   (a test checks it). Unchanged: local whisper's per-request work file (`local-speech.md`).
7. **The consent rules stay**: spoken confirmation, noise rule, repeat guard and the lock gate of `voice.md` section 15.3 run unchanged,
   because the engines are unchanged.
8. **A busy daemon is not shared, and there is one microphone at a time**: the slot of the session is taken BEFORE the module is loaded or
   the recorder started, so a second start is busy at once (`Daemon::reserve`; a start that fails frees it). A start while a page's
   or a phone's `/live` socket is open is busy, and a page's socket is refused while the daemon's audio runs ("KAgent's own microphone is in use by a
   voice session of the daemon").
9. **Only the session code can open the microphone.** The program types (`PwIo`, `PwSource`, the echo-module loader) are private to
   `audio/` (`mod pw` and `mod aec` are not `pub`, their items are `pub(super)`); the one way in is `session::start`, which takes the token
   by value. The walk test strips only a `mod tests { .. }` block that carries `#[cfg(test)]` on the line before it (a bare `mod tests` is compiled into release: it is counted, and the walk fails on it; a `#[cfg(test)]` line alone hides nothing), skips no file by name, counts every
   line that names the token (an alias, a helper's return type, a comment) and requires EXACTLY the expected count per file (listen on start 1,
   `audio/session.rs` 5, `audio/http.rs` 3, `audio/tray.rs` 2), and fails on a program type named outside `audio/`; a test of the test
   feeds it an alias, a helper and a use after a `cfg(test)` line.
10. **The names are checked where they are used**: `session::start` and the argument builders (`capture_args`, `play_args`,
    `aec_load_args`) refuse a device name that is not a plain node name, not only the settings door.
11. **No silent switch** (decision 6): `voice.audio = daemon` with the programs missing shows the sentence and stays off.

### 4.1 Programs, crashes and the frames (security review 1)

- **Only the system's programs, from the system's folders** (`kagent_core::platform::trusted`): `pw-record`, `pw-play`, `pactl` and `loginctl`
  (and `notify-send`) are looked up ONLY in a fixed list of system folders (`/usr/bin`, `/bin`, `/usr/local/bin`, `/usr/sbin`, `/sbin`),
  NEVER through `PATH` (a folder of the user's in front of it decides nothing), in a release build and in a debug build alike. The entry
  found, and its fully resolved target (`pw-record` is often a link to `pw-cat`: the names need not match), must both be owned by root
  and not writable by the group or by others, and so must EVERY folder above each of them up to `/`. A link is accepted only when it
  passes all that. One that does not is refused with its path in the sentence, not skipped for the next folder; for `loginctl` that is an
  unreadable lock (locked), for `notify-send` no notification. The debug seam folder (`KAGENT_AUDIO_BIN_DIR`, tests only) is not trusted-checked; a debug build only refuses a seam program that is a link to a root-owned one (a copy or a wrapper script is not caught: debug builds only).
  EVERY caller of `loginctl` goes through this lookup: the lock reads of the microphone, `listen_start/login.rs` (the start of the login) and
  `screen/live.rs` (the other readers' lock).
  The daemon RUNS the entry it found (`/usr/bin/pw-record`), not the resolved target: `pw-cat` chooses record or playback from the name
  it is called by, so running the target would run it with no mode. Both are checked. No `--record` or `--playback` flag is passed: it is
  not documented here from a real `--help` (the plan's list of seen flags has none), and the program name decides. Owner's checklist: start a
  daemon session in a release build with the real programs. A layout whose programs are not in the fixed system folders (NixOS-like,
  `/run/current-system/sw/bin`) reads them as missing: daemon audio refuses and names what it looked for, the lock reads as locked;
  `voice.audio = page` is unaffected.
- **The lock read does not trust `XDG_SESSION_ID` alone** (`audio/lock.rs`): one `loginctl show-session <id> -p User -p Type -p LockedHint`
  per read (the three properties together, read by key), 2 s at most. The session of the variable counts only when it is the owner's
  (`User` is this uid) and graphical (`Type` is `x11`, `wayland` or `mir`); one that is not (a tty or ssh session, whose `LockedHint` is
  always `no`), or one that is gone, falls back to the user's `Display` session (the lookup used when the variable is missing, one more
  `loginctl` for `show-user`); only if that is not usable either is the answer `None`, which counts as locked. The answer is kept for 1 s,
  so the callers of one tick share one read. Listen on start waits on the same fail-closed read, so an unknown or fake lock state does not
  open the microphone.
- **Listen on start runs once per login**: a stamp in KAgent's own data area (`<data>/listen-start.stamp`, the place the file and shell tools
  already refuse to the model, `allowlist::refuse::sensitive`) holds the login session's id and its `Timestamp` as `loginctl` gives them; a
  second start of the daemon in the same login (a restart within the 5 minutes) finds it and does not open the microphone (`voice.md`
  section 14.2: a manual restart never turns the microphone on). A stamp area that is missing or cannot be written means listen on start
  does not run. What is left: the owner turned the setting on, and the screen must be unlocked (the fail-closed read).
- **A second daemon** (another `KAGENT_HOME`) does not run daemon audio: a start is refused ("This is a second KAgent daemon ...") and it does not
  sweep, because the node names are fixed and its sweep would break the first one's session. A test's daemon with the fake programs of the
  seam (`KAGENT_AUDIO_BIN_DIR`, debug builds) is the exception.
- **A dropped module is unloaded off the async worker**: on a thread of its own, with 2 s for `pactl`, then killed.
- **After a crash**, at the daemon's start: a `pw-record`, `pw-play`, `parec` or `pacat` whose arguments carry KAgent's own tag
  (`node.name=kagent_voice_capture` / `kagent_voice_play`) and whose parent is not a running `kagentd` is ended by its process id (TERM), by the
  tag and the parent together, never by program name alone. A child of any live `kagentd` is left alone, also one of another
  `KAGENT_HOME` (the review said "of this instance"; ending another instance's audio is the worse mistake). No `pre_exec` or parent-death
  signal: the crate has no helper for it and it would need `unsafe`. The checklist item "kill the daemon mid-session" stays the owner's.
- **The frames to the engine are bounded**: at most 50 frames (2 s) wait for the engine, the OLDEST is dropped for a new one, and a frame that
  waited more than 500 ms is never delivered: audio captured while the engine does not read (a reconnect) is dropped, not sent later in a
  burst. Control messages (the playback reports, the end) are never dropped.
- **A Stop during the start aborts the start**: `Daemon::stop` reaches the slot taken at the start of `start`, and `start` looks at it after
  every wait (the lock reads, the module load, the node wait) and right before the recorder is spawned; if it was pressed the module is
  unloaded, no `pw-record` is ever spawned and the start answers "Stopped before the microphone opened."
- **The sweep says what it did**: it logs "ended" only for the processes it signalled (none when there is no trusted `kill`); a debug build
  reads no real `/proc` (the folder of the seam stands in), so a test daemon touches nothing real.
- **On stop** the recorder is closed and waited for before the player's task is: a sink whose close blocks does not keep the microphone open.

### 4.2 The hotkeys the `input` tool refuses (rule 12)

12. **The hotkeys of KAgent's own integration are the owner's.** The `input` tool refuses a `keys` text that is any of: the default
    `Meta+Space`; the combination of `voice.hotkey`; the bindings `scripts/desktop-integrate.sh` installs, kept in ONE file that both read,
    `assets/integration-hotkeys.txt` (the script takes the GNOME binding from it, the daemon includes it at build time: at least GNOME
    `<Super><Alt>space`, so `super+alt+space`); and, on KDE, the key bound to KAgent's Talk action, read read-only from
    `~/.config/kglobalshortcutsrc` (group `[services][kagent-talk.desktop]` or `[kagent-talk.desktop]`, key `_launch`, the first field of
    each key) at every `input` call, with no program; the file is read through `kagent_core::platform::shortcuts` with a cap of 1 MiB
    and as lossy UTF-8, so one bad byte does not turn the refusal off. A file over the cap, unreadable, or without such a group is the
    "cannot be read" case: nothing more is refused from it, but the default KDE binding of the shared file (`Meta+Alt+Space`) and every
    other row of it are still refused; the owner copies his own key into `voice.hotkey`, and the checklist says so. A GNOME binding the owner
    changed by hand in Settings is NOT read (only the one the integration installs is refused). Keys are
    NORMALISED before they are compared: case, the aliases of the modifiers (`Super_L`, `Win`, `Mod4` and the others are `meta`), and
    a keysym written in hex (`0xffeb`, `0x20`) or as `U0020` are the same key as its name, in any order and in pieces of one text.

## 5. The peer

`live/peer.rs`: `enum PeerMsg { Start{voice}, Audio(Vec<i16>), Text(String), Playback{started, chunk}, Stop, Closed }`. A socket peer parses
the page's JSON into it (`audio` with bad base64 and an unknown `type` are dropped). The engines (`live::run_session`,
`pipeline::run`) read a `BoxStream<PeerMsg>` and write frames to a channel; they do not know the socket. `AppState::live_sessions` is a
map session -> `Kind::{Page, Daemon}`; the window lifecycle counts only `Page` (`closing::page_needed`).

The daemon peer (`audio/session.rs`): capture frames -> `PeerMsg::Audio` (after the duplex gate); frames of the engine: `audio` -> the
sink, `interrupted` -> flush the sink, all others -> `AgentEvent::VoiceFrame {session_id, frame}` on the event bus (what the page shows:
status, transcript, timing, ignored, notice, tool, turnComplete). The sink reports `Playback{started:true, chunk}` when audio starts
after silence and `Playback{started:false, chunk}` when its queue has drained (a flush reports none: an interrupted answer was not heard to its end), counting `audio` frames as the page does
(`web/src/voice/live.ts`).

## 6. API (api.md section 5)

| Route | Body | Answer |
|---|---|---|
| POST `/api/voice/start` | `{session?}` | `200 {session, audio: "daemon", echo: "cancel"\|"half-duplex"}`; `409 busy`; `409` with the sentence when `voice.audio` is `page`, a program is missing, or the screen is locked |
| POST `/api/voice/stop` | none | `204`; ends a daemon session |
| POST `/api/voice/mute` | `{on}` | `204`; the frames are replaced by silence of the same length before the engine while on (the segmenter's clock is the frames) |
| GET `/api/voice/state` | | `{running, session, muted, echo, detail}` |
| GET `/api/voice/devices` | | `{mics: [{name}], speakers: [{name}]}`: the node names of `pactl list short sources|sinks` (not `wpctl status`: it shows descriptions, not names), without monitors and KAgent's own nodes |

Event: `{"type": "voiceFrame", "sessionId", "frame": {...}}` on `/ws`.

## 7. Settings (config.md section 11)

`voice.audio` `page` (default) | `daemon`; `voice.micDevice`, `voice.speakerDevice` (a node name, `""` = the default); `voice.echoCancel`
(default true). All protected. Wired: the session start reads all four; the card of Settings -> Voice -> Audio writes them; the tray reads
`voice.audio`; listen on start reads it.

## 8. The page

With `voice.audio = daemon` the page never calls `getUserMedia`; Listen posts `/api/voice/start`, Stop `/api/voice/stop`; status, transcript
and timing come from `voiceFrame` events; the orb follows the levels hub (`/api/voice/levels`). The page reports its voice status as
`daemon`, which `voice_is_active` does not count.

## 9. Not verified (the owner's checklist)

Written with the plan; nothing below was run on real hardware:

- [ ] Spike first (30 min): `pactl load-module module-echo-cancel aec_method=webrtc source_name=kagent_aec_source sink_name=kagent_aec_sink`,
      talk to KAgent with speakers on in daemon mode, `pactl unload-module <n>` after. Does barge-in work without headphones?
- [ ] Listen from the tray with no window: KAgent hears, answers, the tray pulses, the desktop's mic indicator names KAgent.
- [ ] Hide the window during a daemon session: it closes (footprint 8.1), the call goes on.
- [ ] Barge-in in pipeline and in live (Gemini) voice; no self-interruption.
- [ ] Stop listening, Stop all, "stop", screen lock: the mic indicator goes off within 1 s.
- [ ] Kill the daemon mid-session: no `pw-record` left (`pgrep pw-record`), no `kagent_aec_` module left (`pactl list short modules`).
- [ ] A Bluetooth headset and a USB mic picked as devices; the default device changed mid-session.
- [ ] Latency feels like the page's (`timing` totalMs within about 100 ms of page mode).
- [ ] The Stop action of the start notification on the real notification server.
- [ ] Quiet microphones: no noise suppression or AGC as the browser had; `vad.rs` MIN_RMS may need `aec_args`.
- [ ] `pw-play` start latency after a flush; a missing target node (the session fails with the sentence).
- [ ] After the review: the lock is read on your session when the daemon runs under systemd --user (no `XDG_SESSION_ID`): lock the screen during a daemon session and the mic closes; unplug or break `loginctl` and a start is refused.
- [ ] After the review: with the window hidden the notification shows; with it visible it goes; Stop on it ends the session.
- [ ] After the review: `pw-record` and `pw-play` of your system are accepted (root-owned, in root-owned folders); on a layout where they are not (a user install) the start says so with the path.
- [ ] After review 2: on KDE bind a key to "KAgent Talk", then ask KAgent to press it with the `input` tool: it is refused; `pw-record x.wav` from the shell asks (in Full mode too).
- [ ] After review 2: restart the daemon twice within five minutes of a login with Listen on start and daemon audio: the microphone opens once (the stamp).
- [ ] After review 2: with the window hidden, close the notification (or let it go): it comes back after 30 s; press Stop on it: the session ends.
- [ ] After review 3: start a daemon session in a RELEASE build with the real `pw-record`/`pw-play` (links to `pw-cat`): the entry runs under its own name.
- [ ] After review 3: with the window hidden, one notice appears and goes by itself in 10 s; it is shown again after 30 s; Stop on it ends the session.
- [ ] After review 3: on KDE, bind your key to Talk and check the `input` tool refuses it (the file is read each call); a GNOME key changed by hand is not read.
- [ ] Then, and only then, the default may change to `daemon`.
