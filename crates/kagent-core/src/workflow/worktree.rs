//! A worktree and a branch per task (workflows.md section 13.6): made from the run id and the position of the task only, based on
//! the project's commit or on the branch of the task it depends on, committed by KAgent after each round, removed only when nothing
//! would be lost. Every git call goes through `gitrun::Git`.

use std::path::{Path, PathBuf};

use super::gitrun::Git;

/// The project as a run sees it when its first worktree is made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoInfo {
    pub root: PathBuf,
    pub sha: String,
    /// The branch HEAD is on, or `HEAD` when it is detached.
    pub branch: String,
    pub dirty: bool,
}

/// Whether `project` can have worktrees: the root of a git repository (or of a linked worktree of one) with a commit.
pub fn inspect(project: &str) -> Result<RepoInfo, String> {
    let git = Git::new(project);
    if !git.yes("rev-parse", &["--is-inside-work-tree"]) {
        return Err("the project is not a git repository: worktrees need one (run `git init` and make a commit, or use a workflow without isolation)".into());
    }
    let top = git.ok("rev-parse", &["--show-toplevel"])?;
    let (top, here) = (std::fs::canonicalize(&top).unwrap_or_else(|_| PathBuf::from(&top)), std::fs::canonicalize(project).unwrap_or_else(|_| PathBuf::from(project)));
    if top != here {
        return Err(format!("the project folder is not the root of its repository ({}): open the repository's own folder as the project", top.display()));
    }
    let sha = git.ok("rev-parse", &["--verify", "HEAD^{commit}"]).map_err(|_| "the project has no commit yet: make one first, a worktree is made from a commit".to_string())?;
    let branch = git.ok("rev-parse", &["--abbrev-ref", "HEAD"]).unwrap_or_else(|_| "HEAD".into());
    let dirty = !git.ok("status", &["--porcelain"])?.is_empty();
    Ok(RepoInfo { root: top, sha, branch, dirty })
}

/// The names of task number `n` of run `run`. The run id must be `run_` and 8 hex digits: nothing of a task goes into a name.
pub fn names(project: &str, run: &str, n: u32) -> Result<(PathBuf, String), String> {
    names_for(project, run, n, None)
}

/// As `names`; a candidate of a comparison has its neutral label in place of the position (`cand-A`), so nothing in the folder or the
/// branch tells the reviewer who made it (workflows.md section 22.4). The label is one of `A` to `D`, nothing else.
pub fn names_for(project: &str, run: &str, n: u32, label: Option<&str>) -> Result<(PathBuf, String), String> {
    let ok = run.strip_prefix("run_").is_some_and(|h| h.len() == 8 && h.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    if !ok || n == 0 || n > 999 {
        return Err(format!("'{run}' is not a run id of KAgent"));
    }
    let tag = match label {
        Some(l) if super::compare::LABELS.contains(&l) => format!("cand-{l}"),
        Some(l) => return Err(format!("'{l}' is not a label of a comparison")),
        None => format!("t{n}"),
    };
    Ok((Path::new(project).join(".kagent").join("worktrees").join(format!("{run}-{tag}")), format!("kagent/{run}/{tag}")))
}

/// `.kagent/` goes into the repository's `info/exclude` unless it is ignored already; `.gitignore` is never touched.
fn exclude_kagent(git: &Git) -> Result<(), String> {
    if git.yes("check-ignore", &["-q", ".kagent/worktrees/x"]) {
        return Ok(());
    }
    let common = git.ok("rev-parse", &["--git-common-dir"])?;
    let common = if Path::new(&common).is_absolute() { PathBuf::from(common) } else { git.dir().join(common) };
    let file = common.join("info").join("exclude");
    std::fs::create_dir_all(common.join("info")).map_err(|e| e.to_string())?;
    let old = std::fs::read_to_string(&file).unwrap_or_default();
    if !old.lines().any(|l| l.trim() == ".kagent/") {
        let sep = if old.is_empty() || old.ends_with('\n') { "" } else { "\n" };
        std::fs::write(&file, format!("{old}{sep}.kagent/\n")).map_err(|e| format!("info/exclude could not be written: {e}"))?;
    }
    Ok(())
}

/// Make the worktree of task `n` on a new branch from `base` (a commit id). An existing one of the same names (the daemon stopped
/// between making it and saving it) is used as it is.
pub fn create(project: &str, run: &str, n: u32, base: &str) -> Result<(String, String), String> {
    create_for(project, run, n, base, None)
}

/// As `create`, for a candidate of a comparison when `label` is given.
pub fn create_for(project: &str, run: &str, n: u32, base: &str, label: Option<&str>) -> Result<(String, String), String> {
    let (path, branch) = names_for(project, run, n, label)?;
    if base.is_empty() || !base.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("the base is not a commit id".into());
    }
    let git = Git::new(project);
    exclude_kagent(&git)?;
    let path_s = path.to_string_lossy().to_string();
    if path.join(".git").exists() && git.yes("rev-parse", &["--verify", &format!("refs/heads/{branch}")]) {
        return Ok((path_s, branch));
    }
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new("."))).map_err(|e| e.to_string())?;
    git.ok("worktree", &["add", "-b", &branch, "--", &path_s, base])?;
    Ok((path_s, branch))
}

/// The tip of a branch, when it exists.
pub fn tip(project: &str, branch: &str) -> Option<String> {
    Git::new(project).ok("rev-parse", &["--verify", &format!("refs/heads/{branch}^{{commit}}")]).ok()
}

/// A line from a worker or a commit is data: one line, no control characters, cut.
pub fn clean_line(text: &str, max: usize) -> String {
    let one: String = text.lines().next().unwrap_or("").chars().filter(|c| !c.is_control()).collect();
    crate::agent::children::cut(one.trim(), max).to_string()
}

/// KAgent's commit of what a round left in the worktree: `add --all`, then a commit when something is staged. The sha, or `None`
/// when nothing changed. The subject has no task text.
pub fn commit_round(path: &str, run: &str, n: u32, round: u32) -> Result<Option<String>, String> {
    let git = Git::new(path);
    git.ok("add", &["--all"])?;
    if git.yes("diff", &["--cached", "--quiet"]) {
        return Ok(None);
    }
    let subject = format!("KAgent: run {run} task t{n} round {round}");
    // The repository's own identity when it has one; else KAgent's, for this commit only (nothing is written to the config).
    let has_identity = git.ok("config", &["--get", "user.email"]).is_ok_and(|e| !e.is_empty());
    let committer = if has_identity { Git::new(path) } else { Git::new(path).with_identity() };
    committer.ok("commit", &["--no-verify", "--no-gpg-sign", "-m", &subject])?;
    Ok(Some(git.ok("rev-parse", &["HEAD"])?))
}

/// The work of a task against its base: committed and not, as text for a reviewer (cut).
pub fn diff_against(path: &str, base: &str, files: &[String]) -> String {
    const MAX: usize = 40_000;
    let git = Git::new(path);
    let rel = super::git::relative(path, files);
    let mut args = vec!["--no-ext-diff", "--no-textconv", "--no-color", "-M", base, "--"];
    args.extend(rel.iter().map(String::as_str));
    let out = match git.run("diff", &args) {
        Ok(o) if o.success => o.stdout,
        Ok(o) => format!("git diff failed: {}", o.stderr),
        Err(e) => e,
    };
    if out.len() > MAX { format!("{}\n(cut: the diff is longer than {MAX} bytes; read the files)", crate::util::truncate_str(&out, MAX)) } else { out }
}

/// The commits of `branch` above `base`, oldest first: (sha, subject), and how many there are.
pub fn commits(project: &str, base: &str, branch: &str) -> (Vec<(String, String)>, u32) {
    let git = Git::new(project);
    let range = format!("{base}..refs/heads/{branch}");
    let count = git.ok("rev-list", &["--count", &range]).ok().and_then(|c| c.parse().ok()).unwrap_or(0);
    let log = git.ok("log", &["--reverse", "--format=%H%x1f%s", "-n", "20", &range]).unwrap_or_default();
    let rows = log.lines().filter_map(|l| l.split_once('\u{1f}')).map(|(sha, s)| (sha.to_string(), clean_line(s, 120))).collect();
    (rows, count)
}

/// What cleanup says about one worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cleanup {
    Removed,
    Kept(String),
}

/// Remove the worktree of a finished task when nothing would be lost (workflows.md section 13.7): the folder is the one KAgent made,
/// it is a linked worktree of the project, its tree is clean (no change, no untracked file), the branch exists and holds its HEAD,
/// and it is not locked. `worktree remove` without `--force`.
pub fn cleanup(project: &str, run: &str, n: u32, branch: &str) -> Cleanup {
    cleanup_for(project, run, n, branch, None)
}

/// As `cleanup`, for a candidate of a comparison when `label` is given.
pub fn cleanup_for(project: &str, run: &str, n: u32, branch: &str, label: Option<&str>) -> Cleanup {
    let keep = |why: &str| Cleanup::Kept(why.to_string());
    let Ok((path, expected)) = names_for(project, run, n, label) else { return keep("not a worktree KAgent made") };
    if expected != branch {
        return keep("the branch is not the one KAgent made for it");
    }
    let path_s = path.to_string_lossy().to_string();
    let main = Git::new(project);
    let Ok(list) = main.ok("worktree", &["list", "--porcelain"]) else { return keep("the worktree list could not be read") };
    let mut block = list.split("\n\n").filter(|b| b.lines().next().is_some_and(|l| l.strip_prefix("worktree ").is_some_and(|p| Path::new(p) == path || std::fs::canonicalize(p).ok() == std::fs::canonicalize(&path).ok())));
    let Some(block) = block.next() else { return keep("it is not a worktree of this project (already removed?)") };
    if block.lines().any(|l| l.starts_with("locked")) {
        return keep("it is locked");
    }
    let wt = Git::new(&path_s);
    match wt.ok("status", &["--porcelain"]) {
        Ok(s) if s.is_empty() => {}
        Ok(_) => return keep("it has changes or files that are not committed"),
        Err(e) => return keep(&format!("its state could not be read: {e}")),
    }
    let Some(branch_tip) = tip(project, branch) else { return keep("its branch is gone") };
    let Ok(head) = wt.ok("rev-parse", &["--verify", "HEAD^{commit}"]) else { return keep("its HEAD could not be read") };
    if head != branch_tip && !main.yes("merge-base", &["--is-ancestor", &head, &format!("refs/heads/{branch}")]) {
        return keep("its HEAD holds commits that are not on its branch (another branch or a detached HEAD): they would be lost");
    }
    match main.ok("worktree", &["remove", &path_s]) {
        Ok(_) => Cleanup::Removed,
        Err(e) => Cleanup::Kept(e),
    }
}
