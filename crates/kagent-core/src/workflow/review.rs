//! The review of one round (workflows.md sections 3.3 and 27): the reviewer returns findings and three axes, the engine judges the
//! repeats of declined findings against evidence it verifies, gives the ids and decides the verdict. The same path serves a subagent, a
//! coding agent and the reviewer member of a team.

use std::sync::Arc;

use chrono::Utc;
use tokio_util::sync::CancellationToken;

use super::checks::CheckOutcome;
use super::definition::Role;
use super::engine::Engine;
use super::findings::{self, Verifiable};
use super::model::{Round, Run, Task, TaskState, Verdict};
use super::prompts;
use super::worker::{Prompt, Stop};
use crate::protocol::{Message, Role as MsgRole};

/// The ids of the failed `shell` calls of a session's tool log.
pub fn failed_calls(messages: &[Message]) -> std::collections::HashSet<String> {
    messages.iter().filter(|m| m.role == MsgRole::Tool && m.is_error && m.tool_name.as_deref() == Some("shell")).filter_map(|m| m.tool_call_id.clone()).collect()
}

impl Engine {
    pub(super) async fn review_stage(self: &Arc<Self>, run: &Run, task: &Task, cancel: &CancellationToken) -> Result<(), Stop> {
        // A team's round is reviewed by a member of another tool, chosen now and recorded (workflows.md section 26.4).
        let team = run.definition.has_team();
        if team && self.reviewer_now(run, task, cancel)?.is_none() {
            return self.nobody_reviews(run, task, cancel);
        }
        let diff = self.task_diff(run, task).await;
        // The checks KAgent ran are facts for the reviewer, their output fenced as data (workflows.md section 16.5).
        // The merge check of its branch is a fact too, fenced, its paths data (workflows.md section 20.5).
        let merge = self.get(&run.id).map(|r| super::conflict_text::for_reviewer(&r.conflicts, &task.id)).unwrap_or_default();
        let facts = self.checks_for_reviewer(run, task).await;
        // A candidate of a comparison: the reviewer is not told who made it (workflows.md section 22.4).
        let fresh = if run.compare.is_some() { self.blind_review_text(run, task, &diff, &facts, &merge) } else { format!("{}{facts}{merge}", prompts::reviewer(&run.goal, task, task.last_report(), &diff)) } + &prompts::event_block(run.event.as_ref());
        let what = format!("Review {}: {}", task.id, task.title);
        let first = self.run_worker(&run.id, &task.id, Role::Reviewer, &what, Prompt { fresh: fresh.clone(), resume: None, skill: None }, task.round, cancel).await?;
        let (review, session) = match super::verdict::parse(&first.text) {
            Ok(v) => (v, first.session),
            Err(problem) => {
                let retry = prompts::verdict_retry(&problem);
                let again = self.run_worker(&run.id, &task.id, Role::Reviewer, &what, Prompt { fresh: format!("{fresh}\n{retry}"), resume: Some((first.session.clone(), retry)), skill: None }, task.round, cancel).await?;
                let review = super::verdict::parse(&again.text).map_err(|p| Stop::Failed(format!("the reviewer did not return a valid review: {p}")))?;
                (review, again.session)
            }
        };
        // What the engine verifies evidence against (section 27.4): this round's checks that did not pass, the reviewer's failed calls.
        let mut proof = Verifiable::default();
        if let Some(r) = task.rounds.iter().rev().find(|r| r.round == task.round) {
            proof.failed_checks = r.checks.iter().filter(|c| matches!(c.outcome, CheckOutcome::Failed | CheckOutcome::TimedOut)).map(|c| c.name.clone()).collect();
        }
        if let Ok(messages) = self.agent.messages(&session).await {
            proof.failed_calls = failed_calls(&messages);
        }
        let (implementer, limit) = (run.definition.step(Role::Implementer).is_some(), run.definition.max_rounds() + task.extra_rounds);
        let now = Utc::now();
        let applied = self.set_task(&run.id, &task.id, cancel, |t| {
            if t.rounds.last().is_none_or(|r| r.verdict.is_some()) {
                t.rounds.push(Round::new(t.round, String::new()));
            }
            t.after_limit = false;
            t.resume_line = None;
            let mut new = review.findings.clone();
            let reopened = findings::judge(t, &mut new, &proof);
            findings::mark_reopened(t, &reopened, now);
            findings::assign_ids(t, &mut new);
            let last = t.rounds.last_mut().expect("a round was just made");
            last.findings = new;
            last.axes = Some(review.axes.clone());
            // The verdict is the engine's: no open `must` finding (section 27.3).
            let verdict = findings::verdict(t);
            t.rounds.last_mut().expect("a round was just made").verdict = Some(verdict);
            match verdict {
                // A team's task is done only when it is in the run's branch.
                Verdict::Pass if team => t.state = TaskState::Joining,
                Verdict::Pass => {
                    t.state = TaskState::Done;
                    t.ended_at = Some(Utc::now());
                }
                // Nobody to send the findings to: the review is the product, and the report lists them.
                Verdict::Changes if !implementer => {
                    t.state = TaskState::Done;
                    t.ended_at = Some(Utc::now());
                }
                Verdict::Changes if t.round >= limit => t.state = TaskState::NeedsOwner,
                Verdict::Changes => {
                    t.round += 1;
                    t.state = TaskState::Changes;
                }
            }
        });
        if !applied {
            return Err(Stop::Interrupted);
        }
        if self.get(&run.id).and_then(|r| r.task(&task.id).map(|t| t.state)) == Some(TaskState::NeedsOwner) {
            self.needs_owner(&run.id, &format!("task {} still has problems after {limit} rounds: keep going, accept it or drop it", task.id));
        }
        Ok(())
    }
}
