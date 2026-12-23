//! The ladder of a task (workflows.md section 27.7): what it reached, computed from the engine's records (a diff, a command and its exit,
//! a commit hash, a join), never from a worker's words. `ladder_words.rs` turns it into the only words a text may use (section 27.8).

use std::sync::{Arc, OnceLock};

use regex::Regex;
use serde::{Deserialize, Serialize};

use super::checks::CheckOutcome;
use super::engine::Engine;
use super::model::{Run, Task, TaskState};
use crate::protocol::{Message, Role};

/// A test command of a worker's own tool log, as the engine read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ran {
    /// The id of the `shell` call.
    pub call: String,
    /// The command, cut to 200 characters (the worker's words: data).
    pub command: String,
    pub passed: bool,
    /// `12 passed, 1 failed`, when the output says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counts: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rung {
    None,
    Edited,
    Checked,
    Committed,
    Joined,
    Pushed,
    MergedByOwner,
}

impl Rung {
    pub fn word(self) -> &'static str {
        match self {
            Self::None => "nothing recorded",
            Self::Edited => "edited",
            Self::Checked => "checked",
            Self::Committed => "committed",
            Self::Joined => "joined",
            Self::Pushed => "pushed",
            Self::MergedByOwner => "merged by the owner",
        }
    }
}

/// One command whose exit is known: a check KAgent ran, or a test command of the worker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckFact {
    pub name: String,
    /// `kagent` or `worker`.
    pub by: &'static str,
    pub passed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub counts: Option<String>,
    pub round: u32,
}

/// What a task reached, from records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ladder {
    pub rung: Rung,
    /// The files it changed (at most 20) and how many.
    pub edited: Vec<String>,
    pub edited_count: usize,
    pub checks: Vec<CheckFact>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub joined: Option<String>,
    /// The branch KAgent's own push record says was pushed at the task's commit (section 27.7); only then is the rung `pushed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pushed: Option<String>,
    /// Why a finished push in the record does not lift the task: it was a commit other than the task's (plain words of the engine).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub push_note: Option<String>,
    /// Its worker ended (or is idle) and its return is not recorded yet: never counted done.
    pub waiting: bool,
}

impl Ladder {
    /// Every command of `checks` passed (and there is one).
    pub fn tests_pass(&self) -> bool {
        !self.checks.is_empty() && self.checks.iter().all(|c| c.passed)
    }

    pub fn tests_failed(&self) -> bool {
        self.checks.iter().any(|c| !c.passed)
    }
}

/// The words of a test command (workflows.md section 27.7).
const TEST_WORDS: [&str; 19] = ["cargo test", "cargo nextest", "cargo check", "cargo clippy", "pytest", "python -m pytest", "go test", "npm test", "npm run test", "pnpm test", "pnpm run test", "yarn test", "make test", "make check", "ctest", "tsc", "vitest", "jest", "scripts/gate.sh"];

pub fn is_test_command(command: &str) -> bool {
    let c = command.split_whitespace().collect::<Vec<_>>().join(" ");
    TEST_WORDS.iter().any(|w| {
        c.match_indices(w).any(|(i, _)| {
            let before = c[..i].chars().last();
            let after = c[i + w.len()..].chars().next();
            before.is_none_or(|b| !b.is_alphanumeric() && b != '_' && b != '-') && after.is_none_or(|a| !a.is_alphanumeric() && a != '_')
        })
    })
}

/// `12 passed, 1 failed` from a command's output, when it says so.
pub fn counts_of(output: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?i)\b(\d{1,6}) (passed|failed)\b").expect("a valid pattern"));
    let (mut passed, mut failed, mut any) = (0u64, 0u64, false);
    for c in re.captures_iter(output) {
        let n: u64 = c[1].parse().unwrap_or(0);
        any = true;
        if c[2].eq_ignore_ascii_case("passed") { passed += n } else { failed += n }
    }
    any.then(|| format!("{passed} passed, {failed} failed"))
}

/// The test commands of a session's tool log that are not in `known` (call ids already recorded).
pub fn ran_of(messages: &[Message], known: &[String]) -> Vec<Ran> {
    let mut out = Vec::new();
    for m in messages.iter().filter(|m| m.role == Role::Assistant) {
        for call in m.tool_calls.iter().filter(|c| c.name == "shell" && !known.contains(&c.id)) {
            let command = call.input.get("command").and_then(|v| v.as_str()).unwrap_or_default();
            if !is_test_command(command) {
                continue;
            }
            // Only a call whose result is in the log: its exit is known.
            let Some(result) = messages.iter().find(|r| r.role == Role::Tool && r.tool_call_id.as_deref() == Some(call.id.as_str())) else { continue };
            out.push(Ran { call: call.id.clone(), command: crate::agent::children::cut(command.trim(), 200).to_string(), passed: !result.is_error, counts: counts_of(&result.content) });
        }
    }
    out
}

/// The task's worker ended without its return recorded, while the task still works (section 27.7).
pub fn waiting(task: &Task) -> bool {
    if !task.state.is_working() {
        return false;
    }
    let Some(w) = task.workers.iter().filter(|w| w.round == task.round).max_by_key(|w| w.started_at) else { return false };
    if w.ended_at.is_none() {
        return false;
    }
    match w.role.as_str() {
        "implementer" => !task.rounds.iter().any(|r| r.round == task.round),
        "reviewer" => task.rounds.iter().rev().find(|r| r.round == task.round).is_none_or(|r| r.verdict.is_none()),
        _ => false,
    }
}

/// The branch of this task's finished push in KAgent's own push record (`run.pushes`; the state `pushed` and its commit are set only by the push step after git ran), and the
/// note when the finished push was of another commit than `commit`, the one the ladder knows. Nothing a worker writes is read here: a failed,
/// refused, denied or asking entry, another task's entry, a task without a recorded commit and a push of another commit all give no branch.
fn pushed_by_record(run: &Run, task: &Task, commit: Option<&str>) -> (Option<String>, Option<String>) {
    use super::push_step::PushState;
    let Some(e) = run.pushes.iter().find(|e| e.task == task.id && e.state == PushState::Pushed) else { return (None, None) };
    let (Some(at), Some(commit), Some(facts)) = (e.pushed.as_deref(), commit, e.facts.as_ref()) else { return (None, None) };
    if at == commit {
        (Some(facts.branch.clone()), None)
    } else {
        (None, Some(format!("the push of {} was commit {}, not the task's commit {}", plain(&facts.branch), short(at), short(commit))))
    }
}

/// The first 7 characters of a commit id, cut on a character border (never a byte slice: a record read from disk may hold any text).
pub(super) fn short(sha: &str) -> &str {
    sha.char_indices().nth(7).map_or(sha, |(i, _)| &sha[..i])
}

/// A name from KAgent's own record as plain text for a sentence: letters, digits and `/ - _ . +` only, at most 60 characters, anything else
/// (markup, a newline, a control character) becomes `?`.
pub(super) fn plain(s: &str) -> String {
    s.chars().take(60).map(|c| if c.is_alphanumeric() || "/-_.+".contains(c) { c } else { '?' }).collect()
}

/// The ladder of `task` of `run`.
pub fn of(run: &Run, task: &Task) -> Ladder {
    // The checks of the latest round that has any: KAgent's own and the worker's test commands.
    let mut checks = Vec::new();
    if let Some(r) = task.rounds.iter().rev().find(|r| !r.checks.is_empty() || !r.ran.is_empty()) {
        for c in r.checks.iter().filter(|c| matches!(c.outcome, CheckOutcome::Passed | CheckOutcome::Failed | CheckOutcome::TimedOut | CheckOutcome::Signalled)) {
            checks.push(CheckFact { name: c.name.clone(), by: "kagent", passed: c.outcome == CheckOutcome::Passed, exit: c.exit_code, counts: counts_of(&c.tail), round: r.round });
        }
        for x in &r.ran {
            checks.push(CheckFact { name: x.command.clone(), by: "worker", passed: x.passed, exit: None, counts: x.counts.clone(), round: r.round });
        }
    }
    let commit = task.rounds.iter().rev().find_map(|r| r.commit.clone()).or_else(|| run.stack.iter().find(|s| s.task == task.id).and_then(|s| s.commits.first()).map(|c| c.sha.clone()));
    let joined = task.team.as_ref().and_then(|t| t.join.as_ref()).map(|j| j.commit.clone()).filter(|c| !c.is_empty());
    let (pushed, push_note) = pushed_by_record(run, task, commit.as_deref());
    let edited_count = task.changed_files.len();
    let rung = if pushed.is_some() {
        Rung::Pushed
    } else if joined.is_some() {
        Rung::Joined
    } else if commit.is_some() {
        Rung::Committed
    } else if !checks.is_empty() {
        Rung::Checked
    } else if edited_count > 0 {
        Rung::Edited
    } else {
        Rung::None
    };
    Ladder { rung, edited: task.changed_files.iter().take(20).cloned().collect(), edited_count, checks, commit, joined, pushed, push_note, waiting: waiting(task) }
}

/// Every task's ladder, in plan order, for the API.
pub fn all(run: &Run) -> Vec<Ladder> {
    run.tasks.iter().map(|t| of(run, t)).collect()
}

/// Done only from the engine's state, never from a ladder: a waiting task is not done.
pub fn is_done(task: &Task) -> bool {
    task.state == TaskState::Done
}

impl Engine {
    /// The test commands of a subagent worker's own tool log in this round (a coder's commands are not seen by KAgent).
    pub(super) async fn ran_in(self: &Arc<Self>, task: &Task, session: &str) -> Vec<Ran> {
        let known: Vec<String> = task.rounds.iter().flat_map(|r| r.ran.iter().map(|x| x.call.clone())).collect();
        match self.agent.messages(session).await {
            Ok(messages) => ran_of(&messages, &known),
            Err(_) => Vec::new(),
        }
    }
}

#[cfg(test)]
#[path = "ladder_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "ladder_push_tests.rs"]
mod push_tests;
