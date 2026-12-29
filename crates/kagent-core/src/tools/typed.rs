//! Text typed in pieces (tools.md section 5; security reviews 2 and 3 of #309, security work): `terminal` send and the `input` tool's
//! `type` with no Enter leave text on the line, and a later Enter runs all of it. The text sent without Enter is kept per resolved
//! target, and the joined text is checked when Enter is sent, with the same checks as the shell's (`shell_ask`) and the destructive
//! check. A target is resolved when the terminal tab its words name was found (`resolve`, from `prime`); a target that is not (a
//! window of `input`, a tab not found) cannot be told apart from the others, so its Enter joins all the waiting text, and an Enter on a
//! resolved tab joins that tab's text and the unresolved text. The assessment of a call does not know its conversation, so the text
//! is not kept per conversation: any conversation's pieces are joined (more cards, never fewer). Kept across turns until Enter or a key
//! that clears the line; bounded (`MAX_CHARS` per target, `MAX_TARGETS` targets, the oldest dropped). Not caught: a command typed one
//! key at a time through `key` actions (each key is a key name, not text).

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use serde_json::Value;

/// At most this much text waits per target.
pub const MAX_CHARS: usize = 4096;
/// At most this many targets wait (the oldest is dropped).
const MAX_TARGETS: usize = 64;

/// What waits: the targets in the order they were first typed into, each with its text. A key is `id:<id>` for a resolved target,
/// `?<tool>:<words>` for one that is not.
#[derive(Default)]
struct Waiting {
    targets: Vec<(String, String)>,
    /// The tab each terminal target's words were last resolved to (`prime`).
    resolved: HashMap<String, String>,
}

static WAITING: LazyLock<Mutex<Waiting>> = LazyLock::new(Default::default);

/// Characters that clear what is typed on the line: ctrl+c, ctrl+d, ctrl+u, escape.
fn clears_line(text: &str) -> bool {
    text.contains(['\u{3}', '\u{4}', '\u{15}', '\u{1b}'])
}

/// The words `words` of a terminal call were resolved to the tab `id`.
pub fn resolve(words: &str, id: &str) {
    let mut w = WAITING.lock().unwrap();
    if w.resolved.len() > 256 {
        w.resolved.clear();
    }
    w.resolved.insert(words.to_string(), id.to_string());
}

/// The key of a target: `tool` (`terminal`, `input`) and the words the call used.
pub fn key(tool: &str, words: &str) -> String {
    match (tool == "terminal").then(|| WAITING.lock().unwrap().resolved.get(words).cloned()).flatten() {
        Some(id) => format!("id:{id}"),
        None => format!("?{tool}:{words}"),
    }
}

/// The keys an Enter on `key` runs: the target's own and every unresolved one, or every one when `key` is not resolved.
fn joins(key: &str, other: &str) -> bool {
    other == key || other.starts_with('?') || key.starts_with('?')
}

/// The text waiting on exactly `key`.
pub fn waiting(key: &str) -> String {
    WAITING.lock().unwrap().targets.iter().find(|(k, _)| k == key).map(|(_, t)| t.clone()).unwrap_or_default()
}

/// What may run when `text` is sent to `key`: with Enter (or a newline in it) each waiting target an Enter there joins as a line of its
/// own, `text` after `key`'s own, else `text` alone.
pub fn runs(key: &str, text: &str, enter: bool) -> String {
    if !(enter || text.contains(['\n', '\r'])) {
        return text.to_string();
    }
    let w = WAITING.lock().unwrap();
    let mut lines: Vec<String> = w.targets.iter().filter(|(k, _)| joins(key, k)).map(|(k, t)| if k == key { format!("{t}{text}") } else { t.clone() }).collect();
    if !w.targets.iter().any(|(k, _)| k == key) {
        lines.push(text.to_string());
    }
    lines.join("\n")
}

/// The same pieces run together with no line between them: an unresolved target may be the same line as another (two names of one
/// window), so both readings are checked.
fn run_together(key: &str, text: &str, enter: bool) -> String {
    runs(key, text, enter).replace('\n', "")
}

/// `text` was sent to `key`, with or without Enter.
pub fn sent(key: &str, text: &str, enter: bool) {
    let mut w = WAITING.lock().unwrap();
    let targets = &mut w.targets;
    let tail = text.rsplit(['\n', '\r']).next().unwrap_or("");
    if clears_line(text) || enter || tail.len() != text.len() {
        // The line ran or was cleared: what an Enter there would have run is gone.
        targets.retain(|(k, _)| !joins(key, k));
    }
    if !(clears_line(text) || enter) && !tail.is_empty() {
        let i = match targets.iter().position(|(k, _)| k == key) {
            Some(i) => i,
            None => {
                if targets.len() >= MAX_TARGETS {
                    targets.remove(0);
                }
                targets.push((key.to_string(), String::new()));
                targets.len() - 1
            }
        };
        let t = &mut targets[i].1;
        t.push_str(tail);
        let n = t.chars().count();
        if n > MAX_CHARS {
            *t = t.chars().skip(n - MAX_CHARS).collect();
        }
    }
}

/// Mark `a` as asking every time when what `text` runs on `key` installs software, searches the whole disk or feeds a shell text that
/// cannot be read first, and as destructive when that text looks destructive (security review 3).
pub fn check(a: &mut crate::tool::CallAssessment, key: &str, text: &str, enter: bool) {
    let readings = [runs(key, text, enter), run_together(key, text, enter)];
    if let Some(why) = readings.iter().find_map(|line| super::shell_ask::asks_every_time(line, None, None)) {
        super::shell_ask::ask_every_time(a, why);
        if readings.iter().any(|line| crate::safety::talk::mic_reason(line).is_some()) {
            a.owner_only = true;
        }
    }
    // A cluster command, in a terminal by the alias `k` too (kubernetes.md section 8).
    let cluster = if key.starts_with("?input:") { |line: &str| crate::safety::cluster::reason(line, None) } else { crate::safety::cluster::typed_reason };
    if let Some(why) = readings.iter().find_map(|line| cluster(line)) {
        if !a.full_asks {
            super::shell_ask::ask_every_time(a, why);
        }
        super::shell_ask::only_attended(a);
    }
    // Refused in every mode, as from the shell (token-guard.md section 2).
    a.refuse = refusal(key, text, enter);
    // What it destroys, and a write into KAgent's own folders (its settings, the conversations of `<data>/sessions`, whose stored note
    // would come back marked): asks in every mode, as from the shell (security review 3, S7 iv).
    for line in &readings {
        // A sentence first: its first word is no program, so nothing in it is an argument of one.
        if !a.destructive && is_prose(line) {
            if let Some(why) = crate::safety::mentions_danger(line) {
                *a = a.clone().destructive(format!("types a text that speaks of something that can lose data ({why})"));
            }
        }
        if !a.destructive {
            super::shell::judge(a, line, None);
        }
    }
    if readings.iter().any(|line| crate::agent::hooks::protect::instructions::skill_command(line, None)) {
        a.widens = true;
    }
}

/// Why typing `text` into `key` is refused: what it runs there, with the pieces typed before, reads a credential or calls KAgent's API.
pub fn refusal(key: &str, text: &str, enter: bool) -> Option<String> {
    let of = |line: &str| crate::agent::hooks::protect::refusal(line, None);
    of(text).or_else(|| {
        let joined = [runs(key, text, enter), run_together(key, text, enter)].iter().find_map(|line| of(line))?;
        Some(format!("{joined} The text typed before is still on the line: clear it with ctrl+u."))
    })
}

/// A sentence rather than a command: its first word is no program of this machine and nothing of the shell's own.
fn is_prose(line: &str) -> bool {
    const BUILTINS: &[&str] = &["cd", "echo", "export", "set", "source", ".", "alias", "eval", "exec", "if", "for", "while", "until", "case", "{", "!", "[", "[[", "trap", "type", "read", "function", "time"];
    let Some(first) = line.split_whitespace().next() else { return false };
    let word = first.trim_start_matches('(');
    !(word.contains('/') || word.contains('=') || BUILTINS.contains(&word) || super::exec::which(word))
}

/// The refusal of an `input` call, checked again when it runs.
pub fn input_refusal(input: &Value) -> Option<String> {
    match s(input, "action") {
        "type" => refusal(&input_key(input), s(input, "text"), input.get("enter").and_then(Value::as_bool).unwrap_or(false)),
        "key" if key_names(input).0 => refusal(&input_key(input), "", true),
        _ => None,
    }
}

fn s<'a>(input: &'a Value, k: &str) -> &'a str {
    input.get(k).and_then(Value::as_str).unwrap_or("")
}

/// The key of an `input` call: its window, or the focused one; never resolved.
fn input_key(input: &Value) -> String {
    key("input", s(input, "window").trim())
}

/// Keys that press Enter, and keys that clear the line.
fn key_names(input: &Value) -> (bool, bool) {
    let keys = s(input, "keys").to_lowercase();
    let names: Vec<&str> = keys.split([' ', ',']).filter(|k| !k.is_empty()).collect();
    let enter = names.iter().any(|k| matches!(*k, "return" | "enter" | "kp_enter"));
    let clear = names.iter().any(|k| matches!(*k, "ctrl+c" | "ctrl+d" | "ctrl+u" | "escape" | "esc"));
    (enter, clear)
}

/// The `input` tool's check: `type` is checked as typed text (the same as `terminal`), a key that presses Enter runs what waits.
pub fn check_input(a: &mut crate::tool::CallAssessment, input: &Value) {
    match s(input, "action") {
        "type" => check(a, &input_key(input), s(input, "text"), false),
        "key" if key_names(input).0 => check(a, &input_key(input), "", true),
        _ => {}
    }
}

/// An `input` call is made: the text it leaves on the line, or the line it runs or clears.
pub fn input_sent(input: &Value) {
    match s(input, "action") {
        "type" => sent(&input_key(input), s(input, "text"), false),
        "key" => {
            let (enter, clear) = key_names(input);
            if enter || clear {
                sent(&input_key(input), "", true);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
#[path = "typed_tests.rs"]
mod tests;
