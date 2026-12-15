//! Related work of a ticket (tickets.md section 11, I5): what the local stores already hold that touches it.
//! Read-only, no model, no network: the caller hands over plain copies of the stores and this matches text and keys.
//! Everything read is data; it is only matched, never followed.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use serde::Serialize;

use super::{LinkKind, Ticket};

pub const PER_KIND: usize = 8;
pub const TOTAL: usize = 20;
pub const BUDGET: Duration = Duration::from_millis(250);
/// Shared words needed before two texts count as related.
const WORDS_NEEDED: usize = 3;

/// A run, as much of it as matching needs.
#[derive(Debug, Clone, Default)]
pub struct RunRef {
    pub id: String,
    pub title: String,
    pub goal: String,
    pub state: String,
    pub ticket: Option<String>,
    /// `(task id, the task's ticket key)`.
    pub tasks: Vec<(String, String)>,
    pub origin_session: Option<String>,
    pub run_session: String,
}

/// A conversation, newest first.
#[derive(Debug, Clone, Default)]
pub struct SessionRef {
    pub id: String,
    pub title: String,
    pub summary: String,
}

/// A journal entry, newest first.
#[derive(Debug, Clone, Default)]
pub struct ChangeRef {
    pub id: String,
    pub session: String,
    pub summary: String,
}

/// Copies of the local stores. The caller bounds them (200 sessions, 300 changes).
#[derive(Debug, Default)]
pub struct Sources {
    pub tickets: Vec<Ticket>,
    pub runs: Vec<RunRef>,
    pub sessions: Vec<SessionRef>,
    pub changes: Vec<ChangeRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub kind: &'static str,
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    pub why: Vec<String>,
    pub score: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Related {
    pub key: String,
    pub related: Vec<Item>,
    pub truncated: bool,
}

const STOP: &[&str] = &[
    "this", "that", "with", "from", "have", "when", "then", "than", "will", "should", "would", "could", "into", "over", "also", "make", "does", "done", "need",
    "needs", "ticket", "tickets", "after", "before", "about", "there", "their", "they", "them", "what", "which", "while", "only", "each", "some", "more", "most",
    "like", "just", "keep", "keeps", "uses", "used", "using", "work", "works",
];

/// Lower-case words of 4 or more letters or digits, without the stop list.
pub fn words(text: &str) -> BTreeSet<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 4 && !STOP.contains(w))
        .map(str::to_string)
        .collect()
}

fn own_words(t: &Ticket) -> BTreeSet<String> {
    let head: String = t.description.chars().take(2_000).collect();
    words(&format!("{} {} {} {}", t.title, head, t.labels.join(" "), t.done_when.join(" ")))
}

/// Whether `text` mentions `key` as a whole token (KA-1 must not match KA-12).
pub fn mentions(text: &str, key: &str) -> bool {
    let mut from = 0;
    while let Some(i) = text[from..].find(key) {
        let at = from + i;
        let before_ok = text[..at].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        let after_ok = text[at + key.len()..].chars().next().is_none_or(|c| !c.is_ascii_digit() && !c.is_alphabetic());
        if before_ok && after_ok {
            return true;
        }
        from = at + key.len();
    }
    false
}

fn shared(a: &BTreeSet<String>, b: &BTreeSet<String>) -> Vec<String> {
    a.intersection(b).take(5).cloned().collect()
}

fn same_link(a: &super::Link, b: &super::Link) -> bool {
    if a.kind != b.kind {
        return false;
    }
    match a.kind {
        LinkKind::Commit => a.value.len() >= 7 && b.value.len() >= 7 && a.value[..7].eq_ignore_ascii_case(&b.value[..7]),
        _ => a.value == b.value,
    }
}

fn text_of(t: &Ticket) -> String {
    format!("{} {} {}", t.title, t.description, t.notes.iter().map(|n| n.text.as_str()).collect::<Vec<_>>().join(" "))
}

struct Out {
    items: Vec<Item>,
    truncated: bool,
}

impl Out {
    fn push(&mut self, item: Item) {
        if !item.why.is_empty() {
            self.items.push(item);
        }
    }
}

fn tickets_of(of: &Ticket, src: &Sources, out: &mut Out, start: Instant) {
    let mine = own_words(of);
    for o in src.tickets.iter().filter(|o| o.key != of.key && o.project == of.project) {
        if start.elapsed() > BUDGET {
            out.truncated = true;
            return;
        }
        let mut why = Vec::new();
        let mut score = 0;
        if of.parent.as_deref() == Some(o.key.as_str()) {
            why.push("its parent".to_string());
            score += 5;
        } else if o.parent.as_deref() == Some(of.key.as_str()) {
            why.push("its child".to_string());
            score += 5;
        } else if of.parent.is_some() && of.parent == o.parent {
            why.push(format!("same parent {}", of.parent.clone().unwrap_or_default()));
            score += 3;
        }
        if mentions(&text_of(of), &o.key) {
            why.push(format!("mentions {}", o.key));
            score += 5;
        }
        if mentions(&text_of(o), &of.key) {
            why.push(format!("{} mentions it", o.key));
            score += 5;
        }
        for l in &of.links {
            if o.links.iter().any(|x| same_link(l, x)) {
                let what = match l.kind {
                    LinkKind::Commit => format!("commit {}", l.value.chars().take(7).collect::<String>()),
                    LinkKind::Range => format!("range {}", l.value),
                    LinkKind::Url => format!("URL {}", l.value),
                    _ => "conversation".to_string(),
                };
                why.push(format!("links the same {what}"));
                score += 4;
            }
        }
        let theirs = own_words(o);
        let common = shared(&mine, &theirs);
        let all = mine.intersection(&theirs).count();
        if all >= WORDS_NEEDED {
            why.push(format!("shares words: {}", common.join(", ")));
            score += all.min(5) as u32;
        }
        out.push(Item { kind: "ticket", id: o.key.clone(), title: o.title.clone(), state: Some(o.state.word().into()), why, score });
    }
}

fn runs_of(of: &Ticket, linked: &[&str], src: &Sources, out: &mut Out, start: Instant) {
    for r in &src.runs {
        if start.elapsed() > BUDGET {
            out.truncated = true;
            return;
        }
        let mut why = Vec::new();
        if r.ticket.as_deref() == Some(of.key.as_str()) {
            why.push("this is the run's ticket".to_string());
        }
        for (task, key) in &r.tasks {
            if *key == of.key {
                why.push(format!("task {task} of the run is this ticket"));
            }
        }
        if mentions(&r.goal, &of.key) || mentions(&r.title, &of.key) {
            why.push(format!("the goal mentions {}", of.key));
        }
        if r.origin_session.as_deref().is_some_and(|s| linked.contains(&s)) {
            why.push("started from a conversation linked here".to_string());
        }
        let score = 5 * why.len() as u32;
        out.push(Item { kind: "run", id: r.id.clone(), title: r.title.clone(), state: Some(r.state.clone()), why, score });
    }
}

fn sessions_of(of: &Ticket, linked: &[&str], run_sessions: &[&str], src: &Sources, out: &mut Out, start: Instant) {
    let mine = own_words(of);
    for s in &src.sessions {
        if start.elapsed() > BUDGET {
            out.truncated = true;
            return;
        }
        let mut why = Vec::new();
        let mut score = 0;
        if linked.contains(&s.id.as_str()) {
            why.push("linked on this ticket".to_string());
            score += 5;
        }
        if run_sessions.contains(&s.id.as_str()) {
            why.push("a run of this ticket works in it".to_string());
            score += 5;
        }
        if mentions(&s.title, &of.key) || mentions(&s.summary, &of.key) {
            why.push(format!("its title or summary mentions {}", of.key));
            score += 3;
        }
        let common = shared(&mine, &words(&s.title));
        let all = mine.intersection(&words(&s.title)).count();
        if all >= WORDS_NEEDED {
            why.push(format!("title shares words: {}", common.join(", ")));
            score += all.min(5) as u32;
        }
        out.push(Item { kind: "conversation", id: s.id.clone(), title: s.title.clone(), state: None, why, score });
    }
}

fn changes_of(of: &Ticket, linked: &[&str], run_sessions: &[&str], src: &Sources, out: &mut Out, start: Instant) {
    for c in &src.changes {
        if start.elapsed() > BUDGET {
            out.truncated = true;
            return;
        }
        let mut why = Vec::new();
        if linked.contains(&c.session.as_str()) {
            why.push("made in a linked conversation".to_string());
        }
        if run_sessions.contains(&c.session.as_str()) {
            why.push("made in a run of this ticket".to_string());
        }
        if mentions(&c.summary, &of.key) {
            why.push(format!("its summary mentions {}", of.key));
        }
        let score = 4 * why.len() as u32;
        out.push(Item { kind: "change", id: c.id.clone(), title: c.summary.clone(), state: None, why, score });
    }
}

/// The related work of `of`, bounded by `PER_KIND`, `TOTAL` and `BUDGET`.
pub fn compute(of: &Ticket, src: &Sources) -> Related {
    let start = Instant::now();
    compute_within(of, src, start)
}

pub(crate) fn compute_within(of: &Ticket, src: &Sources, start: Instant) -> Related {
    let linked: Vec<&str> = of.links.iter().filter(|l| l.kind == LinkKind::Conversation).map(|l| l.value.as_str()).collect();
    let mut by_kind: Vec<Vec<Item>> = Vec::new();
    let mut truncated = false;
    let own_runs: Vec<&RunRef> = src
        .runs
        .iter()
        .filter(|r| r.ticket.as_deref() == Some(of.key.as_str()) || r.tasks.iter().any(|(_, k)| *k == of.key))
        .collect();
    let run_sessions: Vec<&str> = own_runs.iter().map(|r| r.run_session.as_str()).collect();
    for step in 0..4 {
        let mut out = Out { items: Vec::new(), truncated: false };
        match step {
            0 => tickets_of(of, src, &mut out, start),
            1 => runs_of(of, &linked, src, &mut out, start),
            2 => sessions_of(of, &linked, &run_sessions, src, &mut out, start),
            _ => changes_of(of, &linked, &run_sessions, src, &mut out, start),
        }
        truncated |= out.truncated;
        let mut items = out.items;
        items.sort_by_key(|a| std::cmp::Reverse(a.score));
        if items.len() > PER_KIND {
            items.truncate(PER_KIND);
            truncated = true;
        }
        by_kind.push(items);
    }
    let mut all: Vec<Item> = by_kind.into_iter().flatten().collect();
    // Stable: the score decides, within a score the order of the stores (newest first for sessions and changes) stays.
    all.sort_by_key(|a| std::cmp::Reverse(a.score));
    if all.len() > TOTAL {
        all.truncate(TOTAL);
        truncated = true;
    }
    Related { key: of.key.clone(), related: all, truncated }
}
