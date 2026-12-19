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

/// The card's reason when `command` starts Talk, else none. The text is read as it stands: a name built at run time is not seen.
pub fn launcher_reason(command: &str) -> Option<String> {
    let lower = command.to_ascii_lowercase();
    let overlay_talk = lower.contains("kagent-overlay") && lower.split_whitespace().any(|w| w.trim_matches(['\'', '"', ';', '&', '|']) == "--talk");
    (is_talk_name(command) || overlay_talk).then(|| LAUNCHER_REASON.to_string())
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
