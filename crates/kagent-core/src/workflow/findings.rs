//! Findings answered one by one (workflows.md section 27): the engine's ids, the implementer's answers, the declined rule with evidence
//! the engine verifies, the engine's verdict and the owner's reopen. Everything here reads and writes the task's own records.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::model::{Finding, Severity, Task, Verdict};

/// Who made a finding: a reviewer, or the engine (a failing check, a path outside the write-set, a join conflict).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FindingBy {
    #[default]
    Reviewer,
    Engine,
}

impl FindingBy {
    pub fn is_reviewer(&self) -> bool {
        *self == Self::Reviewer
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerKind {
    Fixed,
    Partly,
    Declined,
}

impl AnswerKind {
    pub fn word(self) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::Partly => "partly",
            Self::Declined => "declined",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        match word.to_ascii_lowercase().as_str() {
            "fixed" => Some(Self::Fixed),
            "partly" => Some(Self::Partly),
            "declined" => Some(Self::Declined),
            _ => None,
        }
    }
}

/// The implementer's answer to one finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    pub kind: AnswerKind,
    pub why: String,
    /// The implementer's round that answered it.
    pub round: u32,
}

/// What a reviewer names to reopen a declined finding: only what the engine can verify (section 27.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Evidence {
    /// A check KAgent ran on this round that did not pass.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<String>,
    /// A `shell` call of the reviewer's own session whose result failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReopenBy {
    Owner,
    /// A later finding repeated it with evidence the engine verified (that finding carries it).
    Evidence,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reopen {
    pub at: DateTime<Utc>,
    pub by: ReopenBy,
}

/// What the engine verifies evidence against: the checks of the round under review that did not pass, and the failed `shell` calls of
/// the reviewer's own session.
#[derive(Debug, Clone, Default)]
pub struct Verifiable {
    pub failed_checks: HashSet<String>,
    pub failed_calls: HashSet<String>,
}

impl Verifiable {
    fn verifies(&self, e: &Evidence) -> bool {
        e.check.as_ref().is_some_and(|c| self.failed_checks.contains(c.trim())) || e.call.as_ref().is_some_and(|c| self.failed_calls.contains(c.trim()))
    }
}

/// The number of an id `f12`.
fn number(id: &str) -> Option<u32> {
    id.strip_prefix('f').and_then(|n| n.parse().ok())
}

/// Give every finding without an id the next id of the task (`f1`, `f2`, ...).
pub fn assign_ids(task: &Task, findings: &mut [Finding]) {
    let mut next = task.rounds.iter().flat_map(|r| r.findings.iter()).chain(findings.iter()).filter_map(|f| number(&f.id)).max().unwrap_or(0);
    for f in findings.iter_mut().filter(|f| f.id.is_empty()) {
        next += 1;
        f.id = format!("f{next}");
    }
}

/// Mark findings as the engine's own.
pub fn by_engine(mut findings: Vec<Finding>) -> Vec<Finding> {
    for f in &mut findings {
        f.by = FindingBy::Engine;
    }
    findings
}

/// Is `f` (with an id) open: a `must` that is not held and has no answer, of the latest round that has findings with ids, or reopened
/// by the owner.
fn is_open(f: &Finding, latest: Option<u32>, round: u32) -> bool {
    if f.severity != Severity::Must || f.held.is_some() || f.answer.is_some() {
        return false;
    }
    f.reopened.as_ref().is_some_and(|r| r.by == ReopenBy::Owner) || latest == Some(round)
}

/// The findings that go back to the implementer (section 27.5). A finding of a run written before ids (no id) is open as before: a
/// `must` of the last round.
pub fn open(task: &Task) -> Vec<&Finding> {
    let latest = task.rounds.iter().rev().find(|r| r.findings.iter().any(|f| !f.id.is_empty())).map(|r| r.round);
    let mut out = Vec::new();
    for (i, r) in task.rounds.iter().enumerate() {
        let last = i + 1 == task.rounds.len();
        for f in &r.findings {
            if f.id.is_empty() {
                if last && f.severity == Severity::Must && f.held.is_none() {
                    out.push(f);
                }
            } else if is_open(f, latest, r.round) {
                out.push(f);
            }
        }
    }
    out
}

/// The engine's verdict from the task's records: `changes` while a `must` finding is open.
pub fn verdict(task: &Task) -> Verdict {
    if open(task).is_empty() { Verdict::Pass } else { Verdict::Changes }
}

/// The findings of the task the implementer declined (and the owner did not reopen).
fn declined(task: &Task) -> Vec<&Finding> {
    task.rounds.iter().flat_map(|r| r.findings.iter()).filter(|f| f.answer.as_ref().is_some_and(|a| a.kind == AnswerKind::Declined)).collect()
}

const STOP: [&str; 9] = ["the", "and", "for", "not", "this", "that", "with", "should", "must"];

fn words(text: &str) -> HashSet<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| w.chars().count() >= 3 && !STOP.contains(w)).map(str::to_string).collect()
}

/// The declined finding `f` repeats: named by `repeats`, or the same file and at least 60 % of the same words.
fn repeat_of<'a>(declined: &[&'a Finding], f: &Finding) -> Option<&'a Finding> {
    if let Some(id) = f.repeats.as_deref() {
        return declined.iter().copied().find(|d| d.id == id);
    }
    let mine = words(&f.what);
    declined.iter().copied().find(|d| {
        let theirs = words(&d.what);
        let smaller = mine.len().min(theirs.len());
        d.file.trim() == f.file.trim() && smaller > 0 && mine.intersection(&theirs).count() * 10 >= smaller * 6
    })
}

/// A review's new findings, judged against the task's declined ones: a repeat without verified evidence is held; one with evidence
/// reopens the declined finding (marked on it). Returns the ids of the declined findings reopened by evidence.
pub fn judge(task: &Task, findings: &mut [Finding], proof: &Verifiable) -> Vec<String> {
    let declined = declined(task);
    let mut reopened = Vec::new();
    for f in findings.iter_mut().filter(|f| f.by.is_reviewer()) {
        let Some(d) = repeat_of(&declined, f) else {
            // A `repeats` that names no declined finding is kept as written: the finding is judged as new.
            continue;
        };
        f.repeats = Some(d.id.clone());
        match f.evidence.as_ref().filter(|e| proof.verifies(e)) {
            Some(_) => reopened.push(d.id.clone()),
            None => f.held = Some(format!("repeats declined {} without evidence KAgent could verify", d.id)),
        }
    }
    reopened
}

/// Mark the declined findings that evidence reopened.
pub fn mark_reopened(task: &mut Task, ids: &[String], now: DateTime<Utc>) {
    for f in task.rounds.iter_mut().flat_map(|r| r.findings.iter_mut()).filter(|f| ids.contains(&f.id)) {
        f.reopened = Some(Reopen { at: now, by: ReopenBy::Evidence });
    }
}

/// Record the implementer's answers on the findings they answer.
pub fn record_answers(task: &mut Task, answers: &[(String, AnswerKind, String)], round: u32) {
    for f in task.rounds.iter_mut().flat_map(|r| r.findings.iter_mut()) {
        if let Some((_, kind, why)) = answers.iter().find(|(id, _, _)| *id == f.id) {
            if let Some(old) = f.answer.take() {
                f.earlier.push(old);
            }
            f.answer = Some(Answer { kind: *kind, why: why.clone(), round });
        }
    }
}

/// The owner reopens a declined finding: its answer goes to its history and it is open again. `Err` says why not.
pub fn reopen(task: &mut Task, id: &str, now: DateTime<Utc>) -> Result<(), String> {
    let f = task.rounds.iter_mut().flat_map(|r| r.findings.iter_mut()).find(|f| !f.id.is_empty() && f.id == id).ok_or_else(|| format!("no finding '{id}' in task {}", task.id))?;
    if f.answer.as_ref().is_none_or(|a| a.kind != AnswerKind::Declined) {
        return Err(format!("finding {id} is not declined: only a declined finding is reopened"));
    }
    let old = f.answer.take().expect("checked");
    f.earlier.push(old);
    f.reopened = Some(Reopen { at: now, by: ReopenBy::Owner });
    Ok(())
}

/// A finding's state in words, for the page and the reports.
pub fn state_word(f: &Finding) -> &'static str {
    if f.held.is_some() {
        "held: repeat without evidence"
    } else if let Some(a) = &f.answer {
        match a.kind {
            AnswerKind::Declined => "declined (resolved)",
            _ => "answered",
        }
    } else if f.reopened.as_ref().is_some_and(|r| r.by == ReopenBy::Owner) {
        "reopened"
    } else if f.severity == Severity::Should {
        "should"
    } else {
        "open"
    }
}

#[cfg(test)]
#[path = "findings_tests.rs"]
mod tests;
