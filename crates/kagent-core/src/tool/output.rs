//! What a tool gives back: the kind of result, the lookup of an unknown outcome and `ToolOutput` (moved from tool.rs).

use serde_json::Value;

/// What kind of result a tool gave (agent-loop.md B.1): the loop and the UI tell them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResultKind {
    #[default]
    Ok,
    Error,
    /// Nothing changed and the model must act differently (refused, queued, asked).
    NotDone,
    /// Only displayed to the owner; nothing was changed.
    Shown,
    /// Part of the job is done.
    Partial,
    /// Whether the effect exists is not known (a call that may have created something timed out): look it up before repeating it
    /// (agent-loop.md B.4).
    UnknownOutcome,
    /// A read that stopped part way: what was read is listed, the rest is named; never "none found".
    Incomplete,
}

/// What settles the outcome of a call that creates something outside the conversation (agent-loop.md B.4): the thing in words, the lookup
/// in words and the tools that are that lookup (an exact name, or a prefix that ends in `*`), and the values that identify the thing (the
/// engine makes the idempotency key from them).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutcomeLookup {
    pub what: String,
    pub lookup: String,
    pub tools: Vec<String>,
    pub identity: String,
}

#[derive(Debug, Clone)]
pub struct ToolOutput {
    pub content: String,
    pub is_error: bool,
    pub kind: ResultKind,
}

impl ToolOutput {
    pub fn ok(content: impl Into<String>) -> Self {
        Self { content: content.into(), is_error: false, kind: ResultKind::Ok }
    }
    pub fn error(content: impl Into<String>) -> Self {
        Self { content: content.into(), is_error: true, kind: ResultKind::Error }
    }
    pub fn json(value: &Value) -> Self {
        Self::ok(serde_json::to_string_pretty(value).unwrap_or_default())
    }
    /// Nothing was done, and the model is told what to do instead: `not done: <what>. Next: <next>.`
    pub fn not_done(what: &str, next: &str) -> Self {
        Self { content: format!("not done: {}. Next: {}.", sentence(what), sentence(next)), is_error: true, kind: ResultKind::NotDone }
    }
    /// Only shown to the owner (a page, a window, a notification): `shown to the owner: <what>. Nothing was changed.`
    pub fn shown(what: &str) -> Self {
        Self { content: format!("shown to the owner: {}. Nothing was changed.", sentence(what)), is_error: false, kind: ResultKind::Shown }
    }
    /// The outcome is not known; the engine names the lookup and the key: `outcome unknown: <what> may or may not have happened. Do not
    /// repeat it yet. Next: look it up with <lookup>. Idempotency key: <key>.`
    pub fn unknown_outcome(what: &str, lookup: &str, key: &str) -> Self {
        Self { content: format!("outcome unknown: {} may or may not have happened. Do not repeat it yet. Next: look it up with {}. Idempotency key: {key}.", sentence(what), sentence(lookup)), is_error: true, kind: ResultKind::UnknownOutcome }
    }
    /// A tool that knows its request went out and its answer was lost: the engine turns it into `unknown_outcome` with the lookup.
    pub fn unknown(reason: &str) -> Self {
        Self { content: sentence(reason).to_string(), is_error: true, kind: ResultKind::UnknownOutcome }
    }
    /// A read that stopped part way: `incomplete: <found>. Not read: <missing>. This is not "none found". Next: <next>.`
    pub fn incomplete(found: &str, missing: &str, next: &str) -> Self {
        Self { content: format!("incomplete: {}. Not read: {}. This is not \"none found\". Next: {}.", sentence(found), sentence(missing), sentence(next)), is_error: false, kind: ResultKind::Incomplete }
    }
    /// Part of the job is done: `partly done: <done>. Missing: <missing>. Next: <next>.`
    pub fn partial(done: &str, missing: &str, next: &str) -> Self {
        Self {
            content: format!("partly done: {}. Missing: {}. Next: {}.", sentence(done), sentence(missing), sentence(next)),
            is_error: false,
            kind: ResultKind::Partial,
        }
    }
}

/// `text` without surrounding space and without a trailing period (the helpers add one).
fn sentence(text: &str) -> &str {
    text.trim().trim_end_matches('.')
}

pub fn compact_json(value: &Value, max: usize) -> String {
    let s = value.to_string();
    if s.len() <= max {
        s
    } else {
        format!("{}...", crate::util::truncate_str(&s, max))
    }
}
