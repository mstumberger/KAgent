# KAgent's own window: build it, switch it on, try it, switch back

KAgent shows its window in Brave today. A program of its own, `kagent-window` (Tauri, WebKitGTK), can show it instead: no
browser, rounded corners, one program for the widget and the main window. It is NOT the default: nobody has seen it on your
screen yet. You switch it on, and you can always switch back.

## 1. Build it

You need the GTK 3 and WebKitGTK 4.1 development packages (the build says which one is missing). In the KAgent folder:

    cargo build --release --manifest-path window/Cargo.toml
    scripts/desktop-integrate.sh

The second command links the program into `~/.local/bin/kagent-window` (where KAgent looks), and adds the menu entry "KAgent window"
and its icon. It uses no sudo and writes only in your own folders. Settings -> Desktop and apps -> Window shows the same command
and says "not installed" until the program is found.

## 2. Switch it on

Settings -> Desktop and apps -> Window: choose "KAgent's own window". It applies the next time the window opens, or at once with
"Switch now" (the open window closes and opens again with the new choice; the conversation is kept, a running voice session ends).

## 3. Switch back

Choose "Brave (as today)" in the same place, and "Switch now". If the window does not open at all, edit
`~/.config/kagent/settings.json` and set `"footprint": {"windowHost": "browser"}`, then restart `kagentd`.

KAgent also goes back by itself: if its own window ends twice in a row, each time within 30 seconds of its start, the Brave window
opens instead, one toast and one log line say so, and your choice stays as it is. It tries again after a restart of KAgent, a new
choice, or "Switch now". To undo the installation: `scripts/desktop-integrate.sh --uninstall`.

## 4. What to try (nobody has seen these yet)

On your screen, with your graphics card and three monitors. Tick what works; write down what does not.

- [ ] Look: rounded corners with nothing behind them, no title bar, no outline (compared with the Brave window).
- [ ] Drag by the top bar and resize by the edges, across the three monitors; snap to an edge. No blank or black frames.
- [ ] Flicker: resize the main window twenty times. If it flickers, start `kagentd` with `WEBKIT_DISABLE_DMABUF_RENDERER=1` and try again.
- [ ] Echo: say something with the speakers on in a voice session; the answer must not come back into the microphone.
- [ ] Memory and CPU: leave the widget open for a minute; `kagent-window` with its two WebKit processes should stay under about 300 MB
      and 2 percent of a core.
- [ ] A long conversation (hundreds of messages): scrolling and typing stay smooth.
- [ ] Switch between the widget and the main window several times from the tray: no flash, no half-switched layout.
- [ ] Hide to the tray and show again: the page is where you left it; a voice session in it goes on.
- [ ] Listen from the tray with no click: the microphone starts.
- [ ] Alt+F4 hides the window to the tray, it does not end KAgent.
- [ ] Wayland: hide and show work in a nested compositor (`docs/specs/shell.md` section 10.15), not yet on a real Plasma Wayland
      session. Your session is X11; the commands are below. Known there already: the widget is not kept above other windows and
      shows in the taskbar (GTK 3 cannot ask for that on Wayland).

What was already measured without your screen (a virtual display, a throwaway daemon, a fake microphone) is in
`docs/specs/shell.md` sections 10.11 to 10.15.

### On a Plasma Wayland session

Log out, choose "Plasma (Wayland)" on the login screen and log in (it changes nothing in the X11 setup). In a terminal there:

    echo "$XDG_SESSION_TYPE $WAYLAND_DISPLAY $DISPLAY"          # wayland wayland-0 :0 (or :1)
    systemctl --user show-environment | grep -E '^(WAYLAND_DISPLAY|DISPLAY|XDG_SESSION_TYPE)='
    # in the KAgent folder:
    cargo build --release --manifest-path window/Cargo.toml
    scripts/desktop-integrate.sh
    systemctl --user restart kagentd.service                  # so the daemon runs with this session's environment

Then: Settings -> Desktop and apps -> Window, "KAgent's own window", "Switch now". From the tray hide and show the window twenty
times; start a voice session in it, hide it, wait two minutes, show it: the page is where it was, the voice goes on, the microphone
stays on. Look at the widget mode (above other windows? in the taskbar?). Switch back: "Brave (as today)", "Switch now" (if the
window does not open at all, section 3). Tick here what worked; what did not goes to the Wayland item in `docs/TODO.md`.
