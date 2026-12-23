//! The verdict, made by code from the parsed readings only (pr-readiness.md section 7): ready, waiting or blocked with fixed reasons,
//! the notes, and the key that says whether the state is news. The sentences a model and a notice get are fixed words with counts:
//! never a check name, a branch or anything else GitHub wrote.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::gh::{sha256_hex, PrNumber, Repo};
use super::reading::{Bucket, CheckRow, MergeState, Mergeability, PrState, ReviewDecision, Threads, View, MAX_NAMES};

/// From this many `computing` readings in a row the phrase says how long GitHub has not answered.
pub const UNKNOWN_SAID_AFTER: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Verdict {
    Ready,
    Waiting,
    Blocked,
    Merged,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "code")]
pub enum Reason {
    // Blocking.
    Conflict,
    Behind,
    /// Cleaned names, at most `MAX_NAMES`; `more` beyond them. The names are for the owner's page only.
    ChecksFailing { names: Vec<String>, more: usize },
    ChangesRequested,
    Threads { open: usize },
    ThreadsMore,
    BlockedByRule,
    // Waiting.
    Draft,
    ChecksPending { count: usize },
    ChecksUnreadable,
    ReviewRequired,
    /// `reads`: this reading and the `computing` ones right before it.
    Computing { reads: u32 },
    /// `what` is a fixed name of the field KAgent could not read; never GitHub's value.
    Unexpected { what: String },
}

impl Reason {
    pub fn blocking(&self) -> bool {
        matches!(self, Reason::Conflict | Reason::Behind | Reason::ChecksFailing { .. } | Reason::ChangesRequested | Reason::Threads { .. } | Reason::ThreadsMore | Reason::BlockedByRule)
    }

    pub fn code(&self) -> &'static str {
        match self {
            Reason::Conflict => "conflict",
            Reason::Behind => "behind",
            Reason::ChecksFailing { .. } => "checksFailing",
            Reason::ChangesRequested => "changesRequested",
            Reason::Threads { .. } => "threads",
            Reason::ThreadsMore => "threadsMore",
            Reason::BlockedByRule => "blockedByRule",
            Reason::Draft => "draft",
            Reason::ChecksPending { .. } => "checksPending",
            Reason::ChecksUnreadable => "checksUnreadable",
            Reason::ReviewRequired => "reviewRequired",
            Reason::Computing { .. } => "computing",
            Reason::Unexpected { .. } => "unexpected",
        }
    }

    /// The fixed words, with counts only.
    pub fn phrase(&self) -> String {
        let many = |n: usize, one: &str, more: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {more}") };
        match self {
            Reason::Conflict => "it has a merge conflict".into(),
            Reason::Behind => "its branch is behind the base".into(),
            Reason::ChecksFailing { names, more } => many(names.len() + more, "required check fails", "required checks fail"),
            Reason::ChangesRequested => "changes were requested".into(),
            Reason::Threads { open } => many(*open, "review thread is not resolved", "review threads are not resolved"),
            Reason::ThreadsMore => "it has more than 100 review threads, not all were read".into(),
            Reason::BlockedByRule => "a rule KAgent cannot see blocks it (branch protection or a merge queue)".into(),
            Reason::Draft => "it is a draft".into(),
            Reason::ChecksPending { count } => many(*count, "required check is still running", "required checks are still running"),
            Reason::ChecksUnreadable => "its required checks could not be read".into(),
            Reason::ReviewRequired => "a review is required".into(),
            Reason::Computing { reads } if *reads >= UNKNOWN_SAID_AFTER => format!("GitHub has not said whether it can merge after {reads} readings"),
            Reason::Computing { .. } => "GitHub is still working out whether it can merge".into(),
            Reason::Unexpected { what } => format!("GitHub gave a {what} KAgent does not know"),
        }
    }

    /// What the key holds: the code, and for failing checks their names (a new failure is news, a count going down is not).
    fn keyed(&self) -> String {
        match self {
            Reason::ChecksFailing { names, more } => format!("checksFailing:{}:+{more}", names.join("\u{1f}")),
            r => r.code().to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Note {
    /// The head is not the sha KAgent pushed (the owner may have pushed on top).
    HeadMoved,
    /// Auto-merge is already on; KAgent never touches it.
    AutoMerge,
    /// UNSTABLE: checks that are not required fail.
    NonRequiredFail,
    /// The required checks were read and there are none: readiness rests on the review, the merge state and the draft flag.
    NoRequiredChecks,
}

impl Note {
    pub fn phrase(self) -> &'static str {
        match self {
            Note::HeadMoved => "the branch moved since KAgent pushed it",
            Note::AutoMerge => "auto-merge is already on",
            Note::NonRequiredFail => "checks that are not required fail",
            Note::NoRequiredChecks => "it has no required checks",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub verdict: Verdict,
    pub reasons: Vec<Reason>,
    pub notes: Vec<Note>,
    pub head: String,
    pub read_at: DateTime<Utc>,
    /// `key(self)`: the same state gives the same key.
    pub key: String,
}

impl Status {
    /// Whether this reading counts as one more `computing` one in a row.
    pub fn computing(&self) -> bool {
        self.reasons.iter().any(|r| matches!(r, Reason::Computing { .. }))
    }
}

/// The verdict of one poll. `checks` and `threads` are the parsed readings or why they could not be read (ignored when the pull
/// request is merged or closed); `unknown_reads` counts the `computing` readings right before this one; `pushed` is the sha KAgent
/// pushed, if known.
pub fn verdict(view: &View, checks: &Result<Vec<CheckRow>, String>, threads: &Result<Threads, String>, unknown_reads: u32, pushed: Option<&str>, now: DateTime<Utc>) -> Status {
    let done = |verdict| finish(verdict, Vec::new(), Vec::new(), view, now);
    match view.state {
        PrState::Merged => return done(Verdict::Merged),
        PrState::Closed => return done(Verdict::Closed),
        PrState::Open | PrState::Unexpected(_) => {}
    }
    let mut reasons = Vec::new();
    let unexpected = |what: &str| Reason::Unexpected { what: what.to_string() };
    if matches!(view.state, PrState::Unexpected(_)) {
        reasons.push(unexpected("pull request state"));
    }
    if view.mergeable == Mergeability::Conflicting || view.merge_state == MergeState::Dirty {
        reasons.push(Reason::Conflict);
    }
    if view.merge_state == MergeState::Behind {
        reasons.push(Reason::Behind);
    }
    match checks {
        Ok(rows) => {
            let failing: Vec<&CheckRow> = rows.iter().filter(|r| matches!(r.bucket, Bucket::Fail | Bucket::Cancel)).collect();
            if !failing.is_empty() {
                let mut names: Vec<String> = failing.iter().map(|r| r.name.clone()).collect();
                names.sort();
                names.dedup();
                let more = names.len().saturating_sub(MAX_NAMES);
                names.truncate(MAX_NAMES);
                reasons.push(Reason::ChecksFailing { names, more });
            }
            let pending = rows.iter().filter(|r| r.bucket == Bucket::Pending).count();
            if pending > 0 {
                reasons.push(Reason::ChecksPending { count: pending });
            }
            if rows.iter().any(|r| matches!(r.bucket, Bucket::Unexpected(_))) {
                reasons.push(unexpected("check bucket"));
            }
        }
        Err(_) => reasons.push(Reason::ChecksUnreadable),
    }
    match &view.review_decision {
        Some(ReviewDecision::ChangesRequested) => reasons.push(Reason::ChangesRequested),
        Some(ReviewDecision::ReviewRequired) => reasons.push(Reason::ReviewRequired),
        Some(ReviewDecision::Unexpected(_)) => reasons.push(unexpected("review decision")),
        Some(ReviewDecision::Approved) | None => {}
    }
    match threads {
        Ok(t) => {
            if t.open > 0 {
                reasons.push(Reason::Threads { open: t.open });
            }
            if t.more {
                reasons.push(Reason::ThreadsMore);
            }
        }
        Err(_) => reasons.push(unexpected("review thread answer")),
    }
    if view.is_draft {
        reasons.push(Reason::Draft);
    }
    if view.mergeable == Mergeability::Unknown || view.merge_state == MergeState::Unknown {
        reasons.push(Reason::Computing { reads: unknown_reads.saturating_add(1) });
    }
    if matches!(view.mergeable, Mergeability::Unexpected(_)) {
        reasons.push(unexpected("mergeable value"));
    }
    if matches!(view.merge_state, MergeState::Unexpected(_)) {
        reasons.push(unexpected("merge state"));
    }
    if view.merge_state == MergeState::Blocked && reasons.is_empty() {
        reasons.push(Reason::BlockedByRule);
    }
    let mut notes = Vec::new();
    if pushed.is_some_and(|p| p != view.head) {
        notes.push(Note::HeadMoved);
    }
    if view.auto_merge {
        notes.push(Note::AutoMerge);
    }
    if view.merge_state == MergeState::Unstable {
        notes.push(Note::NonRequiredFail);
    }
    if checks.as_ref().is_ok_and(|rows| rows.is_empty()) {
        notes.push(Note::NoRequiredChecks);
    }
    let verdict = if reasons.iter().any(Reason::blocking) {
        Verdict::Blocked
    } else if !reasons.is_empty() {
        Verdict::Waiting
    } else {
        let mergeable = view.mergeable == Mergeability::Mergeable;
        let state = matches!(view.merge_state, MergeState::Clean | MergeState::HasHooks | MergeState::Unstable);
        let review = matches!(view.review_decision, None | Some(ReviewDecision::Approved));
        if mergeable && state && review {
            Verdict::Ready
        } else {
            reasons.push(unexpected("combination of states"));
            Verdict::Waiting
        }
    };
    finish(verdict, reasons, notes, view, now)
}

fn finish(verdict: Verdict, reasons: Vec<Reason>, notes: Vec<Note>, view: &View, now: DateTime<Utc>) -> Status {
    let mut s = Status { verdict, reasons, notes, head: view.head.clone(), read_at: now, key: String::new() };
    s.key = key(&s);
    s
}

/// The "never twice for one state" key: SHA-256 of the head, the verdict and the sorted reasons (failing names in, counts out).
pub fn key(s: &Status) -> String {
    let mut parts: Vec<String> = s.reasons.iter().map(Reason::keyed).collect();
    parts.sort();
    parts.dedup();
    sha256_hex(&format!("{}\u{1e}{:?}\u{1e}{}", s.head, s.verdict, parts.join("\u{1e}")))
}

/// The notice's fixed words for `s`.
pub fn headline(repo: &Repo, number: PrNumber, s: &Status) -> String {
    let who = format!("{} #{number}", repo.shown());
    let list = |rs: &[Reason]| rs.iter().map(Reason::phrase).collect::<Vec<_>>().join("; ");
    let none = s.notes.contains(&Note::NoRequiredChecks);
    // Ready with no required checks says so in its own words, so the owner is never told that checks passed.
    let shown: Vec<&str> = s.notes.iter().filter(|n| !(none && s.verdict == Verdict::Ready && **n == Note::NoRequiredChecks)).map(|n| n.phrase()).collect();
    let notes = if shown.is_empty() { String::new() } else { format!(" Note: {}.", shown.join("; ")) };
    let checks = if none { "it has no required checks" } else { "required checks pass" };
    let main = match s.verdict {
        Verdict::Ready => format!("{who} is ready to merge: {checks}, no conflict, no open review thread. KAgent does not merge it."),
        Verdict::Blocked => format!("{who} is blocked: {}.", list(&s.reasons.iter().filter(|r| r.blocking()).cloned().collect::<Vec<_>>())),
        Verdict::Waiting => format!("{who} is waiting: {}.", list(&s.reasons)),
        Verdict::Merged => format!("{who} was merged. KAgent stopped watching it."),
        Verdict::Closed => format!("{who} was closed without a merge."),
    };
    format!("{main}{notes}")
}

/// What a model reads about one watch: the headline, KAgent's task id and the age of the reading.
pub fn sentence(repo: &Repo, number: PrNumber, task: &str, s: &Status, now: DateTime<Utc>) -> String {
    let task = kagent_core::workflow::worktree::clean_line(task, 40);
    let minutes = (now - s.read_at).num_minutes().max(0);
    let age = if minutes == 0 { "just now".to_string() } else { format!("{minutes} min ago") };
    format!("{} (task {task}; read {age})", headline(repo, number, s))
}
