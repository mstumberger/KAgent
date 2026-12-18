//! The pull request step (workflows.md section 30.9): a `Forge` opens a pull request for a branch KAgent pushed, on the owner's approval
//! of that pull request. In this version the only forge is the fake one of the tests: no GitHub or GitLab adapter is built, so outside
//! tests the step says "no forge is set up" and prints the command for the owner. A pull request is a request to merge; KAgent never
//! merges. Its title and body are the run's own data, cut and cleaned, sent as text.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::model::Run;
use super::push_names::destination;
use super::push_step::{AuditLine, PushEntry, PushState};
use super::worktree::clean_line;
use crate::audit::AuditKind;

pub const MAX_TITLE: usize = 120;
pub const MAX_BODY: usize = 4000;

/// What KAgent asks a forge to open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRequest {
    pub base: String,
    pub head: String,
    pub title: String,
    pub body: String,
}

/// What the forge answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub number: u64,
    pub url: String,
}

/// A forge: opens a pull request on the remote at `host`/`path`. Its answer is data.
pub trait Forge: Send + Sync {
    fn open(&self, host: &str, path: &str, pr: &PullRequest) -> Result<Opened, String>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullState {
    Asking,
    Opened,
    Denied,
    Failed,
    /// No forge is set up: the owner opens it himself with the printed command.
    NoForge,
    /// A base or head is not a plain branch name: no pull request is offered and no command printed.
    Refused,
}

/// The pull request of one pushed task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullEntry {
    pub state: PullState,
    pub request: PullRequest,
    #[serde(default)]
    pub fingerprint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default)]
    pub reason: String,
}

/// Text of the run for a forge: no control or bidirectional characters, each line cleaned, cut.
fn text(s: &str, max: usize) -> String {
    let lines: Vec<String> = s.lines().map(|l| clean_line(l, max)).collect();
    crate::agent::children::cut(lines.join("\n").trim(), max).to_string()
}

/// The pull request of a pushed entry: the base is the task's base (the project's branch, or the pushed branch of the task it builds on).
pub fn request(run: &Run, entry: &PushEntry, prefix: &str) -> Option<PullRequest> {
    let facts = entry.facts.as_ref()?;
    let task = run.task(&entry.task)?;
    let tree = task.worktree.as_ref()?;
    let base = match run.tasks.iter().find(|t| t.worktree.as_ref().is_some_and(|w| w.branch == tree.base_branch && t.id != task.id)) {
        Some(parent) => destination(prefix, &run.id, parent.worktree.as_ref()?.n).ok()?,
        None => tree.base_branch.clone(),
    };
    let title = text(&format!("KAgent: {}, task t{}", run.title, tree.n), MAX_TITLE);
    let stack = run.stack.iter().find(|s| s.task == task.id);
    let mut body = format!("Task {}: {}\n", task.id, task.title);
    if let Some(s) = stack {
        body.push_str(&format!("\nVerified (as the worker reported): {}\nNot verified: {}\n", if s.verified.is_empty() { "not stated" } else { &s.verified }, if s.not_verified.is_empty() { "not stated" } else { &s.not_verified }));
    }
    body.push_str(&format!("\nCommits ({}):\n", facts.commit_count));
    for c in &facts.commits {
        body.push_str(&format!("- {} {}\n", &c.sha[..c.sha.len().min(8)], c.subject));
    }
    body.push_str("\nOpened by KAgent's workflow run ");
    body.push_str(&run.id);
    body.push_str(". KAgent never merges.\n");
    // The base is kept as it is: `after_push` refuses one that is not a plain branch name (cleaning could make one).
    Some(PullRequest { base, head: facts.branch.clone(), title, body: text(&body, MAX_BODY) })
}

/// The hash the approval of a pull request is bound to.
pub fn fingerprint(pr: &PullRequest, sha: &str) -> String {
    let mut h = Sha256::new();
    for part in ["pr1", &pr.base, &pr.head, &pr.title, &pr.body, sha] {
        h.update(part.as_bytes());
        h.update([0u8]);
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// A branch name the printed command and a forge take: letters, digits, `.`, `_`, `/`, `-`, not starting with `-`.
pub fn plain_branch(name: &str) -> bool {
    !name.is_empty() && name.len() <= 200 && !name.starts_with('-') && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'))
}

/// A value for a POSIX shell: in single quotes, a quote inside written `'\''`.
fn quoted(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// The command the owner runs himself when no forge is set up. Printed, never run; every value quoted.
pub fn command(pr: &PullRequest) -> String {
    format!("gh pr create --base {} --head {}", quoted(&pr.base), quoted(&pr.head))
}

/// The card of a pull request for an entry that was just pushed (`None` when the entry is not pushed).
pub fn after_push(run: &Run, entry: &PushEntry, prefix: &str, has_forge: bool) -> Option<PullEntry> {
    if entry.state != PushState::Pushed {
        return None;
    }
    let mut request = request(run, entry, prefix)?;
    let sha = entry.pushed.clone().unwrap_or_default();
    if !plain_branch(&request.base) || !plain_branch(&request.head) {
        request.base = clean_line(&request.base, 200);
        let reason = "the base or the head is not a plain branch name (letters, digits, '.', '_', '/', '-'): no pull request is offered".to_string();
        return Some(PullEntry { state: PullState::Refused, fingerprint: String::new(), number: None, url: None, reason, request });
    }
    let fp = fingerprint(&request, &sha);
    Some(if has_forge {
        PullEntry { state: PullState::Asking, fingerprint: fp, number: None, url: None, reason: String::new(), request }
    } else {
        let reason = format!("no forge is set up: open it yourself: {}", command(&request));
        PullEntry { state: PullState::NoForge, fingerprint: fp, number: None, url: None, reason, request }
    })
}

fn audit(run: &Run, task: &str, p: &PullEntry, what: &str) -> Value {
    json!({"pullRequest": {"run": run.id, "task": task, "base": p.request.base, "head": p.request.head, "number": p.number, "state": what}})
}

/// The owner answers the pull request card of `task` with the fingerprint he saw.
pub fn answer(run: &Run, task: &str, approved: &str, approve: bool, forge: Option<&dyn Forge>) -> Result<(PullEntry, Vec<AuditLine>), String> {
    let entry = run.pushes.iter().find(|e| e.task == task).ok_or_else(|| format!("task {task} has no push"))?;
    let mut p = entry.pull_request.clone().ok_or_else(|| format!("task {task} has no pull request to answer"))?;
    if p.state == PullState::Refused || !plain_branch(&p.request.base) || !plain_branch(&p.request.head) {
        return Err(format!("the pull request of task {task} is refused: {}", if p.reason.is_empty() { "its branch names are not plain" } else { &p.reason }));
    }
    if matches!(p.state, PullState::Opened | PullState::Denied) {
        return Err(format!("the pull request of task {task} is {}: nothing to answer", if p.state == PullState::Opened { "open" } else { "denied" }));
    }
    if !approve {
        p.state = PullState::Denied;
        p.reason = "you said no".into();
        let line = (AuditKind::Approval, audit(run, task, &p, "denied"));
        return Ok((p, vec![line]));
    }
    let Some(forge) = forge else {
        return Err(format!("no forge is set up: open it yourself: {}", command(&p.request)));
    };
    if entry.state != PushState::Pushed || fingerprint(&p.request, entry.pushed.as_deref().unwrap_or("")) != approved || p.fingerprint != approved {
        return Err("the pull request changed since you were asked: look at it again".into());
    }
    let facts = entry.facts.as_ref().ok_or("the push has no facts")?;
    let mut lines = vec![(AuditKind::Approval, audit(run, task, &p, "approved"))];
    match forge.open(&facts.host, &facts.path, &p.request) {
        Ok(o) => {
            p.state = PullState::Opened;
            p.number = Some(o.number);
            p.url = Some(clean_line(&o.url, 300));
            p.reason = String::new();
            lines.push((AuditKind::Change, audit(run, task, &p, "opened")));
        }
        Err(e) => {
            p.state = PullState::Failed;
            p.reason = clean_line(&e, 300);
            lines.push((AuditKind::Change, audit(run, task, &p, "failed")));
        }
    }
    Ok((p, lines))
}

/// The fake forge of the tests: it records what it was asked and answers with the next number.
#[cfg(test)]
#[derive(Default)]
pub struct FakeForge {
    pub opened: std::sync::Mutex<Vec<(String, String, PullRequest)>>,
    pub fail: Option<String>,
}

#[cfg(test)]
impl Forge for FakeForge {
    fn open(&self, host: &str, path: &str, pr: &PullRequest) -> Result<Opened, String> {
        if let Some(e) = &self.fail {
            return Err(e.clone());
        }
        let mut all = self.opened.lock().unwrap();
        all.push((host.to_string(), path.to_string(), pr.clone()));
        Ok(Opened { number: all.len() as u64, url: format!("https://forge.test/{}/pull/{}", path.trim_start_matches('/'), all.len()) })
    }
}

#[cfg(test)]
#[path = "forge_tests.rs"]
mod tests;
