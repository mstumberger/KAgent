//! A coder run's own worktree and its review (coders.md section 8; security work). W5's module and git function
//! (`worktree.rs`, `gitrun.rs`) with one more place: `<project>/.kagent/worktrees/coder-<tag>` on `kagent/coder/<tag>`, the tag drawn
//! by KAgent and never reused. The owner's checkout is only read; nothing here merges, switches, resets, removes or deletes.
//! Every name and subject read back from git is the run's data: one line, no control characters, cut.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::gitrun::Git;

/// How many tags are drawn before a start gives up (a taken branch or folder is never reused).
const TRIES: usize = 3;
const MAX_TEXT: usize = 4_000;
const MAX_CHANGED: usize = 200;
const MAX_COMMITS: usize = 20;
const MAX_LISTED: usize = 50;

/// The worktree a run got.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoderTree {
    pub path: String,
    pub branch: String,
    /// The commit it was made from.
    pub base: String,
    /// The project had uncommitted changes: the run started without them.
    pub dirty_project: bool,
    /// The repository uses Git LFS: its files are pointers in this worktree (not downloaded).
    #[serde(default)]
    pub lfs: bool,
}

/// `<8 lowercase hex>`: the only tag a name is made from.
pub fn valid_tag(tag: &str) -> bool {
    tag.len() == 8 && tag.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A fresh tag (random).
pub fn new_tag() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..8].to_string()
}

/// The folder and the branch of tag `tag` in `project`.
pub fn names(project: &str, tag: &str) -> Result<(PathBuf, String), String> {
    if !valid_tag(tag) {
        return Err(format!("'{tag}' is not a tag of a coder worktree"));
    }
    Ok((Path::new(project).join(".kagent").join("worktrees").join(format!("coder-{tag}")), format!("kagent/coder/{tag}")))
}

/// The tag of a folder KAgent made for a coder run, from its last component.
fn tag_of(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    name.strip_prefix("coder-").filter(|t| valid_tag(t)).map(str::to_string)
}

/// Whether `project` can have a worktree (W5's `inspect`: the root of a repository with a commit). The reason when not.
pub fn ready(project: &str) -> Result<super::worktree::RepoInfo, String> {
    super::worktree::inspect(project)
}

/// `Ok` when the real path of `path` is under the real path of `<root>/.kagent/worktrees` (coders.md section 8.2).
fn inside(root: &Path, path: &Path) -> Result<(), String> {
    // The expected folder from the project's real path, never by resolving `.kagent/worktrees` itself (a symlink swapped in would
    // resolve on both sides).
    let home = std::fs::canonicalize(root).map_err(|e| e.to_string())?.join(".kagent").join("worktrees");
    match std::fs::canonicalize(path) {
        Ok(real) if real.parent() == Some(home.as_path()) => Ok(()),
        _ => Err(format!("the new worktree {} is not inside the project", path.display())),
    }
}

/// Whether `folder` is inside a git work tree: `Ok(false)` only when git says it is not a git repository; any other failure (a git
/// folder KAgent does not accept, dubious ownership, a time limit) is an error, never "a plain folder" (coders.md section 8.1).
pub fn in_repo(folder: &str) -> Result<bool, String> {
    let out = Git::new(folder).run("rev-parse", &["--is-inside-work-tree"])?;
    if out.success {
        return Ok(out.stdout.trim() == "true");
    }
    if out.stderr.contains("not a git repository") {
        return Ok(false);
    }
    Err(format!("git could not read the folder: {}", super::worktree::clean_line(&out.stderr, 200)))
}

/// Make a new worktree for a run of `project` from its HEAD, with tags from `draw` (tests give their own). A tag whose folder or
/// branch exists is skipped; after `TRIES` the call fails. The checkout's HEAD, index and files are not touched.
pub fn create(project: &str, max: usize, mut draw: impl FnMut() -> String) -> Result<CoderTree, String> {
    let repo = ready(project)?;
    let root = repo.root.to_string_lossy().to_string();
    // The cap (coders.md section 8.1): every kept worktree is a whole checkout plus what the run built in it.
    let have = entries(&root)?.len();
    if have >= max {
        return Err(format!("this project has {have} coder worktrees, the cap is {max} (coders.maxWorktrees): list them with coder_sessions {{action: worktrees}}, remove the ones you no longer need with `git worktree remove <folder>` (`git worktree prune` for one whose folder is gone, it still counts), or raise the cap in Settings -> Coding agents -> Limits and worktrees"));
    }
    let git = Git::new(&root);
    super::worktree::home(&repo.root)?;
    let lfs = super::worktree::guard(&git)?;
    super::worktree::exclude_kagent(&git)?;
    for _ in 0..TRIES {
        let tag = draw();
        let (path, branch) = names(&root, &tag)?;
        if path.exists() || git.yes("rev-parse", &["--verify", "--quiet", &format!("refs/heads/{branch}")]) {
            continue;
        }
        let path_s = path.to_string_lossy().to_string();
        git.ok("worktree", &["add", "-b", &branch, "--", &path_s, &repo.sha]).map_err(|e| super::worktree::add_failed(&git, e))?;
        // The folders could have been swapped between the check and the add: the new folder's real path is read again.
        if let Err(why) = inside(&repo.root, &path) {
            let removed = git.ok("worktree", &["remove", "--", &path_s]).is_ok();
            return Err(format!("{why}{}", if removed { " (it was removed)" } else { " (it could not be removed: remove it with `git worktree remove`)" }));
        }
        return Ok(CoderTree { path: path_s, branch, base: repo.sha, dirty_project: repo.dirty, lfs });
    }
    Err(format!("no free name for a worktree after {TRIES} tries"))
}

/// KAgent's commit of what an ended run left in its worktree, on the run's own branch (W5's round commit). The id, or `None` when
/// nothing changed. Refused for a folder KAgent did not make.
pub fn commit_end(tree: &CoderTree) -> Result<Option<String>, String> {
    let tag = tag_of(Path::new(&tree.path)).ok_or("not a worktree KAgent made")?;
    if tree.branch != format!("kagent/coder/{tag}") {
        return Err("the branch is not the one KAgent made for it".into());
    }
    let git = Git::new(&tree.path);
    // `add` runs a clean filter: one the coder configured meanwhile is refused (section 8.2).
    super::worktree::guard(&git)?;
    git.ok("add", &["--all"])?;
    if git.yes("diff", &["--cached", "--quiet"]) {
        return Ok(None);
    }
    let subject = format!("KAgent: coder run {tag}");
    let has_identity = git.ok("config", &["--get", "user.email"]).is_ok_and(|e| !e.is_empty());
    let committer = if has_identity { Git::new(&tree.path) } else { Git::new(&tree.path).with_identity() };
    committer.ok("commit", &["--no-verify", "--no-gpg-sign", "-m", &subject])?;
    Ok(Some(git.ok("rev-parse", &["HEAD"])?))
}

/// Remove the worktree and the branch of a run that left nothing (coders.md section 8.2): the branch is still at its base, W5's cleanup
/// removes the folder (never forced: not with changes or untracked files), then `update-ref -d <branch> <base>` (git deletes it only
/// while it is at the base). `Ok(true)` when both are gone, `Ok(false)` when anything is kept. Refused for a tree KAgent did not make.
pub fn drop_if_empty(project: &str, tree: &CoderTree) -> Result<bool, String> {
    let tag = tag_of(Path::new(&tree.path)).ok_or("not a worktree KAgent made")?;
    let (path, branch) = names(project, &tag)?;
    let same = |a: &Path, b: &Path| std::fs::canonicalize(a).ok().zip(std::fs::canonicalize(b).ok()).is_some_and(|(a, b)| a == b);
    if branch != tree.branch || !same(&path, Path::new(&tree.path)) {
        return Err("the branch or the folder is not the one KAgent made for it".into());
    }
    if !super::gitrun::is_commit_id(&tree.base) {
        return Err("the base is not a commit id".into());
    }
    if super::worktree::tip(project, &branch).as_deref() != Some(tree.base.as_str()) {
        return Ok(false);
    }
    // A non-forced `worktree remove` deletes ignored files (build output, a `.env`): anything listed keeps the worktree.
    let wt = Git::new(&path);
    if super::worktree::guard(&wt).is_err() || !wt.ok("status", &["--porcelain", "--ignored"]).is_ok_and(|s| s.is_empty()) {
        return Ok(false);
    }
    if super::worktree::cleanup_path(project, &path, &branch) != super::worktree::Cleanup::Removed {
        return Ok(false);
    }
    Git::new(project).ok("update-ref", &["-d", &format!("refs/heads/{branch}"), &tree.base])?;
    Ok(true)
}

/// The bytes of the files under `path` (symlinks not followed), or `None` past `max_entries` entries or `max_time`: a worktree with
/// a build in it can hold millions of files, and this is only a hint for the review.
pub fn folder_bytes(path: &Path, max_entries: usize, max_time: std::time::Duration) -> Option<u64> {
    let started = std::time::Instant::now();
    let (mut seen, mut total, mut stack) = (0usize, 0u64, vec![path.to_path_buf()]);
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            seen += 1;
            if seen > max_entries || started.elapsed() > max_time {
                return None;
            }
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else { continue };
            if meta.is_dir() {
                stack.push(entry.path());
            } else if meta.is_file() {
                total += meta.len();
            }
        }
    }
    Some(total)
}

/// One changed file: lines added and removed (none for a binary file).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Changed {
    pub path: String,
    pub added: Option<u32>,
    pub removed: Option<u32>,
}

/// One commit of the run's branch: a short id and its subject (data).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commit {
    pub sha: String,
    pub subject: String,
}

/// The range `POST /api/diff` shows (diff.md section 4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffRange {
    pub project: String,
    pub from: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// The review of an ended run (coders.md section 8.3, api.md `CoderReview`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CoderReview {
    pub tool: String,
    pub profile: String,
    pub project: String,
    pub branch: Option<String>,
    pub worktree: Option<String>,
    pub base: Option<String>,
    pub edited: Vec<String>,
    pub commits: Vec<Commit>,
    pub commit_count: u32,
    pub changed: Vec<Changed>,
    pub changed_count: u32,
    pub status: String,
    pub stat: String,
    pub diff: Option<DiffRange>,
    pub dirty_project: bool,
    /// The lines added and removed over every changed file (not only the listed ones).
    pub lines_added: u64,
    pub lines_removed: u64,
    /// The run left nothing: its worktree and its branch were removed (section 8.2).
    pub removed: bool,
    /// The size of the kept worktree folder, when it was measured.
    pub worktree_bytes: Option<u64>,
    /// KAgent's own sentences about the run's tree.
    pub notes: Vec<String>,
}

/// A name or subject from the run: one line, a line break shown as `\n` (never cut there: `README.md\nx` is not `README.md`),
/// nothing that hides or reorders text, cut.
pub fn data_line(text: &str, max: usize) -> String {
    let mut shown = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' => shown.push_str("\\n"),
            '\r' => shown.push_str("\\r"),
            c if super::worktree::hides(c) => {}
            c => shown.push(c),
        }
    }
    crate::agent::children::cut(shown.trim(), max).to_string()
}

/// Text of several lines from git (status, stat): what hides or reorders text removed, the newlines kept, cut.
fn data_block(text: &str) -> String {
    let kept: String = text.chars().filter(|c| *c == '\n' || !super::worktree::hides(*c)).collect();
    let kept = kept.trim_end();
    if kept.chars().count() > MAX_TEXT { format!("{}\n(cut)", crate::agent::children::cut(kept, MAX_TEXT)) } else { kept.to_string() }
}

/// `diff --numstat --no-renames -z` output: `added\tremoved\tpath\0` per file, `-` for a binary file.
pub fn parse_numstat(out: &str) -> Vec<Changed> {
    out.split('\0')
        .filter(|r| !r.is_empty())
        .filter_map(|r| {
            let mut parts = r.trim_start_matches('\n').splitn(3, '\t');
            let (a, d, p) = (parts.next()?, parts.next()?, parts.next()?);
            Some(Changed { path: data_line(p, 300), added: a.parse().ok(), removed: d.parse().ok() })
        })
        .filter(|c| !c.path.is_empty())
        .collect()
}

/// What git says of a run: with a worktree the branch against its base, else the folder's working tree against HEAD. A folder that
/// is no repository gives an empty review with no diff range.
pub fn review(folder: &str, project: &str, tree: Option<&CoderTree>) -> CoderReview {
    let mut r = CoderReview { project: project.to_string(), ..Default::default() };
    match tree {
        Some(t) => {
            let main = Git::new(project);
            let branch_ref = format!("refs/heads/{}", t.branch);
            let (commits, count) = super::worktree::commits(project, &t.base, &t.branch);
            r.commits = commits.into_iter().take(MAX_COMMITS).map(|(sha, s)| Commit { sha: sha.chars().take(12).collect(), subject: data_line(&s, 120) }).collect();
            r.commit_count = count;
            let numstat = main.ok("diff", &["--numstat", "--no-renames", "-z", &t.base, &branch_ref]).unwrap_or_default();
            fill_changed(&mut r, &numstat);
            r.stat = data_block(&main.ok("diff", &["--stat", "--no-color", &t.base, &branch_ref]).unwrap_or_default());
            // `status` in the worktree can run a filter planted there after it was made: the guard first, in that folder.
            match super::worktree::guard(&Git::new(&t.path)) {
                Ok(_) => r.status = data_block(&Git::new(&t.path).ok("status", &["--short"]).unwrap_or_default()),
                Err(why) => r.notes.push(format!("the worktree's state was not read: {why}")),
            }
            r.branch = Some(t.branch.clone());
            r.worktree = Some(t.path.clone());
            r.base = Some(t.base.clone());
            r.dirty_project = t.dirty_project;
            r.diff = Some(DiffRange { project: project.to_string(), from: t.base.clone(), to: Some(t.branch.clone()) });
        }
        None => {
            let git = Git::new(folder);
            if !git.yes("rev-parse", &["--is-inside-work-tree"]) || !git.yes("rev-parse", &["--verify", "--quiet", "HEAD^{commit}"]) {
                return r;
            }
            // `diff` and `status` of a working tree run a clean filter: with a filter program (not LFS's) nothing is read.
            if super::worktree::guard(&git).is_err() {
                r.notes.push("the changes in the folder were not read: the repository configures a filter program that git would run".into());
                return r;
            }
            let numstat = git.ok("diff", &["--numstat", "--no-renames", "-z", "HEAD"]).unwrap_or_default();
            fill_changed(&mut r, &numstat);
            r.stat = data_block(&git.ok("diff", &["--stat", "--no-color", "HEAD"]).unwrap_or_default());
            r.status = data_block(&git.ok("status", &["--short"]).unwrap_or_default());
            r.diff = Some(DiffRange { project: folder.to_string(), from: "HEAD".into(), to: None });
        }
    }
    r
}

fn fill_changed(r: &mut CoderReview, numstat: &str) {
    let all = parse_numstat(numstat);
    r.changed_count = all.len() as u32;
    r.lines_added = all.iter().map(|c| u64::from(c.added.unwrap_or(0))).sum();
    r.lines_removed = all.iter().map(|c| u64::from(c.removed.unwrap_or(0))).sum();
    r.changed = all.into_iter().take(MAX_CHANGED).collect();
}

/// One coder worktree of a project, for `coder_sessions {action: worktrees}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub path: String,
    pub branch: String,
    pub clean: bool,
    /// The folder's last change (RFC 3339), when it can be read.
    pub last_activity: Option<String>,
    /// Why its state was not read (the guard refused a git call there).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// The coder worktrees of `project` from `worktree list --porcelain` only (no git call in any of them): folder and branch line.
fn entries(project: &str) -> Result<Vec<(PathBuf, String)>, String> {
    let out = Git::new(project).ok("worktree", &["list", "--porcelain"])?;
    let home = Path::new(project).join(".kagent").join("worktrees");
    let home = std::fs::canonicalize(&home).unwrap_or(home);
    let mut rows = Vec::new();
    for block in out.split("\n\n") {
        let Some(path) = block.lines().find_map(|l| l.strip_prefix("worktree ")) else { continue };
        let path = PathBuf::from(path);
        let at_home = path.parent().is_some_and(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()) == home);
        if tag_of(&path).is_some() && at_home {
            let branch = block.lines().find_map(|l| l.strip_prefix("branch refs/heads/")).map(|b| data_line(b, 120)).unwrap_or_else(|| "(detached)".into());
            rows.push((path, branch));
        }
    }
    Ok(rows)
}

/// The coder worktrees of `project` (only folders under `.kagent/worktrees/coder-<tag>`), at most 50.
pub fn list(project: &str) -> Result<Vec<Listed>, String> {
    let mut rows = Vec::new();
    for (path, branch) in entries(project)?.into_iter().take(MAX_LISTED) {
        let wt = Git::new(&path);
        // `status` can run a filter planted in that worktree: the guard first, in that folder.
        let (clean, note) = match super::worktree::guard(&wt) {
            Ok(_) => (wt.ok("status", &["--porcelain"]).is_ok_and(|s| s.is_empty()), None),
            Err(why) => (false, Some(format!("not read: {why}"))),
        };
        let last_activity = std::fs::metadata(&path).and_then(|m| m.modified()).ok().map(|t| chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339());
        rows.push(Listed { path: path.to_string_lossy().to_string(), branch, clean, last_activity, note });
    }
    Ok(rows)
}

#[cfg(test)]
#[path = "coder_tree_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "coder_tree_guard_tests.rs"]
mod guard_tests;
#[cfg(test)]
#[path = "coder_tree_layout_tests.rs"]
mod layout_tests;
