//! Tickets from evidence (time-tracker.md section 5): the key in a git branch, in a window title, the project's most recent in-progress
//! ticket, else none; and what the owner decided over it. Pure: the ticket store is behind a closure.

use std::sync::OnceLock;

use regex::Regex;

use super::blocks::Block;

/// Names that look like a ticket key and are not: `UTF-8`, `SHA-256`, `HTTP-2`.
const NOT_KEYS: [&str; 22] = ["UTF", "ISO", "SHA", "AES", "RSA", "MD", "HTTP", "TLS", "SSL", "TCP", "UDP", "CVE", "RFC", "PEP", "GPT", "LLM", "USB", "IEEE", "ECMA", "WIN", "X", "H"];

fn pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\b([A-Za-z][A-Za-z0-9]{1,9})-(\d{1,6})\b").expect("a valid pattern"))
}

/// The first ticket key in `text`: `CYB-1234` in `feature/cyb-1234-fix`. A branch is matched without case (and the key is written in capitals); a title
/// only in capitals, so `utf-8` and `x-1` are no key.
pub fn key_in(text: &str, branch: bool) -> Option<String> {
    for c in pattern().captures_iter(text) {
        let (word, number) = (c.get(1)?.as_str(), c.get(2)?.as_str());
        let upper = word.to_uppercase();
        if (!branch && word != upper) || NOT_KEYS.contains(&upper.as_str()) {
            continue;
        }
        return Some(format!("{upper}-{number}"));
    }
    None
}

/// Why a block is on a ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Branch,
    Title,
    InProgress,
    /// The owner decided.
    Chosen,
}

impl Source {
    pub fn word(self) -> &'static str {
        match self {
            Self::Branch => "branch",
            Self::Title => "title",
            Self::InProgress => "in progress",
            Self::Chosen => "chosen",
        }
    }
}

/// A ticket and why; none is unattributed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Attribution {
    pub ticket: Option<String>,
    pub source: Option<Source>,
    /// The owner marked the time not work.
    pub not_work: bool,
}

/// What the owner decided when asked: from `at`, time of `project` that the evidence puts on `evidence` goes to `ticket`
/// (`""`: not work, `"-"`: no ticket).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub at: i64,
    pub project: String,
    pub evidence: String,
    pub ticket: String,
}

/// The project of a block as a decision names it: its folder, else its name.
pub fn project_of(folder: &str, project: &str) -> String {
    if folder.is_empty() { project.to_string() } else { folder.to_string() }
}

fn decided(decisions: &[Decision], project: &str, ticket: &str, block_end: i64) -> Option<Decision> {
    decisions.iter().filter(|d| d.project == project && d.evidence == ticket && d.at < block_end).max_by_key(|d| d.at).cloned()
}

/// The attribution of a work block, over its activities (the latest branch with a key, the most frequent key in the titles) and the owner's
/// decisions.
pub fn attribute(block: &Block, in_progress: &dyn Fn(&str) -> Option<String>, decisions: &[Decision]) -> Attribution {
    let from_branch = block.activities.iter().rev().find_map(|a| key_in(&a.branch, true));
    let from_title = || {
        let mut counts: Vec<(String, usize)> = Vec::new();
        for k in block.activities.iter().rev().filter_map(|a| key_in(&a.title, false)) {
            match counts.iter_mut().find(|(c, _)| *c == k) {
                Some((_, n)) => *n += 1,
                None => counts.push((k, 1)),
            }
        }
        counts.into_iter().max_by_key(|(_, n)| *n).map(|(k, _)| k)
    };
    let (ticket, source) = match from_branch {
        Some(k) => (Some(k), Source::Branch),
        None => match from_title() {
            Some(k) => (Some(k), Source::Title),
            None => match (!block.folder.is_empty()).then(|| in_progress(&block.folder)).flatten() {
                Some(k) => (Some(k), Source::InProgress),
                None => return Attribution::default(),
            },
        },
    };
    let ticket = ticket.unwrap_or_default();
    match decided(decisions, &project_of(&block.folder, &block.project), &ticket, block.end) {
        Some(d) if d.ticket.is_empty() => Attribution { ticket: None, source: Some(Source::Chosen), not_work: true },
        Some(d) if d.ticket == "-" => Attribution { ticket: None, source: Some(Source::Chosen), not_work: false },
        Some(d) => Attribution { ticket: Some(d.ticket), source: Some(Source::Chosen), not_work: false },
        None => Attribution { ticket: Some(ticket), source: Some(source), not_work: false },
    }
}

#[cfg(test)]
mod tests;
