//! The engine's side of the protected paths of a run (workflows.md section 31, security work): what the guards of the workers read, the
//! base of a task, and the check before a round is accepted. What cannot be read is never accepted.

use std::path::PathBuf;
use std::sync::{Arc, Weak};

use tokio_util::sync::CancellationToken;

use super::engine::{Engine, EngineError};
use super::model::{Finding, Round, Run, Task, TaskState, Verdict};
use super::protect::{self, By, Source};
use super::protect_walk::{changed, grow, snapshot, Snapshot};
use super::worker::Stop;

/// Findings and records of one round at most; the rest is counted.
const MAX_NAMED: usize = 50;

async fn read(dir: String, patterns: Vec<String>) -> Result<Snapshot, String> {
    tokio::task::spawn_blocking(move || snapshot(&PathBuf::from(dir), &patterns)).await.unwrap_or_else(|e| Err(format!("the reading was cut short: {e}")))
}

/// What `patterns` match in `project` now. Refuses patterns that cover too much of it, or something that cannot be read.
pub(super) async fn readable(project: &str, patterns: &[String]) -> Result<Snapshot, EngineError> {
    read(project.to_string(), patterns.to_vec()).await.map_err(|why| EngineError::Invalid(format!("protect: {why}")))
}

fn not_read(why: String) -> Stop {
    Stop::Failed(format!("the protected paths of the run could not be checked, so nothing was accepted: {why}"))
}

impl Engine {
    /// The protected patterns of a run as they are when they are asked for.
    pub(super) fn protected_of(self: &Arc<Self>, run: &str) -> Source {
        let (me, id): (Weak<Engine>, String) = (Arc::downgrade(self), run.to_string());
        Arc::new(move || me.upgrade()?.get(&id).map(|r| protect::patterns(&r.protected)))
    }

    /// The owner protects more paths of a run that has not ended (section 31.1). They are added with their base, in one step, to the run
    /// and to every task that has started; there is no way to take one away.
    pub async fn protect_add(&self, id: &str, patterns: &[String]) -> Result<Run, EngineError> {
        if patterns.is_empty() {
            return Err(EngineError::Invalid(format!("protect: 1 to {} patterns", protect::MAX_STEP)));
        }
        if let Some(why) = protect::list_problem(patterns) {
            return Err(EngineError::Invalid(why));
        }
        let _one = self.protect_lock.lock().await;
        let run = self.get(id).ok_or_else(|| EngineError::NotFound(format!("no run '{id}'")))?;
        let ended = |r: &Run| EngineError::Conflict(format!("the run is {}: a protection is added while a run goes", r.state.word()));
        if run.state.is_final() {
            return Err(ended(&run));
        }
        let mut all = run.protected.clone();
        protect::add(&mut all, patterns, By::Owner, self.now());
        if all.len() > protect::MAX_RUN {
            return Err(EngineError::Invalid(format!("protect: at most {} patterns on a run", protect::MAX_RUN)));
        }
        let (old, added) = (protect::patterns(&run.protected), protect::patterns(&all[run.protected.len()..]));
        if added.is_empty() {
            return Ok(run);
        }
        readable(&run.project, &protect::patterns(&all)).await?;
        let mut fresh: Vec<(String, Snapshot)> = Vec::new();
        for t in run.tasks.iter().filter(|t| t.round > 0 && t.worktree.is_some() && !matches!(t.state, TaskState::Done | TaskState::Dropped)) {
            // A task's folder that cannot be read does not hold up the owner's protection: without its base the round is not accepted.
            if let Ok(s) = read(Self::task_folder(&run, t), added.clone()).await {
                fresh.push((t.id.clone(), s));
            }
        }
        // The project's folder: the base every task without a worktree shares.
        let shared = match run.protect_base {
            Some(_) => Some(readable(&run.project, &added).await?),
            None => None,
        };
        let applied = self.modify(id, |r| {
            // Stopped or done while the folders were read.
            if r.state.is_final() {
                return false;
            }
            r.protected = all;
            if let (Some(base), Some(s)) = (r.protect_base.as_mut(), shared) {
                grow(base, &old, s);
            }
            for (task, s) in fresh {
                if let Some(t) = r.task_mut(&task) {
                    grow(t.protect_base.get_or_insert_with(Snapshot::default), &old, s);
                }
            }
            true
        })?;
        let run = self.get(id).ok_or_else(|| EngineError::NotFound(format!("no run '{id}'")))?;
        if applied { Ok(run) } else { Err(ended(&run)) }
    }

    /// Before the task's first implementer round: the base of a task with a worktree, which keeps the one it has. A task in the project's
    /// folder never gets one of its own: what a failed task left there must not become the next one's normal.
    pub(super) async fn protect_round_start(&self, run_id: &str, task_id: &str) -> Result<(), Stop> {
        let _one = self.protect_lock.lock().await;
        let run = self.get(run_id).ok_or(Stop::Interrupted)?;
        let task = run.task(task_id).ok_or(Stop::Interrupted)?;
        let known = if task.worktree.is_some() { &task.protect_base } else { &run.protect_base };
        if run.protected.is_empty() || known.is_some() {
            return Ok(());
        }
        let base = read(Self::task_folder(&run, task), protect::patterns(&run.protected)).await.map_err(not_read)?;
        self.modify(run_id, |r| match r.task_mut(task_id) {
            Some(t) if t.worktree.is_some() => t.protect_base = Some(base),
            _ => r.protect_base = Some(base),
        })
        .map_err(|e| not_read(e.to_string()))
    }

    /// The protected paths the task changed since its base.
    async fn protect_violations(&self, run_id: &str, task_id: &str) -> Result<Vec<String>, String> {
        let _one = self.protect_lock.lock().await;
        let run = self.get(run_id).ok_or("the run is gone")?;
        if run.protected.is_empty() {
            return Ok(Vec::new());
        }
        let task = run.task(task_id).ok_or("the task is gone")?;
        let base = if task.worktree.is_some() { &task.protect_base } else { &run.protect_base };
        let base = base.as_ref().ok_or("nothing was recorded when the task started")?;
        Ok(changed(base, &read(Self::task_folder(&run, task), protect::patterns(&run.protected)).await?))
    }

    /// The last look before a round is accepted: `true` when it is not (a protected path changed, or its worker is blocked by one) and
    /// the task went on to its next state. Every way to `commit_round` and `run_checks` goes through here first.
    pub(super) async fn protect_gate(&self, run: &Run, task: &Task, round: u32, report: &str, cancel: &CancellationToken) -> Result<bool, Stop> {
        let paths = self.protect_violations(&run.id, &task.id).await.map_err(not_read)?;
        if !paths.is_empty() {
            self.refuse_protected(run, task, round, report, &paths, cancel)?;
            return Ok(true);
        }
        let now = self.get(&run.id).and_then(|r| r.task(&task.id).cloned()).ok_or(Stop::Interrupted)?;
        let refused = now.write_refusals.iter().any(|w| w.how == "protect" && w.round == round);
        let Some(line) = protect::blocked_line(report).filter(|_| refused) else { return Ok(false) };
        self.end_round(run, task, Round::new(round, report.to_string()), true, cancel)?;
        self.needs_owner(&run.id, &format!("task {}: its worker reports it is blocked by a protected path: {line}", task.id));
        Ok(true)
    }

    /// A round that changed protected paths: a finding for each, sent back once; the second time the owner decides.
    fn refuse_protected(&self, run: &Run, task: &Task, round: u32, report: &str, paths: &[String], cancel: &CancellationToken) -> Result<(), Stop> {
        // Read before this round's own records are added.
        let again = self.get(&run.id).and_then(|r| r.task(&task.id).cloned()).ok_or(Stop::Interrupted)?.write_refusals.iter().any(|w| w.how == "protect_diff");
        let names: Vec<String> = paths.iter().map(|p| super::conflict::shown(p)).collect();
        let more = names.len().saturating_sub(MAX_NAMED);
        let mut findings: Vec<Finding> = names.iter().take(MAX_NAMED).map(|p| Finding::engine(p.clone(), 0, format!("{p} is protected: undo your change to it"), "the owner protects it for this run; put it back exactly as it was, and say in your report what you would have changed".into())).collect();
        if let Some(last) = findings.last_mut().filter(|_| more > 0) {
            last.what.push_str(&format!(" (and to {more} more protected paths)"));
        }
        super::findings::assign_ids(task, &mut findings);
        for p in names.iter().take(MAX_NAMED) {
            self.record_refusal(&run.id, &task.id, "protect_diff", "", p, &format!("{p} is protected and was changed: the round was not accepted"));
        }
        let last = round >= run.definition.max_rounds() + task.extra_rounds;
        self.end_round(run, task, Round { verdict: Some(Verdict::Changes), findings, ..Round::new(round, report.to_string()) }, again || last, cancel)?;
        let first = &names[0];
        if again {
            self.needs_owner(&run.id, &format!("task {}: its worker changed the protected path {first} twice: one more round, accept it or drop it", task.id));
        } else if last {
            self.needs_owner(&run.id, &format!("task {}: its worker changed the protected path {first} in its last round: one more round, accept it or drop it", task.id));
        }
        Ok(())
    }

    /// Record a round that is not accepted; the owner decides, or the implementer goes on.
    fn end_round(&self, run: &Run, task: &Task, round: Round, owner: bool, cancel: &CancellationToken) -> Result<(), Stop> {
        let applied = self.set_task(&run.id, &task.id, cancel, |t| {
            t.rounds.push(round);
            t.after_limit = false;
            t.resume_line = None;
            if owner {
                t.state = TaskState::NeedsOwner;
            } else {
                t.round += 1;
                t.state = TaskState::Changes;
            }
        });
        if applied { Ok(()) } else { Err(Stop::Interrupted) }
    }
}
