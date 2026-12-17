//! The excerpt a review run gets (factory.md section 9.3): one line per message with its number, the audit lines after the message they
//! belong to, redacted before it is cut, at most `CAP` characters. The messages the signals name are kept first when it is longer.

use std::collections::{BTreeMap, BTreeSet};

use kagent_core::protocol::{Message, Role, Via};

use super::detect::Signal;
use super::source::Source;

/// The excerpt is at most this long.
pub const CAP: usize = 9_000;
/// Each message is cut to this.
pub const MESSAGE_CHARS: usize = 600;

pub type Redact<'a> = &'a dyn Fn(&str) -> String;

/// The excerpt, and the text of each message as it was given (what a quote of the run is checked against).
#[derive(Debug, Clone, Default)]
pub struct Excerpt {
    pub text: String,
    pub given: BTreeMap<usize, String>,
}

fn who(m: &Message) -> String {
    match (m.role, m.via) {
        (Role::User, Via::Voice) => "owner, speech-to-text".into(),
        (Role::User, Via::Text) => "owner, typed".into(),
        (Role::User, Via::Telegram) => "owner, telegram".into(),
        (Role::User, Via::Agent) => "report of a subagent".into(),
        (Role::User, Via::Note) => "note of KAgent".into(),
        (Role::User, Via::Task) => "prompt of a task".into(),
        (Role::User, Via::Watch) => "screen watch".into(),
        (Role::Assistant, _) => "assistant".into(),
        (Role::Tool, _) => format!("result {}{}", m.tool_name.as_deref().unwrap_or("?"), if m.is_error { ", error" } else { "" }),
    }
}

/// Redacted, white space as single spaces, cut.
fn clean(text: &str, redact: Redact) -> String {
    // A fence inside cannot close the job's fence; the text a quote is checked against is the text the run saw.
    let red = redact(text).replace("```", "'''");
    let flat = red.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= MESSAGE_CHARS {
        return flat;
    }
    let mut out: String = flat.chars().take(MESSAGE_CHARS).collect();
    out.push_str(" (cut)");
    out
}

/// The lines of message `n` and the text of it that a quote may come from.
fn block(src: &Source, n: usize, m: &Message, redact: Redact) -> (String, String) {
    let mut lines = Vec::new();
    let mut given = Vec::new();
    if !m.content.trim().is_empty() || m.role != Role::Assistant {
        let body = clean(&m.content, redact);
        lines.push(format!("[#{n} {}] {body}", who(m)));
        given.push(body);
    }
    for c in &m.tool_calls {
        let body = clean(&c.input.to_string(), redact);
        lines.push(format!("[#{n} call {}] {body}", c.name));
        given.push(body);
        for a in src.audit.iter().filter(|a| a.call_id == c.id) {
            let line = if a.kind == "approval" {
                format!("[audit] approval {} \"{}\": {} by {}", a.tool, clean(&a.summary, redact), a.decision, a.via)
            } else {
                format!("[audit] call {}: {}", a.tool, a.status)
            };
            lines.push(line);
        }
    }
    (lines.join("\n"), given.join(" "))
}

/// The excerpt of `src`, at most `cap` characters.
pub fn make(src: &Source, signals: &[Signal], redact: Redact, cap: usize) -> Excerpt {
    let blocks: Vec<(usize, String, String)> = src.messages.iter().enumerate().map(|(i, m)| {
        let (text, given) = block(src, i + 1, m, redact);
        (i + 1, text, given)
    }).collect();
    let size = |t: &str| t.chars().count() + 1;
    let whole: usize = blocks.iter().map(|b| size(&b.1)).sum();
    let mut kept: BTreeSet<usize> = BTreeSet::new();
    if whole <= cap {
        kept.extend(blocks.iter().map(|b| b.0));
    } else {
        // Room for the gap lines, then the signals' messages and their neighbours, then the others from the start.
        let mut room = cap.saturating_sub(cap / 10);
        let mut first: Vec<usize> = signals.iter().flat_map(|s| s.messages.iter().flat_map(|&n| [n.saturating_sub(1), n, n + 1])).filter(|&n| n >= 1 && n <= blocks.len()).collect();
        first.sort_unstable();
        first.dedup();
        // The signals' own messages before their neighbours.
        let named: BTreeSet<usize> = signals.iter().flat_map(|s| s.messages.iter().copied()).collect();
        first.sort_by_key(|n| !named.contains(n));
        for n in first.into_iter().chain(1..=blocks.len()) {
            if kept.contains(&n) {
                continue;
            }
            let s = size(&blocks[n - 1].1);
            if s <= room {
                room -= s;
                kept.insert(n);
            }
        }
    }
    let mut out = Excerpt::default();
    let mut lines: Vec<String> = Vec::new();
    let mut gap: Option<(usize, usize)> = None;
    for (n, text, given) in &blocks {
        if kept.contains(n) {
            if let Some((a, b)) = gap.take() {
                lines.push(if a == b { format!("[#{a} left out]") } else { format!("[#{a}-#{b} left out]") });
            }
            lines.push(text.clone());
            out.given.insert(*n, given.clone());
        } else {
            gap = Some(gap.map_or((*n, *n), |(a, _)| (a, *n)));
        }
    }
    if let Some((a, b)) = gap {
        lines.push(if a == b { format!("[#{a} left out]") } else { format!("[#{a}-#{b} left out]") });
    }
    out.text = lines.join("\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use kagent_core::session::{SessionMeta, SessionOrigin};

    fn src(messages: Vec<Message>) -> Source {
        Source { meta: SessionMeta::new("s1".into(), "t", SessionOrigin::Chat, None, chrono::Utc::now()), messages, audit: vec![] }
    }

    #[test]
    fn every_message_keeps_its_number_and_a_long_session_keeps_the_signals_messages() {
        let mut messages: Vec<Message> = (0..80).map(|i| Message::user(format!("message {i} {}", "word ".repeat(40))).with_via(Via::Voice)).collect();
        messages[60] = Message::user("I said use Claude Code").with_via(Via::Voice);
        let s = src(messages);
        let signal = Signal { kind: super::super::detect::Kind::OwnerCorrection, subject: "x".into(), sentence: String::new(), messages: vec![61] };
        let e = make(&s, &[signal], &|t: &str| t.to_string(), CAP);
        assert!(e.text.chars().count() <= CAP, "{}", e.text.chars().count());
        assert!(e.text.contains("[#61 owner, speech-to-text] I said use Claude Code"), "the signal's message is kept");
        assert!(e.text.contains("[#60 ") && e.text.contains("[#62 "), "and its neighbours");
        assert!(e.text.contains("left out]"), "a gap says so");
        assert!(e.given.contains_key(&1) && e.given.contains_key(&61));
    }

    #[test]
    fn a_secret_is_redacted_before_the_cut() {
        let long = format!("{} sk-abc123def456ghi789jkl012mno", "x ".repeat(298));
        let s = src(vec![Message::user(long).with_via(Via::Text)]);
        let redact = |t: &str| kagent_core::secrets::scrub(t);
        let e = make(&s, &[], &redact, CAP);
        assert!(!e.text.contains("sk-abc") && kagent_core::secrets::find_secret(&e.text).is_none(), "{}", e.text);
    }
}
