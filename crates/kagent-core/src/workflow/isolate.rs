//! The engine's side of worktrees (workflows.md section 13.6 and 13.7): make a task's worktree before its implementer starts, commit
//! what a round left, and remove finished worktrees when nothing would be lost. The git work is in `worktree.rs`, on blocking threads.

use std::sync::Arc;

use chrono::Utc;
use serde::Serialize;
use tokio_util::sync::CancellationToken;

use super::engine::{Engine, EngineError};
use super::model::{Run, RunBase, Task, TaskState, TaskTree};
use super::worker::Stop;
use super::worktree::{self, Cleanup};
use crate::protocol::AgentEvent;

/// What cleanup did with one task's worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CleanupRow {
    pub task: String,
    pub path: String,
    pub removed: bool,
    pub why: String,
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(f).await.map_err(|e| format!("the git work was cut short: {e}"))
}

impl Engine {
    /// Before a task's implementer starts: its worktree and branch, from the project's commit or from the branch of the task it
    /// depends on. Nothing for a run without `isolation: worktree`, or a task that has one.
    pub(super) async fn ensure_worktree(self: &Arc<Self>, run: &Run, task: &Task, cancel: &CancellationToken) -> Result<(), Stop> {
        if !run.definition.isolated() || task.worktree.is_some() {
            return Ok(());
        }
        let fail = |e: String| Stop::Failed(format!("the worktree of task {} could not be made: {e}", task.id));
        let n = run.tasks.iter().position(|t| t.id == task.id).map_or(1, |i| i as u32 + 1);
        // The first dependency with a branch is the base; the others cannot be merged by KAgent and are said in the report.
        let parents: Vec<&TaskTree> = task.depends_on.iter().filter_map(|d| run.task(d)).filter_map(|d| d.worktree.as_ref()).collect();
        let tree = if let Some(parent) = parents.first() {
            let (project, branch) = (run.project.clone(), parent.branch.clone());
            let sha = blocking(move || worktree::tip(&project, &branch)).await.map_err(fail)?.ok_or_else(|| fail(format!("the branch {} of the task it depends on is gone", parent.branch)))?;
            let also = task.depends_on.iter().filter(|d| run.task(d).and_then(|t| t.worktree.as_ref()).is_some_and(|w| w.branch != parent.branch)).cloned().collect();
            (parent.branch.clone(), sha, "task", also)
        } else {
            let base = match run.base.clone() {
                Some(b) => b,
                None => {
                    let project = run.project.clone();
                    let info = blocking(move || worktree::inspect(&project)).await.map_err(fail)?.map_err(fail)?;
                    let base = RunBase { branch: info.branch, sha: info.sha, dirty: info.dirty };
                    let b = base.clone();
                    if self.modify_if(&run.id, Some(cancel), |r| r.base = Some(b)).ok().flatten().is_none() {
                        return Err(Stop::Interrupted);
                    }
                    if base.dirty {
                        let short = base.sha.chars().take(8).collect::<String>();
                        self.agent.emit(AgentEvent::keyed_notice("warn", format!("Run \"{}\": the project has uncommitted changes. The tasks start from commit {short} without them; they stay where they are.", run.title), format!("run:{}:dirty", run.id)));
                    }
                    base
                }
            };
            (base.branch, base.sha, "project", Vec::new())
        };
        let (base_branch, base_sha, kind, also_depends) = tree;
        let (project, id, sha) = (run.project.clone(), run.id.clone(), base_sha.clone());
        // A candidate of a comparison is named by its neutral label, never by a position (workflows.md section 22.4).
        let label = run.compare.as_ref().map(|c| c.label.clone());
        // A self build of the desk is on its own branch, `self/<key>-<slug>` (factory.md section 10.7).
        let self_branch = run.self_branch.clone();
        let (path, branch) = blocking(move || worktree::create_in(&project, &id, n, &sha, label.as_deref(), self_branch.as_deref())).await.map_err(fail)?.map_err(fail)?;
        let tree = TaskTree { n, path, branch, base_branch, base_sha, base_kind: kind.to_string(), also_depends };
        if self.set_task(&run.id, &task.id, cancel, |t| t.worktree = Some(tree.clone())) {
            return Ok(());
        }
        // The run was stopped or paused while git made the folder: the folder is there, so the run says so and cleanup finds it.
        let _ = self.modify(&run.id, |r| {
            if let Some(t) = r.task_mut(&task.id) {
                t.worktree.get_or_insert(tree);
            }
        });
        Err(Stop::Interrupted)
    }

    /// After a round of the implementer: KAgent commits what it left in the task's worktree.
    /// KAgent's commit of the round in the task's worktree: its hash, `None` when nothing changed or there is no worktree.
    pub(super) async fn commit_round(self: &Arc<Self>, run: &Run, task: &Task, round: u32) -> Result<Option<String>, Stop> {
        let Some(tree) = task.worktree.clone() else { return Ok(None) };
        let (path, id, n) = (tree.path.clone(), run.id.clone(), tree.n);
        blocking(move || worktree::commit_round(&path, &id, n, round)).await.map_err(Stop::Failed)?.map_err(|e| Stop::Failed(format!("the work of task {} could not be committed: {e}", task.id)))
    }

    /// The merge check (workflows.md section 20): of one task's pairs after its round was committed, or of all when the report is
    /// built. Facts only: a failure here never stops, parks or holds anything.
    pub(super) async fn check_conflicts(self: &Arc<Self>, id: &str, only: Option<String>, cancel: Option<&CancellationToken>) {
        let Some(run) = self.get(id) else { return };
        let branches = super::conflict::branches(&run);
        if !run.definition.isolated() || branches.is_empty() {
            return;
        }
        let (project, previous) = (run.project.clone(), run.conflicts.clone());
        let now = self.now();
        if let Ok(c) = blocking(move || super::conflict::check(&project, &branches, only.as_deref(), &previous, &super::conflict::Limits::default(), now)).await {
            let _ = self.modify_if(id, cancel, |r| r.conflicts = c);
        }
    }

    /// The reviewer's diff of a task: against its base when it has a worktree, else what the project's differ says.
    pub(super) async fn task_diff(self: &Arc<Self>, run: &Run, task: &Task) -> String {
        let files = if task.changed_files.is_empty() { task.files.clone() } else { task.changed_files.clone() };
        if let Some(tree) = task.worktree.clone() {
            let (path, base) = (tree.path.clone(), tree.base_sha.clone());
            return blocking(move || worktree::diff_against(&path, &base, &files)).await.unwrap_or_else(|e| e);
        }
        let (differ, project) = (self.differ.lock().unwrap().clone(), run.project.clone());
        tokio::task::spawn_blocking(move || differ(&project, &files)).await.unwrap_or_else(|_| "the diff could not be made".into())
    }

    /// The owner removes the worktrees of finished tasks that hold nothing that would be lost (workflows.md section 13.7).
    pub async fn cleanup_worktrees(self: &Arc<Self>, id: &str) -> Result<Vec<CleanupRow>, EngineError> {
        let run = self.get(id).ok_or_else(|| EngineError::NotFound(format!("no run '{id}'")))?;
        let mut rows = Vec::new();
        for t in run.tasks.iter().filter(|t| t.worktree.is_some()) {
            let tree = t.worktree.clone().expect("filtered");
            let row = |removed: bool, why: String| CleanupRow { task: t.id.clone(), path: tree.path.clone(), removed, why };
            if !t.state.is_final() && t.state != TaskState::Parked {
                rows.push(row(false, format!("the task is {}: only a finished task's worktree is removed", t.state.word())));
                continue;
            }
            if matches!(t.state, TaskState::Parked) {
                rows.push(row(false, "the task is parked: it will go on there".into()));
                continue;
            }
            let (project, rid, n, branch) = (run.project.clone(), run.id.clone(), tree.n, tree.branch.clone());
            let label = run.compare.as_ref().map(|c| c.label.clone());
            let self_branch = run.self_branch.clone();
            match blocking(move || worktree::cleanup_in(&project, &rid, n, &branch, label.as_deref(), self_branch.as_deref())).await.map_err(EngineError::Failed)? {
                Cleanup::Removed => rows.push(row(true, String::new())),
                Cleanup::Kept(why) => rows.push(row(false, why)),
            }
        }
        if rows.iter().any(|r| r.removed) {
            let removed: Vec<String> = rows.iter().filter(|r| r.removed).map(|r| r.task.clone()).collect();
            let _ = self.modify(id, |r| {
                for t in r.tasks.iter_mut().filter(|t| removed.contains(&t.id)) {
                    t.ended_at = t.ended_at.or_else(|| Some(Utc::now()));
                }
            });
            if let Some(run) = self.get(id) {
                let stack = self.build_stack(&run).await;
                let _ = self.modify(id, |r| r.stack = stack);
            }
        }
        Ok(rows)
    }
}
