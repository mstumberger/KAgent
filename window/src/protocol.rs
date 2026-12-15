//! What the daemon writes to the host's standard input, one JSON object per line (shell.md section 10.11). The first line
//! opens the window: it carries the address with the one-time ticket, which is why it never travels on the command line
//! or in the environment (token-guard.md section 4.1). Pure, tested.

use serde::Deserialize;

/// The longest line the host reads; a longer one is refused (the daemon's lines are a few hundred bytes).
pub const MAX_LINE: usize = 16 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// The widget: small, above every window, on every desktop, out of the taskbar.
    Compact,
    /// The main window.
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Geom {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "cmd", rename_all = "camelCase")]
pub enum Command {
    /// The first line, and only the first: the page's address (with `#ticket=`), the mode, the place, the profile folder.
    Open {
        url: String,
        mode: Mode,
        #[serde(default)]
        place: Option<Geom>,
        #[serde(rename = "dataDir")]
        data_dir: String,
    },
    /// Put the window into a mode (and a place); a hidden window stays hidden.
    Mode {
        mode: Mode,
        #[serde(default)]
        place: Option<Geom>,
    },
    /// Make the window visible (the page has painted, or the daemon's timeout ran out).
    Show,
    /// Hide the window; the page and a voice session in it live on.
    Hide,
    /// End the host.
    Quit,
}

/// One line from the daemon. Errors never quote the line: the first one holds the ticket.
pub fn parse_line(line: &str) -> Result<Command, String> {
    if line.len() > MAX_LINE {
        return Err(format!("a line of {} bytes is longer than {MAX_LINE}", line.len()));
    }
    serde_json::from_str(line.trim()).map_err(|e| format!("not a command (column {})", e.column()))
}

/// What a mode asks of the window (pure, tested).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Traits {
    pub size: (u32, u32),
    pub min: (u32, u32),
    pub on_top: bool,
    pub skip_taskbar: bool,
    pub all_workspaces: bool,
}

pub fn traits(mode: Mode) -> Traits {
    match mode {
        Mode::Compact => Traits { size: (340, 460), min: (240, 280), on_top: true, skip_taskbar: true, all_workspaces: true },
        Mode::Full => Traits { size: (1200, 820), min: (560, 400), on_top: false, skip_taskbar: false, all_workspaces: false },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_open_line_carries_the_address_mode_place_and_profile() {
        let c = parse_line(r#"{"cmd":"open","url":"http://127.0.0.1:7878/?app&compact#ticket=ab","mode":"compact","place":{"x":1,"y":2,"w":340,"h":460},"dataDir":"/d/window-profile"}"#).unwrap();
        assert_eq!(
            c,
            Command::Open { url: "http://127.0.0.1:7878/?app&compact#ticket=ab".into(), mode: Mode::Compact, place: Some(Geom { x: 1, y: 2, w: 340, h: 460 }), data_dir: "/d/window-profile".into() }
        );
        assert_eq!(parse_line(r#"{"cmd":"mode","mode":"full"}"#).unwrap(), Command::Mode { mode: Mode::Full, place: None });
        assert_eq!(parse_line(r#"{"cmd":"show"}"#).unwrap(), Command::Show);
        assert_eq!(parse_line(r#"{"cmd":"hide"}"#).unwrap(), Command::Hide);
        assert_eq!(parse_line("{\"cmd\":\"quit\"}\n").unwrap(), Command::Quit);
    }

    #[test]
    fn a_bad_line_is_refused_without_quoting_it() {
        let secret = "0123456789abcdef0123456789abcdef";
        for line in [format!(r#"{{"cmd":"open","url":"http://x/#ticket={secret}"}}"#), format!(r#"{{"cmd":"eval","js":"{secret}"}}"#), secret.to_string()] {
            let e = parse_line(&line).unwrap_err();
            assert!(!e.contains(secret), "{e}");
        }
        assert!(parse_line(&"x".repeat(MAX_LINE + 1)).unwrap_err().contains("longer"));
        assert!(parse_line(r#"{"cmd":"mode","mode":"hidden"}"#).is_err(), "hidden is the hide command, not a mode");
        assert!(parse_line(r#"{"cmd":"mode","mode":"full","place":{"x":1,"y":2,"w":3,"h":4,"z":5}}"#).is_err(), "a typo in a place fails loudly");
    }

    #[test]
    fn the_widget_stays_above_and_out_of_the_taskbar_and_the_main_window_does_not() {
        let w = traits(Mode::Compact);
        assert_eq!((w.size, w.on_top, w.skip_taskbar, w.all_workspaces), ((340, 460), true, true, true));
        let f = traits(Mode::Full);
        assert_eq!((f.size, f.min, f.on_top, f.skip_taskbar, f.all_workspaces), ((1200, 820), (560, 400), false, false, false));
    }
}
