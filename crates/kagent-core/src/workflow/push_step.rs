//! The push step of a run (workflows.md section 30.8, security work): one entry per done task with KAgent's commit, the card's facts
//! and the fingerprint the owner's approval is bound to. These functions decide; the engine (`push_run.rs`) saves, announces and
//! writes the audit. Nothing here is reached by a tool, a rule or a token: only the owner's route calls `answer`.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::definition::Do;
use super::model::{Run, Task, TaskState};
use super::push::{facts, fingerprint, push, refused_words, Facts, NotPushed, Target};
use super::push_names::PushPolicy;
use crate::audit::AuditKind;
use crate::gitsafe::push::Seam;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushState {
    /// The card waits for the owner.
    Asking,
    Pushed,
    Denied,
    /// The remote refused it (e.g. the branch moved); nothing was overwritten.
    Failed,
    /// A rule of section 30 refused it before anything started.
    Refused,
}

/// One task's push.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushEntry {
    pub task: String,
    pub n: u32,
    pub state: PushState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facts: Option<Facts>,
    #[serde(default)]
    pub fingerprint: String,
    #[serde(default)]
    pub reason: String,
    /// The sha KAgent last pushed for this task: the lease of the next push.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pushed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pushed_at: Option<DateTime<Utc>>,
    /// The pull request step's card for this branch (section 30.9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_request: Option<super::forge::PullEntry>,
    /// When the push failed, or the owner reopened the failed card: a failed card older than `FAILED_GUARD_HOURS` stops guarding
    /// KAgent's window and its Push waits until he reopens it (section 30.8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_at: Option<DateTime<Utc>>,
    /// What the card says about the address against the last push of this project: "first push to this address" or "the address differs
    /// from the last push of this project"; empty when it is the same (section 30.6).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub address_note: String,
}

/// How long a failed card guards KAgent's window and keeps its Push live.
pub const FAILED_GUARD_HOURS: i64 = 24;

/// Whether a failed card is too old to guard the window or push without being reopened (no time recorded: old).
pub fn stale(e: &PushEntry, now: DateTime<Utc>) -> bool {
    e.state == PushState::Failed && e.failed_at.is_none_or(|t| now - t > chrono::Duration::hours(FAILED_GUARD_HOURS))
}

/// Whether the card waits for the owner's click (and so guards KAgent's window): asking, or failed and not stale.
pub fn waits(e: &PushEntry, now: DateTime<Utc>) -> bool {
    e.facts.is_some() && (e.state == PushState::Asking || (e.state == PushState::Failed && !stale(e, now)))
}

/// An audit line to write: its kind and data (never a URL, a credential or the remote's words).
pub type AuditLine = (AuditKind, Value);

/// KAgent's last commit for a task (the last round that made one).
pub fn last_commit(task: &Task) -> Option<&str> {
    task.rounds.iter().rev().find_map(|r| r.commit.as_deref())
}

/// What the run's records say a task's push is, or why there is none.
pub fn target_of(run: &Run, task: &Task, previous: Option<String>) -> Result<Target, String> {
    let tree = task.worktree.as_ref().ok_or("the task has no worktree: nothing to push")?;
    let sha = last_commit(task).ok_or("KAgent made no commit for this task: nothing to push")?;
    let remote = super::push_def::remote_of(&run.definition).ok_or("the workflow has no push step")?;
    let base = run.base.as_ref().map_or(tree.base_sha.clone(), |b| b.sha.clone());
    Ok(Target { project: run.project.clone(), worktree: tree.path.clone(), run: run.id.clone(), n: tree.n, base, task_base: tree.base_sha.clone(), local_branch: tree.branch.clone(), sha: sha.to_string(), previous, remote, address: run.push_address.clone() })
}

/// The fixed code of an audit line (section 30.10): the words, a remote's above all, stay on the card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Code {
    None,
    Denied,
    /// A rule of section 30 refused it before anything started.
    Refused,
    /// The lease: the remote branch moved.
    Stale,
    /// The remote refused it.
    Rejected,
    /// git could not run or did not end in time.
    Error,
}

impl Code {
    fn word(self) -> Option<&'static str> {
        match self {
            Code::None => None,
            Code::Denied => Some("denied"),
            Code::Refused => Some("refused"),
            Code::Stale => Some("stale"),
            Code::Rejected => Some("rejected"),
            Code::Error => Some("error"),
        }
    }
}

fn audit(run: &Run, e: &PushEntry, what: &str, code: Code) -> Value {
    let f = e.facts.as_ref();
    json!({"push": {"run": run.id, "task": e.task, "remote": f.map(|f| f.remote.as_str()), "host": f.map(|f| f.host.as_str()), "branch": f.map(|f| f.branch.as_str()), "previous": f.and_then(|f| f.previous.as_deref()), "sha": f.map(|f| f.sha.as_str()), "state": what, "code": code.word()}})
}

/// A fresh card for `task` (its facts and fingerprint), or the refusal.
fn ask(run: &Run, task: &Task, n: u32, pushed: Option<String>, policy: &PushPolicy, seam: Option<&Seam>) -> PushEntry {
    let mut e = PushEntry { task: task.id.clone(), n, state: PushState::Refused, facts: None, fingerprint: String::new(), reason: String::new(), pushed: pushed.clone(), pushed_at: None, pull_request: None, failed_at: None, address_note: String::new() };
    if !policy.enabled {
        e.reason = "pushing is off (workflows.push.enabled)".into();
        return e;
    }
    match target_of(run, task, pushed).and_then(|t| facts(&t, policy, seam)) {
        Ok(f) => {
            e.fingerprint = fingerprint(&f);
            e.facts = Some(f);
            e.state = PushState::Asking;
        }
        Err(why) => e.reason = why,
    }
    e
}

/// The entries of a run that ended `done` with a push step: one per done task with KAgent's commit. An entry already pushed at the same
/// commit, or denied at it, stays as it is; a new commit asks again with the lease of what was pushed.
pub fn prepare(run: &Run, policy: &PushPolicy, seam: Option<&Seam>) -> (Vec<PushEntry>, Vec<AuditLine>) {
    if run.definition.doing(Do::Push).is_none() {
        return (run.pushes.clone(), Vec::new());
    }
    let (mut out, mut lines) = (Vec::new(), Vec::new());
    for task in run.tasks.iter().filter(|t| t.state == TaskState::Done && t.worktree.is_some() && last_commit(t).is_some()) {
        let n = task.worktree.as_ref().map_or(0, |w| w.n);
        let old = run.pushes.iter().find(|e| e.task == task.id);
        let sha = last_commit(task).unwrap_or_default();
        let same = |e: &&PushEntry| e.facts.as_ref().is_some_and(|f| f.sha == sha);
        if let Some(e) = old.filter(|e| matches!(e.state, PushState::Pushed | PushState::Denied) && same(e)) {
            out.push(e.clone());
            continue;
        }
        let mut e = ask(run, task, n, old.and_then(|e| e.pushed.clone()), policy, seam);
        // A pull request that is open follows its branch: it stays with the entry.
        e.pull_request = old.and_then(|o| o.pull_request.clone());
        lines.push((if e.state == PushState::Asking { AuditKind::Approval } else { AuditKind::Change }, audit(run, &e, if e.state == PushState::Asking { "asked" } else { "refused" }, if e.state == PushState::Asking { Code::None } else { Code::Refused })));
        out.push(e);
    }
    (out, lines)
}

/// What the owner's answer did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// The entry after the answer (pushed, denied, failed or refused).
    Done(PushEntry),
    /// Not pushed and the card changed or stays: the entry to save and the words of the 409.
    Again(PushEntry, String),
}

/// The owner answers the card of `task` with the `fingerprint` he saw. The facts are read again; only the same ones push.
pub fn answer(run: &Run, task_id: &str, approved: &str, approve: bool, policy: &PushPolicy, seam: Option<&Seam>) -> Result<(Answer, Vec<AuditLine>), String> {
    let entry = run.pushes.iter().find(|e| e.task == task_id).ok_or_else(|| format!("task {task_id} has no push to answer"))?.clone();
    let task = run.task(task_id).ok_or_else(|| format!("no task {task_id}"))?;
    if matches!(entry.state, PushState::Pushed | PushState::Denied) {
        return Err(format!("the push of task {task_id} is {}: nothing to answer", if entry.state == PushState::Pushed { "done" } else { "denied" }));
    }
    if approve && stale(&entry, Utc::now()) {
        return Err(format!("the failed push of task {task_id} is older than {FAILED_GUARD_HOURS} hours: reopen its card on the run's page first"));
    }
    let mut e = entry.clone();
    if !approve {
        e.state = PushState::Denied;
        e.reason = "you said no".into();
        let line = (AuditKind::Approval, audit(run, &e, "denied", Code::Denied));
        return Ok((Answer::Done(e), vec![line]));
    }
    if !policy.enabled {
        e.reason = "pushing is off (workflows.push.enabled)".into();
        return Ok((Answer::Again(e, "pushing is off: switch it on in Settings -> Workflows -> Publishing".into()), Vec::new()));
    }
    let target = target_of(run, task, e.pushed.clone())?;
    let mut lines = vec![(AuditKind::Approval, audit(run, &e, "approved", Code::None))];
    match push(&target, policy, approved, seam) {
        Err(NotPushed::Changed(now)) => {
            e.fingerprint = fingerprint(&now);
            e.facts = Some(*now);
            e.state = PushState::Asking;
            e.reason = "the push changed since you were asked: look at it again".into();
            lines = vec![(AuditKind::Approval, audit(run, &e, "asked", Code::None))];
            Ok((Answer::Again(e.clone(), e.reason), lines))
        }
        Err(NotPushed::Refused(why)) => {
            e.state = PushState::Refused;
            e.reason = why;
            lines.push((AuditKind::Change, audit(run, &e, "refused", Code::Refused)));
            Ok((Answer::Done(e), lines))
        }
        Err(NotPushed::Error(why)) => {
            e.state = PushState::Failed;
            e.failed_at = Some(Utc::now());
            e.reason = why;
            lines.push((AuditKind::Change, audit(run, &e, "failed", Code::Error)));
            Ok((Answer::Done(e), lines))
        }
        Ok((f, out)) => {
            e.facts = Some(f.clone());
            if out.done {
                e.state = PushState::Pushed;
                e.pushed = Some(f.sha.clone());
                e.pushed_at = Some(Utc::now());
                e.reason = out.summary.clone();
                lines.push((AuditKind::Change, audit(run, &e, "done", Code::None)));
            } else {
                e.state = PushState::Failed;
                e.failed_at = Some(Utc::now());
                e.reason = refused_words(&out);
                let code = if out.summary.contains("stale info") { Code::Stale } else { Code::Rejected };
                lines.push((AuditKind::Change, audit(run, &e, "failed", code)));
            }
            Ok((Answer::Done(e), lines))
        }
    }
}

#[cfg(test)]
#[path = "push_step_tests.rs"]
mod tests;
