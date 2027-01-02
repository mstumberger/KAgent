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
use super::answers::Answered;
use super::protect_gate::Touched;
use super::protect_run::not_read;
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
    let mut blocking: Vec<Finding> = round.checks.iter().filter(|c| c.blocks()).map(super::checks::facts::finding).collect();
    super::findings::assign_ids(t, &mut blocking);
    if let Some(first) = unsandboxed.first() {
        let names: Vec<String> = unsandboxed.iter().map(|c| c.name.clone()).collect();
        t.error = format!("check {} did not run: {}; fix it, or set the project to not sandboxed on Settings -> Workflows -> Sandbox and approve again, then Retry", names.join(", "), first.reason);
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
        round.accepted = true;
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
        let fresh = prompts::implementer(&run.goal, task, &prompts::dependency_lines(&deps), &findings, restarted, &budget::task_limits(run, &task.id, Role::Implementer), &super::protect::patterns(&run.protected)).map_err(|why| Stop::Failed(format!("the implementer could not start: {why}")))? + &prompts::event_block(run.event.as_ref());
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
        self.protect_round_start(&run.id, &task.id).await?;
        let sent = prompts::answer_ids(&findings);
        let first = self.run_worker(&run.id, &task.id, Role::Implementer, &what, Prompt { fresh: fresh.clone(), resume, skill: None }, task.round, cancel).await?;
        let round = task.round;
        // Every finding id is answered (workflows.md section 27.2); a return that misses one twice is not accepted.
        let (out, answers) = match self.implementer_answers(super::answers::Asked { run: &run.id, task: &task.id, what: &what, fresh: &fresh, round }, &sent, first, cancel).await? {
            Answered::Kept(out, answers) => (out, answers),
            // Every way out of a round tells what it did to the protected paths (section 31.3).
            Answered::Missing(out, gone) => {
                let touched = self.protect_look(&run.id, &task.id).await.map_err(not_read)?;
                return self.unanswered(run, task, Round { answers_missing: gone, ..Round::new(round, out.text) }, &touched, cancel);
            }
        };
        // The worker's own test commands, from its tool log (section 27.7).
        let ran = self.ran_in(task, &out.session).await;
        // The diff check before the round is accepted: a shell command can write too. Nothing is committed or checked then.
        let outside = self.outside(run, &task.id, head.as_deref()).await;
        // The folder could not be read without running a program of the repository: nothing is accepted or committed.
        if let Some(why) = &outside.not_read {
            return Err(Stop::Failed(format!("the diff check of the round did not run: {why}")));
        }
        if !outside.is_empty() {
            let touched = self.protect_look(&run.id, &task.id).await.map_err(not_read)?;
            return self.refuse_round(run, task, Round::new(round, out.text), outside, &touched, cancel);
        }
        // The protected paths of the run, read again: nothing is committed or checked when one changed (workflows.md section 31.3).
        if self.protect_gate(run, task, round, &out.text, cancel).await? {
            return Ok(());
        }
        // What the round left in the worktree is committed by KAgent, so the branch holds it (workflows.md section 13.6).
        let commit = self.commit_round(run, task, round).await?;
        // What is accepted is the commit: it holds the protected paths as they were, or the round is not accepted and nothing is checked.
        let touched = self.protect_committed(&run.id, &task.id).await.map_err(not_read)?;
        if !touched.is_empty() {
            return self.refuse_protected(run, task, Round { commit, ran, ..Round::new(round, out.text) }, &touched, " (the commit of the round holds another content)", cancel);
        }
        // Which branches its work would not merge cleanly with: facts for the reviewer and the owner (workflows.md section 20).
        self.check_conflicts(&run.id, Some(task.id.clone()), Some(cancel)).await;
        // The project's checks, run by the engine itself, before any reviewer (workflows.md section 16).
        let (checks, touched) = if run.definition.checks.is_empty() { Default::default() } else { self.run_checks(run, task, round, cancel).await? };
        let record = Round { checks, commit, ran, ..Round::new(round, out.text.clone()) };
        if !touched.is_empty() {
            return self.refuse_protected(run, task, record, &touched, " (it changed while the project's checks ran)", cancel);
        }
        let limit = run.definition.max_rounds() + task.extra_rounds;
        let applied = self.set_task(&run.id, &task.id, cancel, |t| {
            for f in &out.changed {
                if !t.changed_files.contains(f) {
                    t.changed_files.push(f.clone());
                }
            }
            t.after_limit = false;
            t.resume_line = None;
            super::findings::record_answers(t, &answers, round);
            after_checks(t, record, limit);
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
    fn refuse_round(&self, run: &Run, task: &Task, record: Round, outside: super::writeset_check::Outside, touched: &Touched, cancel: &CancellationToken) -> Result<(), Stop> {
        let mut findings: Vec<Finding> = outside.paths.iter().map(|p| Finding::engine(p.clone(), 0, format!("{p} is outside may_change"), "undo the change, or keep it out and report it as a proposal".into())).collect();
        let (protected, again) = self.protect_beside(run, task, touched);
        findings.extend(protected);
        super::findings::assign_ids(task, &mut findings);
        for p in &outside.paths {
            self.record_refusal(&run.id, &task.id, "diff", "", p, &format!("{p} is outside may_change: the round was not accepted"));
        }
        if let Some((from, to)) = &outside.committed {
            self.record_refusal(&run.id, &task.id, "diff", "", "", &format!("the worker committed ({} to {}): this task's actions do not include commit", &from[..from.len().min(12)], &to[..to.len().min(12)]));
        }
        let limit = run.definition.max_rounds() + task.extra_rounds;
        let committed = outside.committed.is_some();
        let applied = self.set_task(&run.id, &task.id, cancel, |t| {
            t.rounds.push(Round { verdict: Some(Verdict::Changes), findings, ..record });
            t.after_limit = false;
            t.resume_line = None;
            if committed || again || t.round >= limit {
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
            self.needs_owner(&run.id, &format!("task {}: {why}{}: keep going, accept it or drop it", task.id, touched.also()));
        }
        Ok(())
    }
}

impl Engine {
    /// A return that still misses finding ids after the one retry (workflows.md section 27.2): the round is recorded with them and not
    /// accepted (nothing is committed or checked), and the owner decides.
    fn unanswered(&self, run: &Run, task: &Task, record: Round, touched: &Touched, cancel: &CancellationToken) -> Result<(), Stop> {
        let ids = record.answers_missing.join(", ");
        let (mut findings, _) = self.protect_beside(run, task, touched);
        super::findings::assign_ids(task, &mut findings);
        let verdict = (!findings.is_empty()).then_some(Verdict::Changes);
        let applied = self.set_task(&run.id, &task.id, cancel, |t| {
            t.rounds.push(Round { findings, verdict, ..record });
            t.after_limit = false;
            t.resume_line = None;
            t.state = TaskState::NeedsOwner;
        });
        if !applied {
            return Err(Stop::Interrupted);
        }
        self.needs_owner(&run.id, &format!("task {}: the implementer did not answer finding {ids}{}: one more round, accept it or drop it", task.id, touched.also()));
        Ok(())
    }
}
