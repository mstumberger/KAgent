//! Old tool payloads are shortened in a request (context.md section 4.3): the stored session keeps them whole, a model request
//! carries the start of a long old result or a long old call input and a line that says how much is left out. The line between
//! old and recent moves in steps, so the start of the request stays the same over several requests (a provider's prompt cache).

use serde_json::Value;

use crate::protocol::{Message, Role};
use crate::util::truncate_str;

/// The last messages of a request that are never shortened.
pub const KEEP_RECENT: usize = 30;
/// The line between old and recent moves by this many messages at a time.
pub const STEP: usize = 10;
/// A payload longer than this (bytes) is shortened when it is old.
pub const LONG: usize = 2_000;
/// What is kept of a shortened payload (bytes, cut at a character boundary).
pub const KEPT: usize = 600;

/// The index of the first message that is not old, in a request of `len` messages whose first `head` are kept whole (the summary).
pub fn old_before(len: usize, head: usize) -> usize {
    let body = len.saturating_sub(head);
    if body <= KEEP_RECENT {
        return head.min(len);
    }
    head + (body - KEEP_RECENT) / STEP * STEP
}

/// Shorten the long payloads of the old messages of a request: tool results that are not errors, and the strings in the inputs
/// of the assistant's tool calls. The owner's messages, notes, the assistant's text, reasoning and images are left alone.
/// Returns the characters left out.
pub fn shorten_old_payloads(messages: &mut [Message], head: usize) -> usize {
    shorten_reporting(messages, head).iter().map(|(_, left)| left).sum()
}

/// `shorten_old_payloads` that says what it cut: for each shortened payload, the message's place and the characters left out.
pub fn shorten_reporting(messages: &mut [Message], head: usize) -> Vec<(usize, usize)> {
    let end = old_before(messages.len(), head);
    let mut cut = Vec::new();
    for (i, m) in messages.iter_mut().enumerate().take(end).skip(head) {
        match m.role {
            Role::Tool if !m.is_error && m.content.len() > LONG => {
                let kept = truncate_str(&m.content, KEPT);
                let left = m.content[kept.len()..].chars().count();
                cut.push((i, left));
                m.content = format!("{kept}\n[... {left} more characters of this old result are left out: run the tool again if you need them]");
            }
            Role::Assistant => {
                for call in &mut m.tool_calls {
                    let left = shorten_strings(&mut call.input);
                    if left > 0 {
                        cut.push((i, left));
                    }
                }
            }
            _ => {}
        }
    }
    cut
}

/// Every string over `LONG` in `value`, at any depth, cut to `KEPT` with a line; the characters left out.
fn shorten_strings(value: &mut Value) -> usize {
    match value {
        Value::String(s) if s.len() > LONG => {
            let kept = truncate_str(s, KEPT);
            let left = s[kept.len()..].chars().count();
            *s = format!("{kept} [... {left} more characters left out]");
            left
        }
        Value::Array(items) => items.iter_mut().map(shorten_strings).sum(),
        Value::Object(map) => map.values_mut().map(shorten_strings).sum(),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::ToolCall;
    use serde_json::json;

    /// `n` exchanges: an assistant call with a long input, then its long result.
    fn exchanges(n: usize) -> Vec<Message> {
        let mut v = Vec::new();
        for i in 0..n {
            let call = ToolCall { id: format!("c{i}"), name: "shell".into(), input: json!({"command": format!("cat > f{i} <<'EOF'\n{}\nEOF", "x".repeat(3_000)), "cwd": "/tmp"}) };
            v.push(Message::assistant("", vec![call.clone()]));
            v.push(Message::tool_result(&call, "r".repeat(5_000), false));
        }
        v
    }

    #[test]
    fn the_line_keeps_the_last_thirty_and_moves_in_steps_of_ten() {
        assert_eq!(old_before(30, 0), 0, "thirty messages are all recent");
        assert_eq!(old_before(39, 0), 0, "nine over: the line has not moved yet");
        assert_eq!(old_before(40, 0), 10);
        assert_eq!(old_before(49, 0), 10, "the same line for the requests in between: the start of the request does not change");
        assert_eq!(old_before(50, 0), 20);
        assert_eq!(old_before(41, 1), 11, "the summary in front is not counted and never shortened");
        assert_eq!(old_before(0, 1), 0);
    }

    #[test]
    fn old_payloads_are_shortened_and_recent_ones_and_other_messages_are_not() {
        let mut messages = vec![Message::user(format!("the owner's long message {}", "o".repeat(5_000)))];
        messages.extend(exchanges(25));
        let mut error = Message::tool_result(&ToolCall { id: "e".into(), name: "shell".into(), input: json!({}) }, "E".repeat(5_000), true);
        error.tool_call_id = Some("c0".into());
        messages.insert(3, error);
        let stored = messages.clone();
        let saved = shorten_old_payloads(&mut messages, 0);
        let end = old_before(messages.len(), 0);
        assert_eq!(end, 20, "52 messages: the first 20 are old");
        assert!(saved > 0);
        assert_eq!(messages[0], stored[0], "the owner's words are never shortened");
        assert_eq!(messages[3], stored[3], "an error result is kept whole");
        let result = &messages[2];
        assert!(result.content.starts_with(&"r".repeat(KEPT)) && result.content.ends_with("[... 4400 more characters of this old result are left out: run the tool again if you need them]"), "{}", &result.content[KEPT..]);
        let input = messages[1].tool_calls[0].input["command"].as_str().unwrap();
        assert!(input.len() < 700 && input.ends_with("more characters left out]"), "{input}");
        assert_eq!(messages[1].tool_calls[0].input["cwd"], "/tmp", "a short string stays");
        assert_eq!(&messages[end..], &stored[end..], "the recent messages are as they were");
    }

    #[test]
    fn a_cut_never_splits_a_character() {
        let call = ToolCall { id: "c".into(), name: "read_file".into(), input: json!({}) };
        let mut messages = vec![Message::tool_result(&call, "ž".repeat(3_000), false)];
        messages.extend(exchanges(20));
        shorten_old_payloads(&mut messages, 0);
        assert!(messages[0].content.starts_with(&"ž".repeat(KEPT / 2)) && messages[0].content.contains("[... 2700 more characters"), "{}", &messages[0].content[..20]);
    }
}
