//! Findings (factory.md section 9.4): the fixed shape, a finding made from a signal of code, the run's answer checked by code (anything
//! not of the shape is dropped and counted; evidence must exist in the excerpt and say what is quoted), and redaction of every text.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::detect::{cause, Kind, Signal};
use super::excerpt::{Excerpt, Redact};

pub const TITLE_CHARS: usize = 120;
pub const HAPPENED_CHARS: usize = 1000;
pub const MAX_EVIDENCE: usize = 8;
pub const MAX_DONE_WHEN: usize = 6;
pub const DONE_WHEN_CHARS: usize = 300;
pub const QUOTE_MIN: usize = 3;
pub const QUOTE_MAX: usize = 300;
/// At most this many findings of one answer are read; the rest are dropped.
pub const MAX_FINDINGS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Evidence {
    pub message: usize,
    pub quote: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Proposed {
    pub title: String,
    pub done_when: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sure {
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    Code,
    Claude,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Proposed,
    Accepted,
    Dropped,
    Joined,
}

/// A finding as the store keeps it and the page shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub id: String,
    pub session: String,
    pub session_title: String,
    pub kind: Kind,
    pub subject: String,
    pub cause: String,
    pub title: String,
    pub happened: String,
    pub evidence: Vec<Evidence>,
    pub ticket: Proposed,
    pub sure: Sure,
    pub by: By,
    pub state: State,
    #[serde(default)]
    pub ticket_key: Option<String>,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub decided_at: Option<DateTime<Utc>>,
}

/// One finding of the run's answer, exactly the shape of the job (factory.md section 9.3).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Answered {
    kind: Kind,
    subject: String,
    title: String,
    happened: String,
    evidence: Vec<Evidence>,
    ticket: Proposed,
    sure: Sure,
}

pub fn new_id() -> String {
    format!("f-{}", &uuid::Uuid::new_v4().simple().to_string()[..8])
}

fn cut(text: &str, n: usize) -> String {
    kagent_core::agent::children::cut(text, n).to_string()
}

/// The ticket code proposes for a signal: a title and a done-when line from its kind.
fn proposed_for(s: &Signal) -> Proposed {
    let (title, done) = match s.kind {
        Kind::FailedSubagent => (format!("A subagent failed: {}", s.subject), "the same request runs its subagent to an answer, or tells the owner at once why it cannot"),
        Kind::LoopingSubagent => (format!("{} is started again and again in one session", s.subject), "a start that failed or is going on is not repeated by the model; a test replays the session and sees one start"),
        Kind::RepeatedCall => (format!("The same {} call is repeated", s.subject), "a replay of the session makes the call once"),
        Kind::DoubleApproval => (format!("The owner is asked more than once to approve {}", s.subject), "one approval covers the repeated call; a replay asks once"),
        Kind::ErrorAfterCard => (format!("{} fails after the owner approved it", s.subject), "what the call needs is checked before the card, so an approved call does not fail on it"),
        Kind::OwnerCorrection => (format!("The owner had to repeat himself: {}", s.subject.replace('-', " ")), "the first request is followed; a replay needs no correction"),
        Kind::NoAnswer => ("A turn ended with no answer to the owner".to_string(), "every turn ends with an answer to the owner, or says why it cannot"),
        Kind::SelfKnowledge | Kind::Other => (s.sentence.clone(), "the case is handled; a test shows it"),
    };
    Proposed { title: cut(&title, TITLE_CHARS), done_when: vec![done.to_string()] }
}

/// The finding of a signal (`by: code`): its evidence is the signals' messages, quoted from the excerpt.
pub fn from_signal(s: &Signal, session: &str, session_title: &str, excerpt: &Excerpt) -> Finding {
    let evidence: Vec<Evidence> = s.messages.iter().filter_map(|&n| excerpt.given.get(&n).map(|t| Evidence { message: n, quote: cut(t, 160) })).filter(|e| !e.quote.trim().is_empty()).take(MAX_EVIDENCE).collect();
    let evidence = if evidence.is_empty() { s.messages.iter().take(MAX_EVIDENCE).map(|&n| Evidence { message: n, quote: String::new() }).collect() } else { evidence };
    Finding {
        id: new_id(),
        session: session.into(),
        session_title: session_title.into(),
        kind: s.kind,
        subject: s.subject.clone(),
        cause: s.cause(),
        title: proposed_for(s).title,
        happened: s.sentence.clone(),
        evidence,
        ticket: proposed_for(s),
        sure: Sure::High,
        by: By::Code,
        state: State::Proposed,
        ticket_key: None,
        created_at: Utc::now(),
        decided_at: None,
    }
}

/// Case and runs of white space ignored.
fn norm(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn within(text: &str, lo: usize, hi: usize) -> bool {
    let n = text.trim().chars().count();
    (lo..=hi).contains(&n)
}

/// Why one answered finding is not of the shape, or `None`.
fn problem(a: &Answered, excerpt: &Excerpt) -> Option<String> {
    if !within(&a.title, 1, TITLE_CHARS) || !within(&a.happened, 1, HAPPENED_CHARS) || !within(&a.subject, 1, 80) {
        return Some("a text out of its range".into());
    }
    if !within(&a.ticket.title, 1, TITLE_CHARS) || a.ticket.done_when.is_empty() || a.ticket.done_when.len() > MAX_DONE_WHEN || a.ticket.done_when.iter().any(|l| !within(l, 1, DONE_WHEN_CHARS)) {
        return Some("the proposed ticket is out of its range".into());
    }
    if a.evidence.is_empty() || a.evidence.len() > MAX_EVIDENCE {
        return Some("evidence missing or too much".into());
    }
    for e in &a.evidence {
        let Some(given) = excerpt.given.get(&e.message) else { return Some(format!("message {} is not in the excerpt", e.message)) };
        if !within(&e.quote, QUOTE_MIN, QUOTE_MAX) || !norm(given).contains(&norm(&e.quote)) {
            return Some(format!("message {} does not say what is quoted", e.message));
        }
    }
    None
}

/// What the run answered, checked: the findings of the shape (`by: claude`) and how many were dropped.
pub fn parse(answer: &str, session: &str, session_title: &str, excerpt: &Excerpt, redact: Redact) -> (Vec<Finding>, usize) {
    let body = match (answer.find('{'), answer.rfind('}')) {
        (Some(a), Some(b)) if a < b => &answer[a..=b],
        _ => return (Vec::new(), 1),
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else { return (Vec::new(), 1) };
    let Some(items) = v.as_object().filter(|o| o.len() == 1).and_then(|o| o.get("findings")).and_then(|f| f.as_array()) else { return (Vec::new(), 1) };
    let mut out = Vec::new();
    let mut dropped = 0;
    for (i, item) in items.iter().enumerate() {
        if i >= MAX_FINDINGS {
            dropped += 1;
            continue;
        }
        let Ok(a) = serde_json::from_value::<Answered>(item.clone()) else {
            dropped += 1;
            continue;
        };
        if let Some(why) = problem(&a, excerpt) {
            tracing::info!(session, "a finding of the review run was dropped: {why}");
            dropped += 1;
            continue;
        }
        let r = |t: &str| redact(t.trim());
        out.push(Finding {
            id: new_id(),
            session: session.into(),
            session_title: session_title.into(),
            kind: a.kind,
            subject: super::detect::slug(&a.subject),
            cause: cause(a.kind, &a.subject),
            title: r(&a.title),
            happened: r(&a.happened),
            evidence: a.evidence.iter().map(|e| Evidence { message: e.message, quote: r(&e.quote) }).collect(),
            ticket: Proposed { title: r(&a.ticket.title), done_when: a.ticket.done_when.iter().map(|l| r(l)).collect() },
            sure: a.sure,
            by: By::Claude,
            state: State::Proposed,
            ticket_key: None,
            created_at: Utc::now(),
            decided_at: None,
        });
    }
    (out, dropped)
}

/// The run's findings over the code's: one of the same cause replaces the code's text and adds its evidence; the others are added.
pub fn merge(code: Vec<Finding>, claude: Vec<Finding>) -> Vec<Finding> {
    let mut out = code;
    for c in claude {
        if let Some(f) = out.iter_mut().find(|f| f.cause == c.cause) {
            f.title = c.title;
            f.happened = c.happened;
            f.ticket = c.ticket;
            f.sure = c.sure;
            f.by = By::Claude;
            for e in c.evidence {
                if f.evidence.len() < MAX_EVIDENCE && !f.evidence.iter().any(|x| x.message == e.message) {
                    f.evidence.push(e);
                }
            }
            f.evidence.sort_by_key(|e| e.message);
        } else {
            out.push(c);
        }
    }
    out
}
