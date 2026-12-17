//! One task of a run (workflows.md section 3.3): implement, review, send the findings back, until the reviewer passes it, the
//! rounds are used up (then the owner decides) or a worker fails. The loop reads the task's persisted state each time round, so
//! a task that was interrupted starts again where it was.

use std::sync::Arc;

use chrono::Utc;
use tokio_util::sync::CancellationToken;

use super::attempts::{transient_reason, Retried};
use super::definition::Role;
use super::engine::Engine;
use super::model::{Finding, Round, Run, Task, TaskState, Verdict};
use super::budget;
use super::prompts;
use super::worker::{Prompt, Stop};

/// The words of the transient reason of an error.
fn transient_kind(why: &str) -> &'static str {
    transient_reason(why).unwrap_or("a transient failure")
}

/// A round of the implementer is recorded with the engine's checks (workflows.md section 16.5): a check that is no longer approved
/// fails the task; a required one that did not pass sends the task back as the reviewer's `changes` would, within the same round
/// limit, without a reviewer; else the reviewer is next.
pub(super) fn after_checks(t: &mut Task, mut round: Round, limit: u32) {
    let n = round.round;
    for c in &round.checks {
        if t.attempts.last().is_some_and(|a| a.checks.len() < 40) {
            let a = t.attempts.last_mut().expect("checked");
            a.checks.push(super::attempts::AttemptCheck { round: n, name: c.name.clone(), outcome: c.outcome });
        }
    }
    let revoked: Vec<String> = round.checks.iter().filter(|c| c.required && c.outcome == super::checks::CheckOutcome::NotApproved).map(|c| c.name.clone()).collect();
    // No sandbox for a sandboxed project: the implementer cannot fix that; the task fails and says why (workflows.md section 23.6).
    let unsandboxed: Vec<&super::checks::CheckResult> = round.checks.iter().filter(|c| c.required && c.outcome == super::checks::CheckOutcome::NoSandbox).collect();
    let blocking: Vec<Finding> = round.checks.iter().filter(|c| c.blocks()).map(super::checks::facts::finding).collect();
    if let Some(first) = unsandboxed.first() {
        let names: Vec<String> = unsandboxed.iter().map(|c| c.name.clone()).collect();
        t.error = format!("check {} did not run: {}; fix it, or set the project to not sandboxed on Settings -> Workflows and approve again, then Retry", names.join(", "), first.reason);
        t.rounds.push(round);
        t.state = TaskState::Failed;
        t.ended_at = Some(Utc::now());
    } else if !revoked.is_empty() {
        t.rounds.push(round);
        t.state = TaskState::Failed;
        t.error = format!("check {} is no longer approved for this project: approve it again and Retry", revoked.join(", "));
        t.ended_at = Some(Utc::now());
    } else if !blocking.is_empty() {
        round.verdict = Some(Verdict::Changes);
        round.findings = blocking;
        t.rounds.push(round);
        if t.round >= limit {
            t.state = TaskState::NeedsOwner;
        } else {
            t.round += 1;
            t.state = TaskState::Changes;
        }
    } else {
        t.rounds.push(round);
        t.state = TaskState::InReview;
    }
}

impl Engine {
    pub(super) async fn task_loop(self: &Arc<Self>, run_id: &str, task_id: &str, cancel: &CancellationToken) {
        loop {
            if cancel.is_cancelled() {
                return;
            }
            let Some(run) = self.get(run_id) else { return };
            let Some(task) = run.task(task_id).cloned() else { return };
            let implementer = run.definition.step(Role::Implementer).is_some();
            // A task that is about to get a worker has an attempt open (workflows.md section 15.1).
            if self.ensure_attempt(&run, &task, cancel) {
                continue;
            }
            let next = match task.state {
                TaskState::Waiting => {
                    let applied = self.set_task(run_id, task_id, cancel, |t| {
                        t.state = if implementer { TaskState::Implementing } else { TaskState::InReview };
                        t.round = 1;
                        t.started_at = Some(Utc::now());
                    });
                    if applied { Ok(()) } else { Err(Stop::Interrupted) }
                }
                TaskState::Implementing | TaskState::Changes => self.implement_stage(&run, &task, cancel).await,
                TaskState::InReview => self.review_stage(&run, &task, cancel).await,
                // A team's task that passed goes into the run's branch (workflows.md section 26.5).
                TaskState::Joining => self.join_stage(&run, &task, cancel).await,
                _ => return,
            };
            match next {
                Ok(()) => {}
                Err(Stop::Interrupted) => return,
                Err(Stop::Limited(hit)) => {
                    self.park_task(run_id, task_id, cancel, &hit);
                    return;
                }
                // A budget or a stall: the task waits for the owner (workflows.md section 17.5).
                Err(Stop::Budget(hold)) => {
                    self.park_hold(run_id, task_id, cancel, &hold);
                    return;
                }
                // One new attempt after a transient failure of a subagent, then the task fails (workflows.md section 15.2).
                Err(Stop::Transient(why)) => match self.auto_retry(run_id, task_id, cancel, &why, transient_kind(&why)) {
                    Retried::Again(_) => {}
                    Retried::Failed | Retried::Gone => return,
                },
                Err(Stop::Failed(why)) => {
                    self.set_task(run_id, task_id, cancel, |t| {
                        t.state = TaskState::Failed;
                        t.error = why.clone();
                        t.ended_at = Some(Utc::now());
                    });
                    return;
                }
            }
        }
    }

    async fn implement_stage(self: &Arc<Self>, run: &Run, task: &Task, cancel: &CancellationToken) -> Result<(), Stop> {
        // `isolation: worktree`: the task's own folder and branch first (workflows.md section 13.6).
        let made;
        let task = if run.definition.isolated() && task.worktree.is_none() {
            self.ensure_worktree(run, task, cancel).await?;
            made = self.get(&run.id).and_then(|r| r.task(&task.id).cloned()).ok_or(Stop::Interrupted)?;
            &made
        } else {
            task
        };
        let deps: Vec<(&Task, String)> = task.depends_on.iter().filter_map(|d| run.task(d)).map(|d| (d, d.last_report().to_string())).collect();
        let findings: Vec<&Finding> = if task.state == TaskState::Changes { task.open_findings() } else { Vec::new() };
        let restarted = task.workers.iter().any(|w| w.role == Role::Implementer.word() && w.round == task.round) && task.rounds.iter().all(|r| r.round != task.round);
        // A brief without what done means fails its worker before it starts (agent-loop.md F.1).
        let fresh = prompts::implementer(&run.goal, task, &prompts::dependency_lines(&deps), &findings, restarted, &budget::task_limits(run, &task.id, Role::Implementer)).map_err(|why| Stop::Failed(format!("the implementer could not start: {why}")))?;
        // The same implementer session goes on with the findings (workflows.md section 3.3), when it still can.
        // A worker of an earlier attempt is not resumed: a new attempt starts a new worker (workflows.md section 15.1).
        let last = task.workers.iter().rev().find(|w| w.role == Role::Implementer.word() && w.attempt == task.attempt_n()).map(|w| w.session.clone());
        // After a usage limit the same session goes on with one line (workflows.md section 13.2); else with the findings.
        let resume = if let Some(line) = task.resume_line.clone() {
            last.map(|s| (s, line))
        } else if task.after_limit {
            last.map(|s| (s, super::park::RESET_LINE.to_string()))
        } else {
            last.filter(|_| task.state == TaskState::Changes).map(|s| (s, prompts::findings_back(task.round, &findings)))
        };
        let what = format!("Implement {}: {}", task.id, task.title);
        // HEAD and, in a shared folder, the baseline of a task with a write-set (workflows.md section 25.6).
        let head = self.round_start(run, task).await;
        let out = self.run_worker(&run.id, &task.id, Role::Implementer, &what, Prompt { fresh, resume }, task.round, cancel).await?;
        let round = task.round;
        // The diff check before the round is accepted: a shell command can write too. Nothing is committed or checked then.
        let outside = self.outside(run, &task.id, head.as_deref()).await;
        if !outside.is_empty() {
            return self.refuse_round(run, task, round, out.text, outside, cancel);
        }
        // What the round left in the worktree is committed by KAgent, so the branch holds it (workflows.md section 13.6).
        self.commit_round(run, task, round).await?;
        // Which branches its work would not merge cleanly with: facts for the reviewer and the owner (workflows.md section 20).
        self.check_conflicts(&run.id, Some(task.id.clone()), Some(cancel)).await;
        // The project's checks, run by the engine itself, before any reviewer (workflows.md section 16).
        let checks = if run.definition.checks.is_empty() { Vec::new() } else { self.run_checks(run, task, round, cancel).await? };
        let limit = run.definition.max_rounds() + task.extra_rounds;
        let applied = self.set_task(&run.id, &task.id, cancel, |t| {
            for f in &out.changed {
                if !t.changed_files.contains(f) {
                    t.changed_files.push(f.clone());
                }
            }
            t.after_limit = false;
            t.resume_line = None;
            after_checks(t, Round { round, report: out.text.clone(), verdict: None, findings: Vec::new(), checks: checks.clone() }, limit);
        });
        if !applied {
            return Err(Stop::Interrupted);
        }
        if self.get(&run.id).and_then(|r| r.task(&task.id).map(|t| t.state)) == Some(TaskState::NeedsOwner) {
            self.needs_owner(&run.id, &format!("task {}: a required check still fails after {limit} rounds: keep going, accept it or drop it", task.id));
        }
        Ok(())
    }

    /// A round that changed what its write-set does not cover: recorded, and sent back as a failing check would be; a commit the task
    /// may not make goes to the owner at once (the worker cannot undo it within its actions).
    fn refuse_round(&self, run: &Run, task: &Task, round: u32, report: String, outside: super::writeset_check::Outside, cancel: &CancellationToken) -> Result<(), Stop> {
        let findings: Vec<Finding> = outside
            .paths
            .iter()
            .map(|p| Finding { severity: super::model::Severity::Must, file: p.clone(), line: 0, what: format!("{p} is outside may_change"), why: "undo the change, or keep it out and report it as a proposal".into() })
            .collect();
        for p in &outside.paths {
            self.record_refusal(&run.id, &task.id, "diff", "", p, &format!("{p} is outside may_change: the round was not accepted"));
        }
        if let Some((from, to)) = &outside.committed {
            self.record_refusal(&run.id, &task.id, "diff", "", "", &format!("the worker committed ({} to {}): this task's actions do not include commit", &from[..from.len().min(12)], &to[..to.len().min(12)]));
        }
        let limit = run.definition.max_rounds() + task.extra_rounds;
        let committed = outside.committed.is_some();
        let applied = self.set_task(&run.id, &task.id, cancel, |t| {
            t.rounds.push(Round { round, report, verdict: Some(Verdict::Changes), findings, checks: Vec::new() });
            t.after_limit = false;
            t.resume_line = None;
            if committed || t.round >= limit {
                t.state = TaskState::NeedsOwner;
            } else {
                t.round += 1;
                t.state = TaskState::Changes;
            }
        });
        if !applied {
            return Err(Stop::Interrupted);
        }
        if self.get(&run.id).and_then(|r| r.task(&task.id).map(|t| t.state)) == Some(TaskState::NeedsOwner) {
            let why = if committed { "its worker committed, which the task's actions do not allow" } else { "it still changes files outside its write-set" };
            self.needs_owner(&run.id, &format!("task {}: {why}: keep going, accept it or drop it", task.id));
        }
        Ok(())
    }

    async fn review_stage(self: &Arc<Self>, run: &Run, task: &Task, cancel: &CancellationToken) -> Result<(), Stop> {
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
        let fresh = if run.compare.is_some() { self.blind_review_text(run, task, &diff, &facts, &merge) } else { format!("{}{facts}{merge}", prompts::reviewer(&run.goal, task, task.last_report(), &diff)) };
        let what = format!("Review {}: {}", task.id, task.title);
        let first = self.run_worker(&run.id, &task.id, Role::Reviewer, &what, Prompt { fresh: fresh.clone(), resume: None }, task.round, cancel).await?;
        let (verdict, findings) = match super::verdict::parse(&first.text) {
            Ok(v) => v,
            Err(problem) => {
                let retry = prompts::verdict_retry(&problem);
                let again = self.run_worker(&run.id, &task.id, Role::Reviewer, &what, Prompt { fresh: format!("{fresh}\n{retry}"), resume: Some((first.session.clone(), retry)) }, task.round, cancel).await?;
                super::verdict::parse(&again.text).map_err(|p| Stop::Failed(format!("the reviewer did not return a valid verdict: {p}")))?
            }
        };
        let (implementer, limit) = (run.definition.step(Role::Implementer).is_some(), run.definition.max_rounds() + task.extra_rounds);
        let applied = self.set_task(&run.id, &task.id, cancel, |t| {
            if t.rounds.last().is_none_or(|r| r.verdict.is_some()) {
                t.rounds.push(Round { round: t.round, report: String::new(), verdict: None, findings: Vec::new(), checks: Vec::new() });
            }
            t.after_limit = false;
            t.resume_line = None;
            let last = t.rounds.last_mut().expect("a round was just made");
            last.verdict = Some(verdict);
            last.findings = findings;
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
