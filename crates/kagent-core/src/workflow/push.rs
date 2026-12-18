//! A task's push (workflows.md sections 30.5 to 30.8, security work): the facts of the owner's card, read fresh from git, and the push
//! itself, which reads them again and goes on only when they are the ones the owner approved (the fingerprint). Every check of the
//! section runs in `facts`: the worktree guard, the config a worker could have planted, the remote's name and URL, the branch KAgent
//! makes, the protected branches, and KAgent's own commit.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::gitrun::{is_commit_id, Git};
use super::model::CommitLine;
use super::push_names::{check_url, destination, protected_problem, remote_problem, CleanUrl, PushPolicy};
use crate::gitsafe::push::{PushCall, PushOut, Seam};

/// What a task's push is: the run's own records, never a model's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub project: String,
    /// The task's worktree; it may be gone (cleaned up), then only the project is read.
    pub worktree: String,
    pub run: String,
    pub n: u32,
    /// The run's base commit: KAgent's commit must descend from it.
    pub base: String,
    /// The task's own base (its parent's tip for a dependent task): the commits shown are above it.
    pub task_base: String,
    /// The task's local branch, which must hold the commit.
    pub local_branch: String,
    /// KAgent's last commit for the task.
    pub sha: String,
    /// What KAgent pushed before for this task: the lease.
    pub previous: Option<String>,
    pub remote: String,
}

/// What the owner's card shows, and what the approval is bound to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Facts {
    pub remote: String,
    pub host: String,
    pub path: String,
    pub branch: String,
    pub sha: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
    pub commits: Vec<CommitLine>,
    pub commit_count: u32,
    pub files: u32,
    /// A hash of the whole push URL: a changed URL changes the fingerprint; the URL itself is not kept.
    pub url_hash: String,
}

/// Why a push did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotPushed {
    /// A rule of section 30 refuses it; nothing started.
    Refused(String),
    /// The facts are not the ones the owner approved: these are the new ones, to ask again.
    Changed(Box<Facts>),
}

/// A git handle in `dir` (a test's home when there is a seam).
pub(super) fn git_at(dir: &str, seam: Option<&Seam>) -> Git {
    let g = Git::new(dir);
    #[cfg(test)]
    let g = match seam {
        Some(s) => g.with_home(&s.home),
        None => g,
    };
    #[cfg(not(test))]
    let _ = seam;
    g
}

/// The hash the approval is bound to: remote, URL, destination, commit and lease.
pub fn fingerprint(f: &Facts) -> String {
    let mut h = Sha256::new();
    for part in ["v1", &f.remote, &f.url_hash, &f.branch, &f.sha, f.previous.as_deref().unwrap_or("")] {
        h.update(part.as_bytes());
        h.update([0u8]);
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// The push URL, checked: https or ssh, no credentials (a test's bare repository only through the seam).
fn url_of(project: &Git, remote: &str, seam: Option<&Seam>) -> Result<(CleanUrl, String), String> {
    let out = project.run("remote", &["get-url", "--push", remote])?;
    if !out.success {
        return Err(format!("the project has no remote named {remote}"));
    }
    let url = out.stdout.trim().to_string();
    if seam.is_some_and(Seam::allows_file) && url.starts_with('/') {
        return Ok((CleanUrl { scheme: "file", host: "local".into(), path: url.clone() }, url));
    }
    Ok((check_url(&url)?, url))
}

fn yes(git: &Git, args: &[&str]) -> bool {
    git.yes("merge-base", args)
}

/// Every check of section 30, then the card's facts. `Err` names the first rule that refuses.
pub fn facts(t: &Target, policy: &PushPolicy, seam: Option<&Seam>) -> Result<Facts, String> {
    if let Some(why) = remote_problem(&t.remote) {
        return Err(why);
    }
    let project = git_at(&t.project, seam);
    let mut views = vec![(git_at(&t.project, seam), "the project")];
    if std::path::Path::new(&t.worktree).is_dir() {
        views.push((git_at(&t.worktree, seam), "the task's worktree"));
    }
    for (git, seen_from) in &views {
        super::worktree::guard(git)?;
        let entries = super::push_config::read(git)?;
        if let Some(why) = super::push_config::planted(&entries, seen_from).or_else(|| super::push_config::many_urls(&entries, &t.remote)) {
            return Err(why);
        }
    }
    let (url, full) = url_of(&project, &t.remote, seam)?;
    let branch = destination(&policy.prefix, &t.run, t.n)?;
    let default = project.ok("rev-parse", &["--abbrev-ref", &format!("refs/remotes/{}/HEAD", t.remote)]).ok().and_then(|d| d.strip_prefix(&format!("{}/", t.remote)).map(str::to_string));
    if let Some(why) = protected_problem(policy, &branch, default.as_deref()) {
        return Err(why);
    }
    let ids = [Some(&t.sha), Some(&t.base), Some(&t.task_base), t.previous.as_ref()];
    if ids.iter().flatten().any(|s| !is_commit_id(s)) {
        return Err("the run's records hold no full commit id for this task: KAgent pushes only its own commit".into());
    }
    if project.ok("cat-file", &["-t", &t.sha]).as_deref() != Ok("commit") {
        return Err(format!("{} is not a commit in the project", &t.sha[..12]));
    }
    if !yes(&project, &["--is-ancestor", &t.base, &t.sha]) {
        return Err("KAgent's commit does not descend from the run's base: not pushed".into());
    }
    if !yes(&project, &["--is-ancestor", &t.sha, &format!("refs/heads/{}", t.local_branch)]) {
        return Err(format!("KAgent's commit is not on the task's branch {}: not pushed", super::worktree::clean_line(&t.local_branch, 120)));
    }
    if let Some(prev) = &t.previous {
        if !yes(&project, &["--is-ancestor", prev, &t.sha]) {
            return Err("the new commit does not build on what KAgent pushed before: that would be a force push, so it is refused".into());
        }
    }
    let range = format!("{}..{}", t.task_base, t.sha);
    let commit_count = project.ok("rev-list", &["--count", &range]).ok().and_then(|c| c.parse().ok()).unwrap_or(0);
    let log = project.ok("log", &["--reverse", "--format=%H%x1f%s", "-n", "20", &range]).unwrap_or_default();
    let commits = log.lines().filter_map(|l| l.split_once('\u{1f}')).map(|(sha, s)| CommitLine { sha: sha.to_string(), subject: super::worktree::clean_line(s, 120) }).collect();
    let files = project.ok("diff", &["--name-only", "-z", &t.task_base, &t.sha]).map(|o| o.split('\0').filter(|s| !s.is_empty()).count() as u32).unwrap_or(0);
    let url_hash = Sha256::digest(full.as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect();
    Ok(Facts { remote: t.remote.clone(), host: url.host.clone(), path: url.path.clone(), branch, sha: t.sha.clone(), previous: t.previous.clone(), commits, commit_count, files, url_hash })
}

/// The push the owner approved with `fingerprint`: the facts are read again first, and only when they are the same does it push.
pub fn push(t: &Target, policy: &PushPolicy, approved: &str, seam: Option<&Seam>) -> Result<(Facts, PushOut), NotPushed> {
    if !policy.enabled {
        return Err(NotPushed::Refused("pushing is off (workflows.push.enabled)".into()));
    }
    let now = facts(t, policy, seam).map_err(NotPushed::Refused)?;
    if fingerprint(&now) != approved {
        return Err(NotPushed::Changed(Box::new(now)));
    }
    let call = PushCall { remote: now.remote.clone(), sha: now.sha.clone(), branch: now.branch.clone(), expected: now.previous.clone() };
    let out = crate::gitsafe::push::run(std::path::Path::new(&t.project), &call, seam).map_err(NotPushed::Refused)?;
    Ok((now, out))
}

/// The words for a push the remote refused.
pub fn refused_words(out: &PushOut) -> String {
    if out.summary.contains("stale info") {
        return "the remote branch moved: someone else pushed to it; nothing was overwritten".into();
    }
    let said = if out.summary.is_empty() { out.lines.last().cloned().unwrap_or_default() } else { out.summary.clone() };
    format!("the remote refused the push: {said}")
}

#[cfg(test)]
#[path = "push_tests.rs"]
pub(super) mod tests;
