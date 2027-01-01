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
    // `status` can run a clean filter (a file whose time stamps changed is read again): the filters are read first.
    guard(&git)?;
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
    names_in(project, run, n, label, None)
}

/// The longest name of a self build's branch.
pub const SELF_BRANCH_MAX: usize = 80;

/// Whether `name` is the branch of a self build (factory.md section 10.7): `self/<KEY>-<N>-<slug>`, the slug lower case letters and
/// digits in words joined by single `-`, at most 80 characters. Nothing else is accepted as a branch name from outside the engine.
pub fn valid_self_branch(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("self/") else { return false };
    if name.len() > SELF_BRANCH_MAX {
        return false;
    }
    let mut parts = rest.split('-');
    let prefix_ok = parts.next().is_some_and(|p| (1..=12).contains(&p.len()) && p.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()));
    let number_ok = parts.next().is_some_and(|n| (1..=9).contains(&n.len()) && n.chars().all(|c| c.is_ascii_digit()));
    let words: Vec<&str> = parts.collect();
    prefix_ok && number_ok && !words.is_empty() && words.iter().all(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()))
}

/// As `names_for`; a self build (`self_branch`, checked by `valid_self_branch`) has its task 1 on that branch and task N on
/// `<name>-t<N>`. The folder is the same as for any run.
pub fn names_in(project: &str, run: &str, n: u32, label: Option<&str>, self_branch: Option<&str>) -> Result<(PathBuf, String), String> {
    let (path, branch) = names_plain(project, run, n, label)?;
    match self_branch {
        None => Ok((path, branch)),
        Some(name) if valid_self_branch(name) && label.is_none() => Ok((path, if n == 1 { name.to_string() } else { format!("{name}-t{n}") })),
        Some(name) => Err(format!("'{name}' is not the branch of a self build")),
    }
}

fn names_plain(project: &str, run: &str, n: u32, label: Option<&str>) -> Result<(PathBuf, String), String> {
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
pub(super) fn exclude_kagent(git: &Git) -> Result<(), String> {
    if git.yes("check-ignore", &["-q", ".kagent/worktrees/x"]) {
        return Ok(());
    }
    let common = git.ok("rev-parse", &["--git-common-dir"])?;
    let common = if Path::new(&common).is_absolute() { PathBuf::from(common) } else { git.dir().join(common) };
    let file = common.join("info").join("exclude");
    std::fs::create_dir_all(common.join("info")).map_err(|e| e.to_string())?;
    if std::fs::symlink_metadata(&file).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err("info/exclude is a symlink: KAgent writes no file it points to".into());
    }
    let old = std::fs::read_to_string(&file).unwrap_or_default();
    if !old.lines().any(|l| l.trim() == ".kagent/") {
        // Appended, never rewritten: a line the owner adds meanwhile is not lost.
        let sep = if old.is_empty() || old.ends_with('\n') { "" } else { "\n" };
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).create(true).open(&file).map_err(|e| format!("info/exclude could not be written: {e}"))?;
        f.write_all(format!("{sep}.kagent/\n").as_bytes()).map_err(|e| format!("info/exclude could not be written: {e}"))?;
    }
    Ok(())
}

/// `<root>/.kagent/worktrees`, made when missing. Refused when `.kagent` or `.kagent/worktrees` is a symlink, or its real path is
/// not under the root's: a worktree is never made outside the project (coders.md section 8.2).
pub(super) fn home(root: &Path) -> Result<PathBuf, String> {
    let kagent = root.join(".kagent");
    let home = kagent.join("worktrees");
    for p in [&kagent, &home] {
        if std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(format!("{} is a symlink: KAgent makes worktrees only inside the project", p.display()));
        }
    }
    std::fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    let (real_root, real_home) = (std::fs::canonicalize(root).map_err(|e| e.to_string())?, std::fs::canonicalize(&home).map_err(|e| e.to_string())?);
    if !real_home.starts_with(&real_root) {
        return Err(format!("{} is not inside the project: KAgent makes worktrees only there", home.display()));
    }
    Ok(home)
}

/// The exact commands of Git LFS, as `git lfs install` writes them, with and without `--skip-smudge` (git runs a filter's value
/// through a shell: nothing else passes).
const LFS: [(&str, &str); 5] = [
    ("filter.lfs.clean", "git-lfs clean -- %f"),
    ("filter.lfs.smudge", "git-lfs smudge -- %f"),
    ("filter.lfs.smudge", "git-lfs smudge --skip -- %f"),
    ("filter.lfs.process", "git-lfs filter-process"),
    ("filter.lfs.process", "git-lfs filter-process --skip"),
];

/// The guard before every git call that can run a program of the repository in `git`'s folder (coders.md section 8.2), read as
/// seen from that folder (its `config.worktree` too): a filter or an LFS extension that is not exactly Git LFS's, an include by
/// branch, `core.worktree`, `core.bare = true`. `Ok(true)` when Git LFS is configured, `Ok(false)` for nothing, else why not.
pub fn guard(git: &Git) -> Result<bool, String> {
    layout(git)?;
    let inc = git.run("config", &["--get-regexp", super::gitrun::INCLUDE_PATTERN])?;
    if inc.success {
        let key = inc.stdout.lines().next().unwrap_or("").split(' ').next().unwrap_or("");
        return Err(format!("the repository includes configuration by branch ({}): it would switch on in the run's branch, so KAgent runs no git there", clean_line(key, 120)));
    }
    filters(git)
}

/// What git does in the folder of the call, not a configuration key (a bare clone's linked worktree and a submodule set `core.bare`
/// and `core.worktree` and are fine): git must not see a bare repository there, and the work tree it uses must be the one git finds
/// from that folder (the nearest folder above it, or itself, that holds `.git`), never another one a `core.worktree` names.
fn layout(git: &Git) -> Result<(), String> {
    if git.ok("rev-parse", &["--is-bare-repository"]).is_ok_and(|v| v == "true") {
        return Err("git sees a bare repository here (core.bare): KAgent runs no git there".into());
    }
    let top = git.ok("rev-parse", &["--show-toplevel"]).map_err(|e| format!("git could not name the work tree: {}", clean_line(&e, 160)))?;
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let here = real(git.dir());
    let found = here.ancestors().find(|a| std::fs::symlink_metadata(a.join(".git")).is_ok()).map(Path::to_path_buf);
    if found.as_deref() != Some(real(Path::new(&top)).as_path()) {
        return Err(format!("git would work on {} (core.worktree), not on this folder: KAgent runs no git there", clean_line(&top, 160)));
    }
    Ok(())
}

/// The guard for the folder `dir` (callers outside the engine's own git).
pub fn guard_dir(dir: &Path) -> Result<bool, String> {
    guard(&Git::new(dir))
}

/// Why `worktree add` failed, in words the caller can act on: a partial clone cannot fetch the files it lacks (KAgent starts no
/// transport, section 8.2).
pub fn add_failed(git: &Git, error: String) -> String {
    if git.ok("config", &["--get", "extensions.partialclone"]).is_ok_and(|v| !v.is_empty()) || error.contains("promisor remote") || error.contains("lazy fetching disabled") {
        return "the project is a partial clone and KAgent fetches nothing: fetch the missing objects first (git fetch), or call again with `worktree: false`".into();
    }
    error
}

/// The filter programs and LFS extensions the configuration names: `Ok(true)` when the only ones are Git LFS's exact commands.
fn filters(git: &Git) -> Result<bool, String> {
    let out = git.run("config", &["--get-regexp", super::gitrun::FILTER_PATTERN])?;
    if !out.success {
        // Exit 1: no such key.
        return if out.code == Some(1) { Ok(false) } else { Err(format!("the filters could not be read: {}", clean_line(&out.stderr, 200))) };
    }
    let mut lfs = false;
    for line in out.stdout.lines().filter(|l| !l.trim().is_empty()) {
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        if LFS.iter().any(|(k, v)| *k == key && *v == value) {
            lfs = true;
            continue;
        }
        return Err(format!("the repository configures the filter program {}: a checkout and a commit would run it, so KAgent makes no worktree", clean_line(key, 120)));
    }
    Ok(lfs)
}

/// Is `sha` a commit of the project's repository?
pub fn has_commit(project: &str, sha: &str) -> bool {
    super::gitrun::is_commit_id(sha) && Git::new(project).ok("cat-file", &["-t", sha]).is_ok_and(|kind| kind == "commit")
}

/// Make the worktree of task `n` on a new branch from `base` (a commit id). An existing one of the same names (the daemon stopped
/// between making it and saving it) is used as it is.
pub fn create(project: &str, run: &str, n: u32, base: &str) -> Result<(String, String), String> {
    create_for(project, run, n, base, None)
}

/// As `create`, for a candidate of a comparison when `label` is given.
pub fn create_for(project: &str, run: &str, n: u32, base: &str, label: Option<&str>) -> Result<(String, String), String> {
    create_in(project, run, n, base, label, None)
}

/// As `create_for`, on the branch of a self build when `self_branch` is given.
pub fn create_in(project: &str, run: &str, n: u32, base: &str, label: Option<&str>, self_branch: Option<&str>) -> Result<(String, String), String> {
    let (path, branch) = names_in(project, run, n, label, self_branch)?;
    if base.is_empty() || !base.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("the base is not a commit id".into());
    }
    let git = Git::new(project);
    home(Path::new(project))?;
    guard(&git)?;
    exclude_kagent(&git)?;
    let path_s = path.to_string_lossy().to_string();
    if path.join(".git").exists() && git.yes("rev-parse", &["--verify", &format!("refs/heads/{branch}")]) {
        return Ok((path_s, branch));
    }
    git.ok("worktree", &["add", "-b", &branch, "--", &path_s, base]).map_err(|e| add_failed(&git, e))?;
    Ok((path_s, branch))
}

/// The tip of a branch, when it exists.
pub fn tip(project: &str, branch: &str) -> Option<String> {
    Git::new(project).ok("rev-parse", &["--verify", &format!("refs/heads/{branch}^{{commit}}")]).ok()
}

/// A character a line of data loses: a control character, or one that reorders or hides text (bidirectional controls and
/// isolates, zero-width and other invisible characters, the byte order mark, the Arabic letter mark, the tag characters).
pub fn hides(c: char) -> bool {
    c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}' | '\u{061C}' | '\u{2060}'..='\u{2064}' | '\u{00AD}' | '\u{180E}' | '\u{E0000}'..='\u{E007F}')
}

/// A line from a worker or a commit is data: one line, nothing that hides or reorders text, cut.
pub fn clean_line(text: &str, max: usize) -> String {
    let one: String = text.lines().next().unwrap_or("").chars().filter(|c| !hides(*c)).collect();
    crate::agent::children::cut(one.trim(), max).to_string()
}

/// KAgent's commit of what a round left in the worktree: `add --all`, then a commit when something is staged. The sha, or `None`
/// when nothing changed. The subject has no task text.
pub fn commit_round(path: &str, run: &str, n: u32, round: u32) -> Result<Option<String>, String> {
    let git = Git::new(path);
    // `add` runs a clean filter: one a worker configured meanwhile is refused here too.
    guard(&git)?;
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
    // A diff of the working tree runs the clean filters: the guard first, in that folder.
    if let Err(why) = guard(&git) {
        return format!("no git diff: not read: {why}; read the files");
    }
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
    cleanup_in(project, run, n, branch, label, None)
}

/// As `cleanup_for`, for a self build's branch when `self_branch` is given.
pub fn cleanup_in(project: &str, run: &str, n: u32, branch: &str, label: Option<&str>, self_branch: Option<&str>) -> Cleanup {
    let keep = |why: &str| Cleanup::Kept(why.to_string());
    let Ok((path, expected)) = names_in(project, run, n, label, self_branch) else { return keep("not a worktree KAgent made") };
    if expected != branch {
        return keep("the branch is not the one KAgent made for it");
    }
    cleanup_path(project, &path, branch)
}

/// The rules of `cleanup_in` for a folder and a branch whose names were checked by the caller (W5's tasks, a coder run's tree).
pub(super) fn cleanup_path(project: &str, path: &Path, branch: &str) -> Cleanup {
    let keep = |why: &str| Cleanup::Kept(why.to_string());
    let path_s = path.to_string_lossy().to_string();
    let main = Git::new(project);
    let Ok(list) = main.ok("worktree", &["list", "--porcelain"]) else { return keep("the worktree list could not be read") };
    let mut block = list.split("\n\n").filter(|b| b.lines().next().is_some_and(|l| l.strip_prefix("worktree ").is_some_and(|p| Path::new(p) == path || std::fs::canonicalize(p).ok() == std::fs::canonicalize(path).ok())));
    let Some(block) = block.next() else { return keep("it is not a worktree of this project (already removed?)") };
    if block.lines().any(|l| l.starts_with("locked")) {
        return keep("it is locked");
    }
    // `status` and `worktree remove` (which runs one) can run a filter planted in the worktree: the guard first, in that folder.
    if let Err(why) = guard(&Git::new(path)) {
        return Cleanup::Kept(format!("not read: {why}"));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_self_branch_has_one_shape_and_names_its_tasks_after_it() {
        for ok in ["self/KA-14-fix-the-loop", "self/KA2-7-x", "self/IN-1-work"] {
            assert!(valid_self_branch(ok), "{ok}");
        }
        let long = format!("self/KA-1-{}", "a".repeat(80));
        for bad in ["", "self/", "self/KA-14", "self/KA-14-", "self/KA-14--x", "self/ka-14-x", "self/KA-14-Fix", "self/KA-14-x/..", "kagent/KA-14-x", "self/KA-14-x y", "self/KA-14-x;rm", "self/-1-x", long.as_str()] {
            assert!(!valid_self_branch(bad), "{bad}");
        }
        let (p1, b1) = names_in("/p", "run_0a1b2c3d", 1, None, Some("self/KA-14-fix")).unwrap();
        let (p2, b2) = names_in("/p", "run_0a1b2c3d", 2, None, Some("self/KA-14-fix")).unwrap();
        assert_eq!((b1.as_str(), b2.as_str()), ("self/KA-14-fix", "self/KA-14-fix-t2"));
        assert_eq!((p1, p2), (PathBuf::from("/p/.kagent/worktrees/run_0a1b2c3d-t1"), PathBuf::from("/p/.kagent/worktrees/run_0a1b2c3d-t2")), "the folders are the run's as always");
        assert!(names_in("/p", "run_0a1b2c3d", 1, None, Some("self/../x")).is_err());
        assert!(names_in("/p", "run_0a1b2c3d", 1, Some("A"), Some("self/KA-14-fix")).is_err(), "a candidate of a comparison is never a self build");
        assert_eq!(names_in("/p", "run_0a1b2c3d", 3, None, None).unwrap().1, "kagent/run_0a1b2c3d/t3");
    }
}
