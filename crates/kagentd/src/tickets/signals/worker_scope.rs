//! Where a worker's files stand against its task's `files` (tickets.md section 15.1, `off_scope`), and the source of the snapshots: the
//! engine's runs and the daemon's record of each running worker. Lexical: a path is cleaned of `.` and `..` and never looked at on disk.

use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Weak};

use chrono::{DateTime, Utc};
use kagent_core::agent::children::{ChildStatus, Pulse};
use kagent_core::agent::Agent;
use kagent_core::workflow::budget::{task_limits, Limits, Unit, Used};
use kagent_core::workflow::{Engine, Role, Run, RunState, TaskState};

use super::worker::{Reached, Snap};

/// `p` relative to the first of `roots` that holds it and cleaned; none for a path outside every root or one that leaves it by `..`.
fn inside(p: &str, roots: &[String]) -> Option<PathBuf> {
    let path = Path::new(p);
    let rel: &Path = if path.is_absolute() { roots.iter().find_map(|r| path.strip_prefix(r).ok())? } else { path };
    let mut out = PathBuf::new();
    for c in rel.components() {
        match c {
            Component::Normal(n) => out.push(n),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            _ => return None,
        }
    }
    Some(out)
}

/// How many of `changed` are not one of `files` or inside one of them. A task with no `files` has no allowed set: 0. An entry that
/// is the root itself or leaves it (empty after cleaning) allows nothing, and when no entry is left the signal is not known: 0.
pub fn outside(files: &[String], roots: &[String], changed: &[String]) -> usize {
    let allowed: Vec<PathBuf> = files.iter().filter_map(|f| inside(f, roots)).filter(|a| a.components().next().is_some()).collect();
    if allowed.is_empty() {
        return 0;
    }
    changed.iter().filter(|c| !inside(c, roots).is_some_and(|rel| allowed.iter().any(|a| rel.starts_with(a)))).count()
}

/// The first unit whose limit the usage has reached (the gate's own `reached`); none when nothing is limited.
pub fn reached(limits: &Limits, used: &Used) -> Option<Reached> {
    Unit::ALL.iter().find_map(|u| {
        let limit = limits.get(*u)?;
        used.reached(*u, limit, 0).then(|| Reached { unit: u.word(), used: used.in_unit(*u), limit })
    })
}

/// Where the snapshots of the workers come from.
pub trait WorkerSource: Send + Sync {
    fn snapshots(&self, now: DateTime<Utc>) -> Vec<Snap>;
}

pub struct OfRuns {
    pub engine: Arc<Engine>,
    pub agent: Weak<Agent>,
}

impl WorkerSource for OfRuns {
    /// One snapshot per running worker of a task that has a ticket of its own (`kaTicket`). The runs are copies; the pulse is one short look.
    fn snapshots(&self, now: DateTime<Utc>) -> Vec<Snap> {
        let Some(agent) = self.agent.upgrade() else { return Vec::new() };
        let runs = self.engine.list(None);
        snaps_of(&runs, &|parent, id| agent.worker_pulse(parent, id), now)
    }
}

/// The snapshots of the running workers of `runs` (those `Working`): `pulse_of(run_session, worker_session)` is the daemon's record of
/// a running child of that parent, none for any other parent or a child that ended.
pub fn snaps_of(runs: &[Run], pulse_of: &dyn Fn(&str, &str) -> Option<Pulse>, now: DateTime<Utc>) -> Vec<Snap> {
    let mut out = Vec::new();
    for run in runs.iter().filter(|r| r.state == RunState::Working) {
        for task in &run.tasks {
            let Some(key) = task.ka_ticket.clone() else { continue };
            let Some(w) = task.workers.iter().rev().find(|w| w.ended_at.is_none()) else { continue };
            let Some(pulse) = pulse_of(&run.run_session, &w.session).filter(|p| p.status == ChildStatus::Running) else { continue };
            // The task's worktree is the only root when it has one (the owner's main checkout is outside it); else the project.
            let roots: Vec<String> = match &task.worktree {
                Some(t) => vec![t.path.clone()],
                None => vec![run.project.clone()],
            };
            // A coder's paths are its own report: off scope is not known for it (its pulse holds none and nothing is computed).
            let outside = if pulse.external { 0 } else { outside(&task.files, &roots, &pulse.changed) };
            let role = if task.state == TaskState::InReview { Role::Reviewer } else { Role::Implementer };
            let used = Used::of(&task.usage, (now - w.started_at).num_seconds().max(0) as u64);
            let limits = task_limits(run, &task.id, role);
            let reached = reached(&limits, &used);
            out.push(Snap { key, session: w.session.clone(), pulse, outside, reached });
        }
    }
    out
}
