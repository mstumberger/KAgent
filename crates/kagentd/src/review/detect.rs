//! What plain code finds in a session, with no tokens spent (factory.md section 9.2): a failed or looping subagent, the same call
//! repeated, an approval asked more than once for one thing, a call that ended in an error after its card, the owner's "I said ..."
//! after an answer, and a turn that ended with no answer. Each signal rests on message numbers of the session.

use std::collections::BTreeMap;

use kagent_core::protocol::{Message, Role, Via};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::source::{is_owner, Source};

/// What went wrong. The run may also answer `self_knowledge` and `other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    FailedSubagent,
    LoopingSubagent,
    RepeatedCall,
    DoubleApproval,
    ErrorAfterCard,
    OwnerCorrection,
    NoAnswer,
    SelfKnowledge,
    Other,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Self::FailedSubagent => "failed_subagent",
            Self::LoopingSubagent => "looping_subagent",
            Self::RepeatedCall => "repeated_call",
            Self::DoubleApproval => "double_approval",
            Self::ErrorAfterCard => "error_after_card",
            Self::OwnerCorrection => "owner_correction",
            Self::NoAnswer => "no_answer",
            Self::SelfKnowledge => "self_knowledge",
            Self::Other => "other",
        }
    }
}

/// One thing code found: its kind, what it is about, a sentence, and the message numbers it rests on (sorted, never empty).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signal {
    pub kind: Kind,
    pub subject: String,
    pub sentence: String,
    pub messages: Vec<usize>,
}

impl Signal {
    pub fn cause(&self) -> String {
        cause(self.kind, &self.subject)
    }
}

/// The key of "the same cause": a finding of a cause already in the store is not proposed again.
pub fn cause(kind: Kind, subject: &str) -> String {
    format!("{}:{}", kind.word(), slug(subject))
}

/// Lower case letters, digits and hyphens, at most 40 characters.
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() || c == '_' {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out: String = out.trim_matches('-').chars().take(40).collect();
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() { "none".into() } else { out }
}

/// The tools that start a subagent or a coder.
const STARTS: [&str; 2] = ["agent_run", "coder_run"];
/// The tools whose result may hold a subagent's report.
const REPORTS: [&str; 3] = ["agent_run", "agent_wait", "coder_run"];

/// The owner's ways of saying "I said that already", English and Slovenian (case ignored).
const CORRECTIONS: [&str; 12] = ["i already said", "i said", "i told you", "a nisem rekel", "a nisem rekla", "sem ti rekel", "sem ti rekla", "rekel sem", "sem rekel", "rekla sem", "sem rekla", "povedal sem"];
const CORRECTIONS_MORE: [&str; 2] = ["sem povedal", "sem povedala"];

fn push(out: &mut Vec<Signal>, kind: Kind, subject: &str, sentence: String, messages: Vec<usize>) {
    let mut messages = messages;
    messages.sort_unstable();
    messages.dedup();
    if messages.is_empty() {
        return;
    }
    let subject = slug(subject);
    if let Some(s) = out.iter_mut().find(|s| s.kind == kind && s.subject == subject) {
        s.messages.extend(messages);
        s.messages.sort_unstable();
        s.messages.dedup();
        return;
    }
    out.push(Signal { kind, subject, sentence, messages });
}

/// Every signal of the session, in a fixed order.
pub fn signals(src: &Source) -> Vec<Signal> {
    let mut out = Vec::new();
    let failed = failed_subagents(src, &mut out);
    looping(src, &failed, &mut out);
    repeated(src, &mut out);
    approvals(src, &mut out);
    corrections(src, &mut out);
    no_answer(src, &mut out);
    out
}

/// `[Agent "<description>" failed in N s]` lines: the description of each failed report, by message number.
fn failed_subagents(src: &Source, out: &mut Vec<Signal>) -> Vec<usize> {
    let mut at = Vec::new();
    for (i, m) in src.messages.iter().enumerate() {
        let report = (m.role == Role::User && m.via == Via::Agent) || (m.role == Role::Tool && m.tool_name.as_deref().is_some_and(|t| REPORTS.contains(&t)));
        if !report {
            continue;
        }
        for line in m.content.lines() {
            let Some(rest) = line.trim_start().strip_prefix("[Agent \"") else { continue };
            let Some((description, _)) = rest.split_once("\" failed in ") else { continue };
            push(out, Kind::FailedSubagent, description, format!("The subagent \"{}\" failed.", cut(description, 80)), vec![i + 1]);
            at.push(i + 1);
        }
    }
    at
}

/// A start of a subagent or a coder 3 times or more, or again after one of its starts failed.
fn looping(src: &Source, failed_reports: &[usize], out: &mut Vec<Signal>) {
    let mut by_tool: BTreeMap<&str, Vec<(usize, &str)>> = BTreeMap::new();
    for (i, m) in src.messages.iter().enumerate() {
        for c in m.tool_calls.iter().filter(|c| STARTS.contains(&c.name.as_str())) {
            by_tool.entry(c.name.as_str()).or_default().push((i + 1, c.id.as_str()));
        }
    }
    for (tool, starts) in by_tool {
        let failed_before_last = starts.len() >= 2 && {
            let last = starts.last().map(|s| s.0).unwrap_or(0);
            let result_failed = starts[..starts.len() - 1].iter().any(|(_, id)| src.result_message(id).and_then(|n| src.message(n)).is_some_and(|r| r.is_error || r.content.contains("\" failed in ")));
            result_failed || failed_reports.iter().any(|&n| n < last)
        };
        if starts.len() >= 3 || failed_before_last {
            let sentence = if starts.len() >= 3 { format!("{tool} was started {} times in one session.", starts.len()) } else { format!("{tool} was started again after a start failed.") };
            push(out, Kind::LoopingSubagent, tool, sentence, starts.iter().map(|s| s.0).collect());
        }
    }
}

/// The input with its keys in order, so the same call written twice is the same text.
fn canonical(v: &Value) -> String {
    fn sorted(v: &Value) -> Value {
        match v {
            Value::Object(map) => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                Value::Object(keys.into_iter().map(|k| (k.clone(), sorted(&map[k]))).collect())
            }
            Value::Array(a) => Value::Array(a.iter().map(sorted).collect()),
            other => other.clone(),
        }
    }
    sorted(v).to_string()
}

/// The same call (tool and input) 3 times or more; the starts of a subagent are `looping` instead.
fn repeated(src: &Source, out: &mut Vec<Signal>) {
    let mut seen: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    for (i, m) in src.messages.iter().enumerate() {
        for c in m.tool_calls.iter().filter(|c| !STARTS.contains(&c.name.as_str())) {
            seen.entry((c.name.clone(), canonical(&c.input))).or_default().push(i + 1);
        }
    }
    for ((tool, _), at) in seen {
        if at.len() >= 3 {
            push(out, Kind::RepeatedCall, &tool, format!("The same {tool} call was made {} times.", at.len()), at);
        }
    }
}

/// An approval asked twice or more for the same tool and summary, and a call that ended in an error after its card allowed it.
fn approvals(src: &Source, out: &mut Vec<Signal>) {
    let mut asked: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    let mut count: BTreeMap<(String, String), usize> = BTreeMap::new();
    for a in src.audit.iter().filter(|a| a.kind == "approval") {
        let key = (a.tool.clone(), a.summary.clone());
        *count.entry(key.clone()).or_default() += 1;
        asked.entry(key).or_default().extend(src.call_message(&a.call_id));
    }
    for (key, n) in count {
        if n >= 2 {
            let at = asked.remove(&key).unwrap_or_default();
            push(out, Kind::DoubleApproval, &key.0, format!("The owner was asked {n} times to approve the same {} call.", key.0), at);
        }
    }
    for a in src.audit.iter().filter(|a| a.allowed()) {
        let result = src.result_message(&a.call_id);
        let errored = result.and_then(|n| src.message(n)).is_some_and(|m| m.is_error) || src.audit.iter().any(|c| c.call_id == a.call_id && c.failed());
        if !errored {
            continue;
        }
        let at: Vec<usize> = src.call_message(&a.call_id).into_iter().chain(result).collect();
        push(out, Kind::ErrorAfterCard, &a.tool, format!("A {} call the owner allowed ended in an error.", a.tool), at);
    }
}

/// The phrase of a correction in `text` and the words after it.
pub fn correction(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let mut best: Option<(usize, usize)> = None;
    for p in CORRECTIONS.iter().chain(CORRECTIONS_MORE.iter()) {
        let Some(at) = lower.match_indices(p).map(|(i, _)| i).find(|&i| i == 0 || !lower[..i].ends_with(char::is_alphanumeric)) else { continue };
        let end = at + p.len();
        if lower[end..].starts_with(char::is_alphanumeric) {
            continue;
        }
        if best.is_none_or(|(a, e)| at < a || (at == a && end > e)) {
            best = Some((at, end));
        }
    }
    let (_, end) = best?;
    let rest = lower[end..].trim_start_matches(|c: char| !c.is_alphanumeric());
    let words: Vec<&str> = rest.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())).filter(|w| !w.is_empty() && !matches!(*w, "that" | "da" | "to")).take(3).collect();
    Some(if words.is_empty() { "none".into() } else { words.join(" ") })
}

fn answered(m: &Message) -> bool {
    m.role == Role::Assistant && !m.content.trim().is_empty()
}

/// The owner's "I said ..." after an answer of the assistant.
fn corrections(src: &Source, out: &mut Vec<Signal>) {
    let mut seen_answer = false;
    for (i, m) in src.messages.iter().enumerate() {
        if answered(m) {
            seen_answer = true;
            continue;
        }
        if !seen_answer || !is_owner(m) {
            continue;
        }
        if let Some(words) = correction(&m.content) {
            push(out, Kind::OwnerCorrection, &words, format!("The owner corrected the agent: \"{}\".", cut(m.content.trim(), 120)), vec![i + 1]);
        }
    }
}

/// An owner message after which the turn ended with no text of the assistant.
fn no_answer(src: &Source, out: &mut Vec<Signal>) {
    let owners: Vec<usize> = src.messages.iter().enumerate().filter(|(_, m)| is_owner(m)).map(|(i, _)| i).collect();
    for (k, &i) in owners.iter().enumerate() {
        let end = owners.get(k + 1).copied().unwrap_or(src.messages.len());
        let turn = &src.messages[i + 1..end];
        if turn.iter().any(answered) {
            continue;
        }
        let last_tool = turn.iter().rev().flat_map(|m| m.tool_calls.iter().rev()).next().map(|c| c.name.clone()).unwrap_or_else(|| "none".into());
        push(out, Kind::NoAnswer, &last_tool, format!("A turn ended with no answer to the owner (last tool: {last_tool})."), vec![i + 1]);
    }
}

fn cut(text: &str, n: usize) -> String {
    kagent_core::agent::children::cut(text, n).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_correction_is_found_in_english_and_slovenian_and_a_word_inside_another_is_not() {
        assert_eq!(correction("No, I said use Claude Code").as_deref(), Some("use claude code"));
        assert_eq!(correction("rekel sem, da uporabi Claude Code").as_deref(), Some("uporabi claude code"));
        assert_eq!(correction("Saj sem ti rekel: Claude").as_deref(), Some("claude"));
        assert_eq!(correction("A nisem rekla, da ne?").as_deref(), Some("ne"));
        assert_eq!(correction("Povedal sem že").as_deref(), Some("že"));
        assert!(correction("Hi, said nothing").is_none());
        assert!(correction("the radii said so").is_none(), "'i said' inside a word is not a correction");
        assert!(correction("Open the file").is_none());
    }

    #[test]
    fn a_slug_and_a_cause_are_short_and_plain() {
        assert_eq!(slug("Use Claude Code!"), "use-claude-code");
        assert_eq!(slug("  "), "none");
        assert_eq!(cause(Kind::DoubleApproval, "coder_run"), "double_approval:coder_run");
        assert!(slug(&"word ".repeat(30)).len() <= 40);
    }
}
