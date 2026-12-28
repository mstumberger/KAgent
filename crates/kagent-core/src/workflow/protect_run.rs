//! The engine's side of the protected paths of a run (workflows.md section 31, security work): what the guards of the workers read, the
//! base of a task or of the run, and what changed since. What cannot be read is never accepted.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Weak};

use super::engine::{Engine, EngineError};
use super::model::{Run, Task, TaskState};
use super::protect::{self, By, Source};
use super::protect_gate::Touched;
use super::protect_tree::changed_in_commits;
use super::protect_walk::{binds, changed, grow, snapshot, Snapshot};
use super::worker::Stop;

async fn read(dir: String, patterns: Vec<String>) -> Result<Snapshot, String> {
    tokio::task::spawn_blocking(move || snapshot(&PathBuf::from(dir), &patterns)).await.unwrap_or_else(|e| Err(format!("the reading was cut short: {e}")))
}

/// What `patterns` match in `project` now. Refuses patterns that cover too much of it, or something that cannot be read.
pub(super) async fn readable(project: &str, patterns: &[String]) -> Result<Snapshot, EngineError> {
    read(project.to_string(), patterns.to_vec()).await.map_err(|why| EngineError::Invalid(format!("protect: {why}")))
}

pub(super) fn not_read(why: String) -> Stop {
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

    /// What the task changed of the protected paths since its base: in its folder and, with a worktree, in its commits.
    pub(super) async fn protect_look(&self, run_id: &str, task_id: &str) -> Result<Touched, String> {
        let _one = self.protect_lock.lock().await;
        let run = self.get(run_id).ok_or("the run is gone")?;
        if run.protected.is_empty() {
            return Ok(Touched::default());
        }
        let task = run.task(task_id).ok_or("the task is gone")?;
        let base = if task.worktree.is_some() { &task.protect_base } else { &run.protect_base };
        let base = base.as_ref().ok_or("nothing was recorded when the task started")?;
        let now = read(Self::task_folder(&run, task), protect::patterns(&run.protected)).await?;
        let mut touched = Self::in_commits(&run, task, base).await?;
        for p in changed(base, &now) {
            let what = now.entries.get(&p).cloned().unwrap_or_else(|| "absent".into());
            touched.entry(p).and_modify(|v| *v = format!("{what}+{v}")).or_insert(what);
        }
        Ok(Touched(touched))
    }

    /// The same of the task's commits only: right after KAgent's commit of the round.
    pub(super) async fn protect_committed(&self, run_id: &str, task_id: &str) -> Result<Touched, String> {
        let _one = self.protect_lock.lock().await;
        let run = self.get(run_id).ok_or("the run is gone")?;
        let task = run.task(task_id).ok_or("the task is gone")?;
        match &task.protect_base {
            Some(base) => Self::in_commits(&run, task, base).await.map(Touched),
            None if run.protected.is_empty() || task.worktree.is_none() => Ok(Touched::default()),
            None => Err("nothing was recorded when the task started".into()),
        }
    }

    async fn in_commits(run: &Run, task: &Task, base: &Snapshot) -> Result<BTreeMap<String, String>, String> {
        let Some(tree) = task.worktree.clone().filter(|_| !run.protected.is_empty()) else { return Ok(BTreeMap::new()) };
        let (patterns, base) = (protect::patterns(&run.protected), base.clone());
        tokio::task::spawn_blocking(move || changed_in_commits(&tree.path, &tree.base_sha, &tree.branch, &patterns, &base)).await.unwrap_or_else(|e| Err(e.to_string()))
    }

    /// The protected paths in `root` that a sandboxed check gets read-only (section 31.4).
    pub(super) async fn protect_binds(&self, run_id: &str, root: PathBuf) -> Result<Vec<PathBuf>, Stop> {
        let run = self.get(run_id).ok_or(Stop::Interrupted)?;
        let patterns = protect::patterns(&run.protected);
        tokio::task::spawn_blocking(move || binds(&root, &patterns)).await.unwrap_or_else(|e| Err(e.to_string())).map_err(not_read)
    }
}
