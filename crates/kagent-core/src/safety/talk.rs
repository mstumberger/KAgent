//! KAgent's own Talk, and the hotkey that starts it, are the owner's (docs/specs/voice-audio.md section 4, rule 1, S1): a process a model can
//! start must not open the microphone for it. Three doors, each closed here:
//! (a) the shell and text typed into a terminal: the Talk launcher (`kagent-overlay.sh --talk`, `kagent-talk`, `gtk-launch`, `xdg-open` or
//!     `gio launch` of its desktop entry) is a card every time, in every mode, only where the owner is, never remembered;
//! (b) the `open` tool refuses KAgent's own Talk desktop entry;
//! (c) the `input` tool refuses the `voice.hotkey` combination and the default one, written with any alias of its modifiers, in any
//!     order, in one call or as the pieces of one `keys` text.
//! Not caught (the spec says so): a program that sends the D-Bus `Event` of the tray's menu on the session bus, and a script that builds
//! the launcher's name at run time.

use std::collections::BTreeSet;
use std::sync::Mutex;

/// The default combination of the hotkey (config.md: `voice.hotkey`).
pub const DEFAULT_HOTKEY: &str = "Meta+Space";

/// The reason on the card of a launcher of Talk.
pub const LAUNCHER_REASON: &str = "starts KAgent's microphone (Talk): asks every time, only where you are";
/// The reason on the card of a recorder run from the shell.
pub const RECORDER_REASON: &str = "records from the microphone: asks every time, only where you are";
/// The reason on the card of the shell talking to KAgent's own D-Bus names or its tray item.
pub const BUS_REASON: &str = "talks to KAgent's own D-Bus names or its tray (it could press Listen): asks every time, only where you are";
/// What `open` answers for the Talk entry.
pub const OPEN_REFUSED: &str = "not done: KAgent's Talk turns the microphone on, and only the owner starts it (the Listen button, the tray or the hotkey)";

static HOTKEYS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The configured combination (`voice.hotkey`), kept for the `input` tool; the default one is always refused too.
pub fn set_hotkeys(configured: &[String]) {
    *HOTKEYS.lock().unwrap() = configured.to_vec();
}

/// The line is the name of KAgent's Talk in any spelling a launcher takes (`kagent-talk`, `KAgent Talk`, `kagent_talk.desktop`).
fn is_talk_name(text: &str) -> bool {
    text.to_ascii_lowercase().replace([' ', '_'], "-").contains("kagent-talk")
}

/// The card's reason when `command` starts Talk, else none. Read as the text says and as the parsed command says (unquoted and unescaped
/// words, the bodies of `sh -c`, wrappers and path prefixes); a name built at run time is not seen.
pub fn launcher_reason(command: &str) -> Option<String> {
    let lower = command.to_ascii_lowercase();
    let overlay_talk = lower.contains("kagent-overlay") && lower.split_whitespace().any(|w| w.trim_matches(['\'', '"', ';', '&', '|']) == "--talk");
    let parsed = super::programs(command).iter().any(|p| {
        let words = || std::iter::once(p.name.as_str()).chain(std::iter::once(p.written.as_str())).chain(p.args.iter().map(String::as_str));
        words().any(is_talk_name) || (words().any(|w| w.to_ascii_lowercase().contains("kagent-overlay")) && p.args.iter().any(|a| a == "--talk"))
    });
    (is_talk_name(command) || overlay_talk || parsed).then(|| LAUNCHER_REASON.to_string())
}

/// The card's reason when `command` runs a program that records from the microphone, read on the parsed command; else none.
pub fn recorder_reason(command: &str) -> Option<String> {
    super::programs(command).iter().any(is_recorder).then(|| RECORDER_REASON.to_string())
}

fn is_recorder(p: &super::Program) -> bool {
    let args: Vec<String> = p.args.iter().map(|a| a.to_ascii_lowercase()).collect();
    let has = |w: &str| args.iter().any(|a| a == w);
    let name = p.name.to_ascii_lowercase();
    match name.as_str() {
        "pw-record" | "arecord" | "parec" | "parecord" | "rec" | "pw-dump-record" => true,
        "pw-cat" | "pacat" => has("--record") || has("-r") || args.iter().any(|a| a.starts_with("--record=")),
        "ffmpeg" | "avconv" => {
            // `-f pulse|alsa|pipewire` before an `-i`: the input is a capture device.
            let mut fmt = false;
            let mut hit = false;
            let mut it = args.iter();
            while let Some(a) = it.next() {
                if a == "-f" {
                    fmt = it.next().is_some_and(|f| matches!(f.as_str(), "pulse" | "alsa" | "pipewire"));
                } else if a == "-i" {
                    hit |= fmt;
                    fmt = false;
                }
            }
            hit
        }
        "sox" => has("-d") || has("--default-device") || args.windows(2).any(|w| w[0] == "-t" && matches!(w[1].as_str(), "alsa" | "pulseaudio" | "pulse" | "oss")),
        n if n.starts_with("gst-launch") => args.iter().any(|a| ["pulsesrc", "pipewiresrc", "alsasrc", "autoaudiosrc"].iter().any(|s| a.contains(s))),
        _ => false,
    }
}

/// The card's reason when the shell talks to KAgent's own D-Bus names or its tray item; else none.
pub fn bus_reason(command: &str) -> Option<String> {
    super::programs(command)
        .iter()
        .any(|p| {
            matches!(p.name.as_str(), "busctl" | "dbus-send" | "gdbus" | "qdbus" | "qdbus6" | "qdbus-qt5" | "qdbus-qt6")
                && p.args.iter().any(|a| {
                    let a = a.to_ascii_lowercase();
                    a.contains("kagent") || a.contains("statusnotifieritem") || a.contains("dbusmenu")
                })
        })
        .then(|| BUS_REASON.to_string())
}

/// Every reason the shell asks for the microphone's sake: a launcher, a recorder, KAgent's own bus.
pub fn mic_reason(command: &str) -> Option<String> {
    launcher_reason(command).or_else(|| recorder_reason(command)).or_else(|| bus_reason(command))
}

/// What `open` refuses: the target or the app is KAgent's Talk entry.
pub fn open_refusal(target: &str, app: &str) -> Option<&'static str> {
    (is_talk_name(target) || is_talk_name(app)).then_some(OPEN_REFUSED)
}

/// A key as a modifier or key name made comparable: the aliases of one key are one word.
fn key(word: &str) -> String {
    let w = word.trim().to_ascii_lowercase();
    let w = w.trim_end_matches("_l").trim_end_matches("_r");
    match w {
        "meta" | "super" | "win" | "windows" | "cmd" | "command" | "mod4" | "hyper" => "meta",
        "ctrl" | "control" => "ctrl",
        "alt" | "option" | "mod1" => "alt",
        "shift" => "shift",
        other => return other.to_string(),
    }
    .to_string()
}

fn chord(text: &str) -> BTreeSet<String> {
    text.split('+').map(key).filter(|k| !k.is_empty()).collect()
}

/// The refusal when the `keys` text of the `input` tool is a hotkey of Talk: any chord of it (words separated by spaces), or all its pieces
/// together (`super space`).
pub fn key_refusal(keys: &str) -> Option<String> {
    let mut hot: Vec<BTreeSet<String>> = vec![chord(DEFAULT_HOTKEY)];
    hot.extend(HOTKEYS.lock().unwrap().iter().map(|h| chord(h)).filter(|c| !c.is_empty()));
    let chords: Vec<BTreeSet<String>> = keys.split_whitespace().map(chord).collect();
    let pieces: BTreeSet<String> = chords.iter().flatten().cloned().collect();
    hot.iter().any(|h| chords.iter().any(|c| c == h) || pieces == *h).then(|| "not done: that key combination starts KAgent's Talk (the microphone), and only the owner presses it".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_launchers_of_talk_ask() {
        for cmd in [
            "scripts/kagent-overlay.sh --talk",
            "/home/me/KAgent/scripts/kagent-overlay.sh --talk &",
            "bash -c 'kagent-overlay.sh --talk'",
            "kagent-talk",
            "gtk-launch kagent-talk",
            "gtk-launch KAgent-Talk.desktop",
            "xdg-open ~/.local/share/applications/kagent-talk.desktop",
            "gio launch ~/.local/share/applications/kagent-talk.desktop",
            "echo hi; kagent-talk",
        ] {
            assert_eq!(launcher_reason(cmd).as_deref(), Some(LAUNCHER_REASON), "{cmd}");
        }
        for ok in ["scripts/kagent-overlay.sh", "scripts/kagent-overlay.sh --toggle", "ls ~/.local/share/applications", "gtk-launch firefox", "echo talk"] {
            assert_eq!(launcher_reason(ok), None, "{ok}");
        }
    }

    #[test]
    fn a_recorder_run_from_the_shell_is_a_reason_in_every_spelling() {
        for cmd in [
            "pw-record /tmp/a.wav",
            "pw-record --rate 16000 /tmp/a.wav &",
            "/usr/bin/pw-record x.wav",
            "pw-cat --record x.wav",
            "pw-cat -r x.wav",
            "arecord -d 5 x.wav",
            "parec > x.raw",
            "parecord x.wav",
            "pacat --record > x",
            "pacat -r > x",
            "ffmpeg -f pulse -i default x.wav",
            "ffmpeg -y -f alsa -i hw:0 x.wav",
            "avconv -f pipewire -i x out.wav",
            "rec x.wav",
            "sox -d x.wav",
            "sox -t alsa default x.wav",
            "gst-launch-1.0 pulsesrc ! wavenc ! filesink location=x.wav",
            "gst-launch-1.0 -e autoaudiosrc ! fakesink",
            "sh -c 'pw-record x.wav'",
            "env A=1 nice pw-record x.wav",
            "bash -c \"arecord -f cd x.wav\"",
            "echo hi && timeout 5 parec > /dev/null",
            "'pw-record' x.wav",
            "pw\\-record x.wav",
        ] {
            assert_eq!(recorder_reason(cmd).as_deref(), Some(RECORDER_REASON), "{cmd}");
            assert!(mic_reason(cmd).is_some(), "{cmd}");
        }
        for ok in ["pw-cat --playback x.wav", "pacat --playback x", "ffmpeg -i in.wav out.mp3", "ffmpeg -f s16le -i - out.wav", "sox in.wav out.wav", "aplay x.wav", "echo pw-record", "pw-dump", "gst-launch-1.0 videotestsrc ! fakesink"] {
            assert_eq!(recorder_reason(ok), None, "{ok}");
        }
    }

    #[test]
    fn the_shell_talking_to_kagents_bus_or_tray_is_a_reason() {
        for cmd in [
            "busctl --user call org.kagent.KRunner /x org.kagent.KRunner Run s hi",
            "dbus-send --session --dest=org.kagent.KRunner /x org.kagent.KRunner.Run string:hi",
            "busctl --user call org.kde.StatusNotifierItem-123-1 /MenuBar com.canonical.dbusmenu Event isvu 5 clicked s 0",
            "qdbus org.kde.StatusNotifierItem-1-1 /MenuBar com.canonical.dbusmenu.Event 5 clicked 0 0",
            "gdbus call --session --dest org.kagent.KRunner --object-path /x --method org.kagent.KRunner.Run hi",
            "sh -c 'busctl --user introspect org.kagent.KRunner /'",
        ] {
            assert_eq!(bus_reason(cmd).as_deref(), Some(BUS_REASON), "{cmd}");
        }
        for ok in ["busctl --user list", "dbus-send --session --dest=org.freedesktop.Notifications /x y", "echo busctl org.kagent"] {
            assert_eq!(bus_reason(ok), None, "{ok}");
        }
    }

    #[test]
    fn the_parsed_command_catches_escapes_and_quotes_of_a_launcher() {
        for cmd in ["kagent\\-talk", "gtk-launch 'kagent-talk'", "gtk-launch kagent\\-talk.desktop", "scripts/kagent-overlay.sh '--talk'", "scripts/kagent-overlay.sh --ta''lk", "sh -c \"gtk-launch kagent-talk\""] {
            assert!(launcher_reason(cmd).is_some(), "{cmd}");
        }
    }

    #[test]
    fn open_refuses_the_talk_entry_in_every_spelling() {
        assert!(open_refusal("", "KAgent Talk").is_some());
        assert!(open_refusal("", "kagent-talk").is_some());
        assert!(open_refusal("/home/me/.local/share/applications/kagent-talk.desktop", "").is_some());
        assert!(open_refusal("", "kagent_talk.desktop").is_some());
        assert!(open_refusal("https://example.com", "firefox").is_none());
        assert!(open_refusal("", "KAgent").is_none(), "the window itself is not Talk");
    }

    #[test]
    fn the_hotkey_is_refused_in_any_spelling_and_order() {
        set_hotkeys(&["Ctrl+Alt+K".to_string()]);
        for k in ["super+space", "Meta+Space", "space+Super_L", "Win+space", "ctrl+alt+k", "Control+Alt_L+K", "super space", "ctrl alt k", "a super+space b"] {
            assert!(key_refusal(k).is_some(), "{k}");
        }
        for ok in ["ctrl+c", "Return", "super", "space", "alt+Tab", "ctrl+alt+Delete", "super+a space"] {
            assert!(key_refusal(ok).is_none(), "{ok}");
        }
        set_hotkeys(&[]);
        assert!(key_refusal("ctrl+alt+k").is_none(), "no longer configured");
        assert!(key_refusal("super+space").is_some(), "the default stays refused");
    }
}
