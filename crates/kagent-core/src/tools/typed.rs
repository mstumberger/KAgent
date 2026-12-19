//! Text typed in pieces (tools.md section 5; security review 2 of #309, security work): `terminal` send and the `input` tool's `type`
//! with no Enter leave text on the line, and a later Enter runs all of it. The text sent without Enter is kept per target and the
//! joined text is checked when Enter is sent, the same check as the shell's (`shell_ask`). Bounded: the newest `MAX_CHARS` are kept;
//! cleared on Enter, on a key that clears the line and at the end of the session's turn. Not caught: a command typed one key at a
//! time through `key` actions (each key is a key name, not text).

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use serde_json::Value;

/// At most this much text waits per target.
pub const MAX_CHARS: usize = 4096;

struct Waiting {
    session: String,
    text: String,
}

static WAITING: LazyLock<Mutex<HashMap<String, Waiting>>> = LazyLock::new(Default::default);

/// Characters that clear what is typed on the line: ctrl+c, ctrl+d, ctrl+u, escape.
fn clears_line(text: &str) -> bool {
    text.contains(['\u{3}', '\u{4}', '\u{15}', '\u{1b}'])
}

/// The text waiting on `target`'s line.
pub fn waiting(target: &str) -> String {
    WAITING.lock().unwrap().get(target).map(|w| w.text.clone()).unwrap_or_default()
}

/// What runs when `text` is sent to `target`: with Enter (or a newline in it) the waiting text and `text` together, else `text` alone.
pub fn runs(target: &str, text: &str, enter: bool) -> String {
    if enter || text.contains(['\n', '\r']) {
        format!("{}{text}", waiting(target))
    } else {
        text.to_string()
    }
}

/// `text` was sent to `target` by `session`, with or without Enter.
pub fn sent(session: &str, target: &str, text: &str, enter: bool) {
    let mut all = WAITING.lock().unwrap();
    if clears_line(text) || enter {
        all.remove(target);
        return;
    }
    let tail = text.rsplit(['\n', '\r']).next().unwrap_or("");
    let ran = tail.len() != text.len();
    let w = all.entry(target.to_string()).or_insert_with(|| Waiting { session: session.to_string(), text: String::new() });
    if ran {
        w.text.clear();
    }
    w.text.push_str(tail);
    w.session = session.to_string();
    let n = w.text.chars().count();
    if n > MAX_CHARS {
        w.text = w.text.chars().skip(n - MAX_CHARS).collect();
    }
    if w.text.is_empty() {
        all.remove(target);
    }
}

/// The turn of `session` ended: what it left waiting is forgotten.
pub fn forget_session(session: &str) {
    WAITING.lock().unwrap().retain(|_, w| w.session != session);
}

/// Mark `a` as asking every time when what `text` runs on `target` installs software or searches the whole disk.
pub fn check(a: &mut crate::tool::CallAssessment, target: &str, text: &str, enter: bool) {
    if let Some(why) = super::shell_ask::asks_every_time(&runs(target, text, enter), None, None) {
        super::shell_ask::ask_every_time(a, why);
    }
}

fn s<'a>(input: &'a Value, k: &str) -> &'a str {
    input.get(k).and_then(Value::as_str).unwrap_or("")
}

/// The target of an `input` call: its window, or the focused one.
fn input_target(input: &Value) -> String {
    format!("input:{}", s(input, "window").trim())
}

/// Keys that press Enter, and keys that clear the line.
fn key_names(input: &Value) -> (bool, bool) {
    let keys = s(input, "keys").to_lowercase();
    let names: Vec<&str> = keys.split([' ', ',']).filter(|k| !k.is_empty()).collect();
    let enter = names.iter().any(|k| matches!(*k, "return" | "enter" | "kp_enter"));
    let clear = names.iter().any(|k| matches!(*k, "ctrl+c" | "ctrl+d" | "ctrl+u" | "escape" | "esc"));
    (enter, clear)
}

/// The `input` tool's check: `type` is checked as typed text (security review 2 of #309, the same as `terminal`), a key that
/// presses Enter runs what waits on the line.
pub fn check_input(a: &mut crate::tool::CallAssessment, input: &Value) {
    match s(input, "action") {
        "type" => check(a, &input_target(input), s(input, "text"), false),
        "key" if key_names(input).0 => check(a, &input_target(input), "", true),
        _ => {}
    }
}

/// An `input` call of `session` is made: the text it leaves on the line, or the line it runs or clears.
pub fn input_sent(session: &str, input: &Value) {
    match s(input, "action") {
        "type" => sent(session, &input_target(input), s(input, "text"), false),
        "key" => {
            let (enter, clear) = key_names(input);
            if enter || clear {
                sent(session, &input_target(input), "", true);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blank() -> crate::tool::CallAssessment {
        let c = crate::tool::ToolContract::read_only("t", "t", serde_json::json!({}));
        crate::tool::CallAssessment::from_contract(&c, "t".into(), "t".into())
    }

    #[test]
    fn pieces_typed_without_enter_are_checked_together_when_enter_is_sent() {
        let t = "terminal:typed-test-1";
        sent("s", t, "apt ins", false);
        sent("s", t, "tall carla", false);
        assert_eq!(runs(t, "", true), "apt install carla");
        assert_eq!(runs(t, " -y", false), " -y", "without Enter only the text itself");
        let mut a = blank();
        check(&mut a, t, "", true);
        assert!(a.full_asks && a.ask_reason.as_deref().unwrap_or("").contains("carla"), "{a:?}");
        sent("s", t, "", true);
        assert_eq!(waiting(t), "", "Enter clears it");
        sent("s", t, "apt install x", false);
        sent("s", t, "\u{3}", false);
        assert_eq!(waiting(t), "", "ctrl+c clears the line");
        sent("s", t, "echo a\napt inst", false);
        assert_eq!(waiting(t), "apt inst", "what a newline ran is gone");
        sent("s", t, &"x".repeat(MAX_CHARS + 10), false);
        assert_eq!(waiting(t).chars().count(), MAX_CHARS, "bounded");
        forget_session("s");
        assert_eq!(waiting(t), "", "the turn ended");
    }

    #[test]
    fn the_input_tools_typing_and_its_enter_key_are_checked() {
        let typed = serde_json::json!({"action": "type", "window": "typed-test-2", "text": "pip install --user x"});
        let mut a = blank();
        check_input(&mut a, &typed);
        assert!(a.full_asks, "{a:?}");
        let piece = serde_json::json!({"action": "type", "window": "typed-test-3", "text": "flatpak install flathub org.x"});
        input_sent("s3", &serde_json::json!({"action": "type", "window": "typed-test-3", "text": "cd /tmp"}));
        input_sent("s3", &serde_json::json!({"action": "key", "window": "typed-test-3", "keys": "ctrl+u"}));
        let mut b = blank();
        check_input(&mut b, &piece);
        assert!(b.full_asks, "typing it is checked: {b:?}");
        input_sent("s3", &serde_json::json!({"action": "type", "window": "typed-test-3", "text": "snap install y"}));
        let mut c = blank();
        check_input(&mut c, &serde_json::json!({"action": "key", "window": "typed-test-3", "keys": "Return"}));
        assert!(c.full_asks, "Enter runs what waits: {c:?}");
        forget_session("s3");
    }
}
