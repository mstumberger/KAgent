//! Input programs through the shell (time-tracker.md section 13.7.1): `xdotool`, `ydotool`, `kdotool` with a click or a key, and `wtype`,
//! `dotool`, `dotoolc` (which do nothing but type) are refused on the parsed command line. The `input` tool makes the same input and checks
//! where it lands; the shell cannot. A guard against the obvious path: a script, or another program that makes input, is not seen.

use super::programs::programs;

/// What the shell answers.
pub const REFUSED: &str = "not done: use the `input` tool, which checks where the input lands (the shell does not click or type on the desktop)";

/// The words of xdotool, ydotool and kdotool that make a click or a key.
const VERBS: [&str; 7] = ["click", "key", "keydown", "keyup", "type", "mousedown", "mouseup"];

/// The refusal of a shell line that runs an input program to click or type, or none.
pub fn shell_sends_input(cmd: &str) -> Option<&'static str> {
    programs(cmd)
        .iter()
        .any(|p| match p.name.as_str() {
            "xdotool" | "ydotool" | "kdotool" => p.args.iter().any(|a| VERBS.contains(&a.to_ascii_lowercase().as_str())),
            "wtype" | "dotool" | "dotoolc" => true,
            _ => false,
        })
        .then_some(REFUSED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_programs_that_click_or_type_are_refused_in_the_shell() {
        for bad in [
            "xdotool key Return",
            "xdotool mousemove 10 20 click 1",
            "xdotool search --name KAgent windowactivate --sync key --clearmodifiers alt+Tab",
            "DISPLAY=:0 xdotool type hello",
            "ydotool key 28:1 28:0",
            "ydotool click 0xC0",
            "kdotool search KAgent windowactivate && xdotool keydown Return",
            "wtype hello",
            "echo 'key enter' | dotool",
            "sudo sh -c 'xdotool mouseup 1'",
            "/usr/bin/xdotool KEY Return",
        ] {
            assert_eq!(shell_sends_input(bad), Some(REFUSED), "{bad}");
        }
        for ok in ["xdotool getactivewindow getwindowname", "xdotool search --name Firefox", "ydotool --help", "kdotool search KAgent", "echo key", "git log"] {
            assert_eq!(shell_sends_input(ok), None, "{ok}");
        }
    }
}
