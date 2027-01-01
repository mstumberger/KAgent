//! The join of a team (workflows.md sections 26.5 and 26.8, security work): a task's branch that passed its review goes into the run's
//! own branch `kagent/<run>/joined`. Nothing is checked out and no index or working tree is touched: the merge is computed in memory by the
//! one `merge-tree` form, the merge commit is made by `commit-tree`, and the one ref moves by `update-ref` with its old value (compare and
//! swap). Ids, never names, reach those commands; a repository that configures a merge driver (a program) is refused before the merge.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::gitrun::{is_commit_id, Git, DRIVER_PATTERN, MERGE_TREE_FLAGS};

/// Conflicted paths kept for the finding (the count is complete).
pub const MAX_PATHS: usize = 20;
/// The run branch's diff a writer gets with a conflict, at most.
pub const MAX_DIFF: usize = 8_000;

/// The run's branch, made from the run id only.
pub fn branch_of(run: &str) -> String {
    format!("kagent/{run}/joined")
}

/// The one message of a join's merge commit: no task text.
pub fn message(run: &str, n: u32) -> String {
    format!("KAgent: run {run} joins t{n}")
}

/// The two branches have both moved on, and this git cannot merge them in memory. There is no other way (20.1: nothing that touches the index
/// or a working tree).
pub const TOO_OLD: &str = "merging two branches needs git 2.38 or newer, and the git on this computer is older";

/// Why `merge-tree` gave no result, for the owner.
fn merge_failed(o: &super::gitrun::Out) -> String {
    if super::conflict::too_old(o) {
        return TOO_OLD.into();
    }
    format!("git merge-tree failed: {}", super::worktree::clean_line(&o.stderr, 200))
}

/// What one join did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Joined {
    /// The task is in the run's branch: `already`, `fast-forward` or `merge`; the branch's tip and the task's tip.
    In { how: &'static str, tip: String, task_tip: String },
    /// The merge does not go cleanly: the conflicted paths as git wrote them (data), their count, the run branch's tip.
    Conflicts { paths: Vec<String>, count: u32, joined_tip: String },
    /// The run's branch moved between the read and the write: nothing was overwritten.
    Moved,
    /// Nothing was written, for this reason.
    Refused(String),
}

/// One task in the run's branch, on the task (`team.join`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinRecord {
    pub how: String,
    /// The run branch's tip after the join.
    pub commit: String,
    pub task_tip: String,
    pub at: DateTime<Utc>,
}

/// The run's branch, on the run (`joined`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunJoined {
    pub branch: String,
    pub base: String,
    pub tip: String,
    /// In the order they were joined.
    #[serde(default)]
    pub tasks: Vec<JoinedTask>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinedTask {
    pub task: String,
    pub n: u32,
    pub how: String,
    pub commit: String,
    pub at: DateTime<Utc>,
}

/// A full commit id of `refs/heads/<branch>`, when it exists.
fn tip(git: &Git, branch: &str) -> Option<String> {
    git.ok("rev-parse", &["--verify", "--quiet", &format!("refs/heads/{branch}^{{commit}}")]).ok().filter(|s| is_commit_id(s))
}

fn ancestor(git: &Git, a: &str, b: &str) -> bool {
    git.run("merge-base", &["--is-ancestor", a, b]).is_ok_and(|o| o.code == Some(0))
}

/// Move the run's branch from `old` to `new` (compare and swap); `Moved` when it is no longer at `old`.
fn move_ref(git: &Git, run: &str, new: &str, old: &str) -> Result<(), Joined> {
    let name = format!("refs/heads/{}", branch_of(run));
    match git.run("update-ref", &["--no-deref", &name, new, old]) {
        Ok(o) if o.success => Ok(()),
        Ok(o) => {
            let now = tip(git, &branch_of(run));
            let zero = old.bytes().all(|b| b == b'0');
            if (zero && now.is_some()) || (!zero && now.as_deref() != Some(old)) {
                Err(Joined::Moved)
            } else {
                Err(Joined::Refused(format!("the run's branch could not be moved: {}", super::worktree::clean_line(&o.stderr, 200))))
            }
        }
        Err(e) => Err(Joined::Refused(e)),
    }
}

/// Join the branch of task `n` (`kagent/<run>/t<n>`) into the run's branch, made at `base` when it does not exist yet.
pub fn join(project: &str, run: &str, n: u32, base: &str, task_branch: &str) -> Joined {
    match join_inner(project, run, n, base, task_branch) {
        Ok(j) | Err(j) => j,
    }
}

fn join_inner(project: &str, run: &str, n: u32, base: &str, task_branch: &str) -> Result<Joined, Joined> {
    let git = Git::new(project);
    if !git.yes("rev-parse", &["--is-inside-work-tree"]) {
        return Err(Joined::Refused("the project is not a git repository any more".into()));
    }
    // A configured merge driver is a program of the repository: no flag stops it inside a merge (section 20.2).
    match git.run("config", &["--get-regexp", DRIVER_PATTERN]) {
        Ok(o) if o.code == Some(1) && o.stdout.trim().is_empty() => {}
        Ok(o) if o.success => return Err(Joined::Refused("this repository configures a merge driver, which is a program KAgent will not run: nothing was joined".into())),
        _ => return Err(Joined::Refused("the repository's configuration could not be read: nothing was joined".into())),
    }
    let branch = branch_of(run);
    // Someone works on the run's branch: it is not moved under them.
    let list = git.ok("worktree", &["list", "--porcelain"]).map_err(Joined::Refused)?;
    let mut path = String::new();
    for line in list.lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            path = p.to_string();
        } else if line == format!("branch refs/heads/{branch}") {
            return Err(Joined::Refused(format!("the run's branch is checked out at {}: KAgent does not move a branch that is checked out", super::worktree::clean_line(&path, 200))));
        }
    }
    let task_tip = tip(&git, task_branch).ok_or_else(|| Joined::Refused(format!("the branch of task t{n} is gone")))?;
    let joined = match tip(&git, &branch) {
        Some(j) => j,
        None => {
            if !is_commit_id(base) {
                return Err(Joined::Refused("the run has no base commit".into()));
            }
            move_ref(&git, run, base, &"0".repeat(base.len()))?;
            base.to_string()
        }
    };
    if ancestor(&git, &task_tip, &joined) {
        return Ok(Joined::In { how: "already", tip: joined, task_tip });
    }
    if ancestor(&git, &joined, &task_tip) {
        move_ref(&git, run, &task_tip, &joined)?;
        return Ok(Joined::In { how: "fast-forward", tip: task_tip.clone(), task_tip });
    }
    let mut args: Vec<&str> = MERGE_TREE_FLAGS.to_vec();
    args.extend([joined.as_str(), task_tip.as_str()]);
    let merged = Git::new(project).with_timeout(super::conflict::CALL_LIMIT).run("merge-tree", &args).map_err(Joined::Refused)?;
    match merged.code {
        Some(0) => {}
        Some(1) => {
            let (paths, count) = raw_paths(&merged.stdout);
            return Ok(Joined::Conflicts { paths, count, joined_tip: joined });
        }
        _ => return Err(Joined::Refused(merge_failed(&merged))),
    }
    let tree = merged.stdout.split('\0').next().unwrap_or_default().trim().to_string();
    if !is_commit_id(&tree) {
        return Err(Joined::Refused("git merge-tree gave no tree".into()));
    }
    // The repository's own identity when it has one; else KAgent's, for this commit only (nothing is written to the config).
    let has_identity = git.ok("config", &["--get", "user.email"]).is_ok_and(|e| !e.is_empty());
    let maker = if has_identity { Git::new(project) } else { Git::new(project).with_identity() };
    let commit = maker.ok("commit-tree", &[&tree, "-p", &joined, "-p", &task_tip, "-m", &message(run, n)]).map_err(Joined::Refused)?;
    if !is_commit_id(&commit) {
        return Err(Joined::Refused("git commit-tree gave no commit".into()));
    }
    move_ref(&git, run, &commit, &joined)?;
    Ok(Joined::In { how: "merge", tip: commit, task_tip })
}

/// The conflicted paths of `-z --name-only --no-messages` output, as git wrote them: the tree id, then each path ended by NUL.
fn raw_paths(stdout: &str) -> (Vec<String>, u32) {
    let mut seen: Vec<&str> = Vec::new();
    for p in stdout.split('\0').skip(1).filter(|p| !p.is_empty()) {
        if !seen.contains(&p) {
            seen.push(p);
        }
    }
    (seen.iter().take(MAX_PATHS).map(|p| p.to_string()).collect(), seen.len() as u32)
}

/// What the run's branch did to `paths` since `base`, for the writer of a conflicting task (cut; data). The paths come from git's own
/// output and are passed after `--` as literal pathspecs.
pub fn conflict_diff(project: &str, base: &str, joined: &str, paths: &[String]) -> String {
    if !is_commit_id(base) || !is_commit_id(joined) {
        return String::new();
    }
    let specs: Vec<String> = paths.iter().map(|p| format!(":(literal){p}")).collect();
    let mut args = vec!["--no-ext-diff", "--no-textconv", "--no-color", base, joined, "--"];
    args.extend(specs.iter().map(String::as_str));
    match Git::new(project).run("diff", &args) {
        Ok(o) if o.success => crate::util::truncate_str(&o.stdout, MAX_DIFF).to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::gitrun::Out;

    #[test]
    fn a_too_old_git_is_said_in_words_and_any_other_failure_in_gits_own() {
        let out = |code, stderr: &str| Out { success: false, code: Some(code), stdout: String::new(), stderr: stderr.into() };
        // What git 2.34.1 answers.
        assert_eq!(merge_failed(&out(129, "usage: git merge-tree <base-tree> <branch1> <branch2>")), TOO_OLD);
        assert_eq!(merge_failed(&out(129, "error: unknown option `write-tree'")), TOO_OLD);
        assert_eq!(merge_failed(&out(128, "fatal: bad object")), "git merge-tree failed: fatal: bad object");
    }
}
