//! The merge check between a run's branches (workflows.md section 20, security work): which task branches would not merge cleanly,
//! computed in memory by the one `merge-tree` form of the git guard. Nothing is merged, rebased, resolved or reordered here: the
//! results are facts. Ids, never names, reach `merge-tree`; a repository that configures a merge driver (a program) is refused.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::gitrun::{is_commit_id, Git, DRIVER_PATTERN, MERGE_TREE_FLAGS};
use super::model::Run;

/// At most this many pairs are checked in one pass; the rest are "not checked".
pub const MAX_PAIRS: usize = 30;
/// One `merge-tree` call is stopped after this.
pub const CALL_LIMIT: Duration = Duration::from_secs(20);
/// A pass starts no new call after this.
pub const PASS_LIMIT: Duration = Duration::from_secs(90);
/// Conflicted paths kept per pair (the count is complete).
pub const MAX_FILES: usize = 20;
pub const DRIVER_REFUSED: &str = "not checked: this repository configures a merge driver, which is a program KAgent will not run";
pub const TOO_OLD: &str = "not checked: this git does not have merge-tree --write-tree (2.38 or newer is needed)";

/// Whether `merge-tree` failed because this git does not know `--write-tree`.
pub(super) fn too_old(o: &super::gitrun::Out) -> bool {
    o.code == Some(129) || o.stderr.contains("unknown option") || o.stderr.contains("usage: git merge-tree")
}

/// What the last check said, kept on the run (`run.conflicts`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Conflicts {
    #[serde(default)]
    pub pairs: Vec<Pair>,
    /// A reason for the whole check (a merge driver, a too old git); then there are no pairs.
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub checked_at: Option<DateTime<Utc>>,
}

impl Conflicts {
    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty() && self.note.is_empty() && self.checked_at.is_none()
    }

    /// The pairs one task is in.
    pub fn of<'a>(&'a self, task: &'a str) -> impl Iterator<Item = &'a Pair> + 'a {
        self.pairs.iter().filter(move |p| p.involves(task))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Clean,
    Conflicts,
    NotChecked,
}

/// Two branches and whether they merge cleanly. `b` is a task id, or the project's branch when `b_kind` is `project`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pair {
    pub a: String,
    pub b: String,
    pub b_kind: String,
    pub a_sha: String,
    pub b_sha: String,
    pub outcome: Outcome,
    /// Conflicted paths in an escaped form (text from the repository: data), at most `MAX_FILES`.
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub file_count: u32,
    #[serde(default)]
    pub why: String,
}

impl Pair {
    pub fn involves(&self, task: &str) -> bool {
        self.a == task || (self.b_kind == "task" && self.b == task)
    }

    fn same(&self, c: &Candidate) -> bool {
        self.a == c.a && self.b == c.b && self.b_kind == c.b_kind && self.a_sha == c.a_sha && self.b_sha == c.b_sha
    }
}

/// A task's branch as the check sees it: `top` when no other task's branch is based on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    pub task: String,
    pub branch: String,
    pub top: bool,
}

/// The run's task branches in plan order.
pub fn branches(run: &Run) -> Vec<Branch> {
    let trees: Vec<_> = run.tasks.iter().filter_map(|t| t.worktree.as_ref().map(|w| (t.id.clone(), w))).collect();
    trees
        .iter()
        .map(|(task, w)| Branch { task: task.clone(), branch: w.branch.clone(), top: !trees.iter().any(|(_, o)| o.base_kind == "task" && o.base_branch == w.branch) })
        .collect()
}

/// The limits of one pass (constants; tests make them small and may name a fake git).
pub struct Limits {
    pub max_pairs: usize,
    pub call: Duration,
    pub pass: Duration,
    #[cfg(test)]
    pub program: Option<PathBuf>,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_pairs: MAX_PAIRS,
            call: CALL_LIMIT,
            pass: PASS_LIMIT,
            #[cfg(test)]
            program: None,
        }
    }
}

impl Limits {
    fn git(&self, dir: &str) -> Git {
        let git = Git::new(PathBuf::from(dir));
        #[cfg(test)]
        let git = match &self.program {
            Some(p) => git.with_program(p),
            None => git,
        };
        git
    }
}

struct Candidate {
    a: String,
    b: String,
    b_kind: &'static str,
    a_sha: String,
    b_sha: String,
}

enum Merged {
    Clean,
    Conflicts(Vec<String>, u32),
    NotChecked(String),
    TooOld,
}

/// One pass of the check. With `only`, the pairs of that task are checked and the others keep their last result from `previous`.
pub fn check(project: &str, branches: &[Branch], only: Option<&str>, previous: &Conflicts, lim: &Limits, now: DateTime<Utc>) -> Conflicts {
    let started = Instant::now();
    let git = lim.git(project);
    let mut out = Conflicts { checked_at: Some(now), ..Default::default() };
    let refuse = |note: &str| Conflicts { note: note.to_string(), checked_at: Some(now), pairs: Vec::new() };
    if !git.yes("rev-parse", &["--is-inside-work-tree"]) {
        return refuse("not checked: the project is not a git repository any more");
    }
    // A configured merge driver is a program of the repository: it would run inside the merge, and no flag stops it (section 20.2).
    match git.run("config", &["--get-regexp", DRIVER_PATTERN]) {
        Ok(o) if o.code == Some(1) && o.stdout.trim().is_empty() => {}
        Ok(o) if o.success => return refuse(DRIVER_REFUSED),
        _ => return refuse("not checked: the repository's configuration could not be read"),
    }
    if let Some(t) = only {
        out.pairs = previous.pairs.iter().filter(|p| !p.involves(t)).cloned().collect();
    }
    let tips: Vec<(&Branch, String)> = branches
        .iter()
        .filter_map(|b| git.ok("rev-parse", &["--verify", &format!("refs/heads/{}^{{commit}}", b.branch)]).ok().filter(|s| is_commit_id(s)).map(|s| (b, s)))
        .collect();
    let wanted = |task: &str| only.is_none_or(|t| t == task);
    let mut cands = Vec::new();
    for (i, (a, a_sha)) in tips.iter().enumerate() {
        for (b, b_sha) in &tips[i + 1..] {
            if (wanted(&a.task) || wanted(&b.task)) && !related(&git, a_sha, b_sha) {
                cands.push(Candidate { a: a.task.clone(), b: b.task.clone(), b_kind: "task", a_sha: a_sha.clone(), b_sha: b_sha.clone() });
            }
        }
    }
    let head = git.ok("rev-parse", &["--verify", "HEAD^{commit}"]).ok().filter(|s| is_commit_id(s));
    if let Some(head) = head {
        let name = git.ok("rev-parse", &["--abbrev-ref", "HEAD"]).map(|n| super::worktree::clean_line(&n, 100)).unwrap_or_else(|_| "HEAD".into());
        for (a, a_sha) in tips.iter().filter(|(b, _)| b.top && wanted(&b.task)) {
            if !related(&git, a_sha, &head) {
                cands.push(Candidate { a: a.task.clone(), b: name.clone(), b_kind: "project", a_sha: a_sha.clone(), b_sha: head.clone() });
            }
        }
    }
    let merger = lim.git(project).with_timeout(lim.call);
    for (k, c) in cands.iter().enumerate() {
        let not = |why: String| Pair { a: c.a.clone(), b: c.b.clone(), b_kind: c.b_kind.into(), a_sha: c.a_sha.clone(), b_sha: c.b_sha.clone(), outcome: Outcome::NotChecked, files: Vec::new(), file_count: 0, why };
        if k >= lim.max_pairs {
            out.pairs.push(not(format!("more than {} pairs", lim.max_pairs)));
            continue;
        }
        if let Some(p) = previous.pairs.iter().find(|p| p.same(c) && p.outcome != Outcome::NotChecked) {
            out.pairs.push(p.clone());
            continue;
        }
        if started.elapsed() > lim.pass {
            out.pairs.push(not("the check ran out of time".into()));
            continue;
        }
        let pair = match merge(&merger, &c.a_sha, &c.b_sha, lim.call) {
            Merged::Clean => Pair { outcome: Outcome::Clean, ..not(String::new()) },
            Merged::Conflicts(files, file_count) => Pair { outcome: Outcome::Conflicts, files, file_count, ..not(String::new()) },
            Merged::NotChecked(why) => not(why),
            Merged::TooOld => return refuse(TOO_OLD),
        };
        out.pairs.push(pair);
    }
    out
}

/// Equal, or one is an ancestor of the other: there is nothing to merge. An answer git could not give counts as unrelated, so
/// the pair is checked and git says why it cannot be.
fn related(git: &Git, a: &str, b: &str) -> bool {
    let anc = |x: &str, y: &str| git.run("merge-base", &["--is-ancestor", x, y]).is_ok_and(|o| o.code == Some(0));
    a == b || anc(a, b) || anc(b, a)
}

fn merge(git: &Git, a: &str, b: &str, limit: Duration) -> Merged {
    let mut args: Vec<&str> = MERGE_TREE_FLAGS.to_vec();
    args.extend([a, b]);
    let o = match git.run("merge-tree", &args) {
        Ok(o) => o,
        Err(e) if e.contains("did not end") => return Merged::NotChecked(format!("git took longer than {} s", limit.as_secs().max(1))),
        Err(e) => return Merged::NotChecked(super::worktree::clean_line(&e, 200)),
    };
    match o.code {
        Some(0) => Merged::Clean,
        Some(1) => {
            let (files, count) = conflicted(&o.stdout);
            Merged::Conflicts(files, count)
        }
        _ if too_old(&o) => Merged::TooOld,
        _ if o.stderr.contains("unrelated histories") => Merged::NotChecked("the histories are unrelated".into()),
        _ => Merged::NotChecked(format!("git merge-tree failed: {}", super::worktree::clean_line(&o.stderr, 200))),
    }
}

/// The conflicted paths of `-z --name-only --no-messages` output: the tree id, then each path ended by NUL. A path holds no NUL, so
/// a newline, a quote or a leading dash in a name stays inside its one entry.
pub fn conflicted(stdout: &str) -> (Vec<String>, u32) {
    let mut seen: Vec<&str> = Vec::new();
    for p in stdout.split('\0').skip(1).filter(|p| !p.is_empty()) {
        if !seen.contains(&p) {
            seen.push(p);
        }
    }
    (seen.iter().take(MAX_FILES).map(|p| shown(p)).collect(), seen.len() as u32)
}

/// A path as it is kept and shown: control characters, quotes and backslashes escaped, cut to 300 characters.
pub fn shown(path: &str) -> String {
    crate::agent::children::cut(&path.escape_debug().to_string(), 300).to_string()
}
