//! The side by side of a comparison (workflows.md section 22.5): facts only, one entry per labelled candidate. A winner, a score, a rank,
//! a price and a conflict between candidates are not computed. The mapping label to worker is in the answer only when asked for.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde::Serialize;

use super::{CandidateState, CompareState, Comparison, WorkerSpec};
use crate::workflow::budget::Limits;
use crate::workflow::definition::Role;
use crate::workflow::engine::Engine;
use crate::workflow::gitrun::Git;
use crate::workflow::model::{EngineChecks, Finding, PendingCheck, Run, RunBase, Task, TaskState, Verdict};
use crate::workflow::scorecard::ParkCount;
use crate::workflow::usage::Totals;

/// What git says the branch changed against the base.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Lines {
    pub files: u32,
    pub added: u32,
    pub removed: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidateFacts {
    pub label: String,
    /// `queued`, `started`, `stopped` or `failed` (a word of the engine).
    pub state: CandidateState,
    pub reason: String,
    pub run: Option<String>,
    pub run_state: Option<RunState>,
    /// The task's state word, e.g. `done`, `in review`, `parked`.
    pub task_state: Option<String>,
    pub done: bool,
    pub accepted: bool,
    pub rounds: u32,
    /// The reviewer's last verdict and its findings (words of the reviewer: data).
    pub verdict: Option<Verdict>,
    pub findings: Vec<Finding>,
    pub checks: Option<EngineChecks>,
    pub branch: Option<String>,
    pub lines: Option<Lines>,
    /// What the implementer's workers used, and what every worker of the task used (null = not reported).
    pub usage: Totals,
    pub task_usage: Totals,
    pub parks: ParkCount,
    /// Why the task waits for the owner (a budget, a stall), when it does.
    pub waiting: Option<String>,
    pub error: String,
    /// The mapping: present only with `reveal` (the owner's switch).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker: Option<WorkerSpec>,
}

pub type RunState = crate::workflow::model::RunState;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComparisonView {
    pub id: String,
    pub project: String,
    pub workflow: String,
    pub title: String,
    pub goal: String,
    pub state: CompareState,
    pub reason: String,
    pub base: RunBase,
    pub budget: Limits,
    pub kept: Option<String>,
    pub halted: bool,
    pub pending_checks: Vec<PendingCheck>,
    pub candidates: Vec<CandidateFacts>,
    pub created_at: DateTime<Utc>,
}

/// `git diff --numstat` read: files, lines added, lines removed (a binary file counts as a file only).
pub fn parse_numstat(text: &str) -> Lines {
    let mut out = Lines::default();
    for line in text.lines() {
        let mut p = line.splitn(3, '\t');
        let (Some(a), Some(r), Some(_)) = (p.next(), p.next(), p.next()) else { continue };
        out.files += 1;
        out.added = out.added.saturating_add(a.parse().unwrap_or(0));
        out.removed = out.removed.saturating_add(r.parse().unwrap_or(0));
    }
    out
}

fn implementer_usage(t: &Task) -> Totals {
    let mut sum = Totals::default();
    for w in t.workers.iter().filter(|w| w.role == Role::Implementer.word()) {
        sum.merge(&w.usage);
    }
    sum
}

fn parks(t: &Task) -> ParkCount {
    t.parked.values().fold(ParkCount::default(), |a, p| ParkCount { limit: a.limit + p.limit, budget: a.budget + p.budget, stall: a.stall + p.stall })
}

fn facts_of(c: &Comparison, k: &super::Candidate, run: Option<&Run>, lines: Option<Lines>, reveal: bool) -> CandidateFacts {
    let task = run.and_then(|r| r.tasks.first());
    let last = task.and_then(|t| t.rounds.iter().rev().find(|r| r.verdict.is_some()));
    CandidateFacts {
        label: k.label.clone(),
        state: k.state,
        reason: k.reason.clone(),
        run: k.run.clone(),
        run_state: run.map(|r| r.state),
        task_state: task.map(|t| t.state.word().to_string()),
        done: task.is_some_and(|t| t.state == TaskState::Done),
        accepted: task.is_some_and(|t| t.accepted),
        rounds: task.map_or(0, |t| t.rounds.len() as u32),
        verdict: last.and_then(|r| r.verdict),
        findings: last.map(|r| r.findings.clone()).unwrap_or_default(),
        checks: task.and_then(crate::workflow::checks::step::engine_checks),
        branch: task.and_then(|t| t.worktree.as_ref().map(|w| w.branch.clone())),
        lines,
        usage: task.map(implementer_usage).unwrap_or_default(),
        task_usage: task.map(|t| t.usage.clone()).unwrap_or_default(),
        parks: task.map(parks).unwrap_or_default(),
        waiting: task.and_then(Engine::hold_of).map(|h| h.reason()),
        error: task.map(|t| t.error.clone()).unwrap_or_default(),
        worker: reveal.then(|| c.candidate(&k.label).map(|k| k.worker.clone())).flatten(),
    }
}

impl Engine {
    /// The comparison with the facts of each candidate, read now (git included, through the guard's `diff`).
    pub async fn comparison_view(self: &Arc<Self>, id: &str, reveal: bool) -> Option<ComparisonView> {
        let c = self.comparison(id)?;
        let mut candidates = Vec::new();
        for k in &c.candidates {
            let run = k.run.as_deref().and_then(|r| self.get(r));
            let tree = run.as_ref().and_then(|r| r.tasks.first()).and_then(|t| t.worktree.clone());
            let lines = match tree {
                Some(tree) => {
                    let (project, base, branch) = (c.project.clone(), tree.base_sha.clone(), format!("refs/heads/{}", tree.branch));
                    tokio::task::spawn_blocking(move || {
                        Git::new(&project).run("diff", &["--numstat", "--no-renames", "--no-ext-diff", "--no-textconv", &base, &branch]).ok().filter(|o| o.success).map(|o| parse_numstat(&o.stdout))
                    })
                    .await
                    .ok()
                    .flatten()
                }
                None => None,
            };
            candidates.push(facts_of(&c, k, run.as_ref(), lines, reveal));
        }
        Some(ComparisonView {
            state: self.comparison_state(&c),
            id: c.id.clone(),
            project: c.project.clone(),
            workflow: c.workflow.clone(),
            title: c.title.clone(),
            goal: c.goal.clone(),
            reason: c.reason.clone(),
            base: c.base.clone(),
            budget: c.budget,
            kept: c.kept.clone(),
            halted: c.halted,
            pending_checks: c.pending_checks.clone(),
            candidates,
            created_at: c.created_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numstat_counts_files_and_lines_and_a_binary_file_adds_no_lines() {
        let l = parse_numstat("3\t1\ta.rs\n-\t-\timg.png\n10\t0\tdir/b.rs\n\ngarbage\n");
        assert_eq!(l, Lines { files: 3, added: 13, removed: 1 });
        assert_eq!(parse_numstat(""), Lines::default());
    }
}
