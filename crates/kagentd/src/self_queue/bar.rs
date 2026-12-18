//! The bar of a self build (factory.md section 10.7, security work), asked by `Desk::go` for every ticket of kind `self`: one at a time,
//! the day's cap, worktrees only, never the checkout the running daemon was built from; the branch `self/<key>-<slug>`; and the owner's
//! snapshot the check after the build compares with (`after.rs`).

use std::path::{Path, PathBuf};

use crate::tickets::desk::{DeskError, SelfBar};
use crate::tickets::{By, Kind, Ticket, Update};

use super::store::Guard;
use super::SelfQueue;

/// Where the running daemon came from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Built {
    /// The git checkouts: of the executable's folder, and of the unit's `ExecStart=` and `WorkingDirectory=`.
    pub checkouts: Vec<PathBuf>,
    pub exe: Option<PathBuf>,
}

/// The first folder from `start` upwards that holds `.git` (a folder, or a file of a linked worktree).
pub fn checkout_of(start: &Path) -> Option<PathBuf> {
    let start = std::fs::canonicalize(start).unwrap_or_else(|_| start.to_path_buf());
    start.ancestors().find(|d| d.join(".git").exists()).map(Path::to_path_buf)
}

/// The paths a unit names: the program of `ExecStart=` and the `WorkingDirectory=`.
pub fn unit_paths(unit: &str) -> Vec<PathBuf> {
    unit.lines()
        .filter_map(|l| {
            let l = l.trim();
            l.strip_prefix("ExecStart=").map(|v| v.trim_start_matches(['-', '@', '+', '!', ':']).split_whitespace().next().unwrap_or_default().to_string()).or_else(|| l.strip_prefix("WorkingDirectory=").map(|v| v.trim_start_matches('-').trim().to_string()))
        })
        .filter(|p| p.starts_with('/'))
        .map(PathBuf::from)
        .collect()
}

/// The daemon's origin from its executable and its unit's text (factory.md 10.7).
pub fn built_from(exe: Option<PathBuf>, unit: Option<&str>) -> Built {
    let mut checkouts: Vec<PathBuf> = Vec::new();
    let mut add = |p: &Path| {
        let from = if p.is_dir() { p.to_path_buf() } else { p.parent().map(Path::to_path_buf).unwrap_or_default() };
        if let Some(c) = checkout_of(&from) {
            if !checkouts.contains(&c) {
                checkouts.push(c);
            }
        }
    };
    if let Some(e) = &exe {
        add(e);
    }
    for p in unit.map(unit_paths).unwrap_or_default() {
        add(&p);
    }
    Built { checkouts, exe: exe.map(|e| std::fs::canonicalize(&e).unwrap_or(e)) }
}

/// The running daemon's origin: `std::env::current_exe()` and the installed unit.
pub fn this_daemon() -> Built {
    let unit = std::fs::read_to_string(crate::startup::unit_path()).ok();
    built_from(std::env::current_exe().ok(), unit.as_deref())
}

/// The slug of a title: lower case ASCII letters and digits, words joined by `-`, at most 40 characters; `work` when nothing is left.
pub fn slug(title: &str) -> String {
    let mut out = String::new();
    for word in title.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()) {
        let w = word.to_ascii_lowercase();
        let room = 40usize.saturating_sub(out.len() + usize::from(!out.is_empty()));
        if room == 0 {
            break;
        }
        if !out.is_empty() {
            out.push('-');
        }
        out.push_str(&w[..w.len().min(room)]);
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() { "work".into() } else { out }
}

/// A git call of the bar, the one hardened way (kagent_core::gitsafe): read only, no hooks, no pager, no submodule entered, the
/// environment's git variables removed; the folder's git folder checked (a planner may have written the project).
pub(crate) fn git(dir: &str, args: &[&str]) -> Option<String> {
    let (sub, rest) = args.split_first()?;
    let out = kagent_core::gitsafe::command(std::path::Path::new(dir), sub, rest).ok()?.output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

/// The owner's repository now: his branches (not `self/*`, not `kagent/*`), the checkout's HEAD and its status.
pub fn snapshot(project: &str) -> Guard {
    let refs = git(project, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads"]).unwrap_or_default();
    let refs = refs
        .lines()
        .filter_map(|l| l.split_once(' '))
        .filter(|(name, _)| !name.starts_with("refs/heads/self/") && !name.starts_with("refs/heads/kagent/"))
        .map(|(n, s)| (n.to_string(), s.to_string()))
        .collect();
    let branch = git(project, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_default();
    let sha = git(project, &["rev-parse", "HEAD"]).unwrap_or_default();
    // `status` can run a filter of the repository: the guard first; refused, the bar shows nothing of it.
    let status = if kagent_core::workflow::worktree::guard_dir(std::path::Path::new(project)).is_ok() { git(project, &["status", "--porcelain"]).unwrap_or_default() } else { String::new() };
    Guard { project: project.to_string(), refs, head: format!("{branch} {sha}"), status }
}

impl SelfQueue {
    /// The self build going on: (ticket, run).
    pub fn building(&self) -> Option<(String, String)> {
        let engine = self.engine.get()?;
        self.desk_entries().into_iter().find_map(|(key, run)| engine.get(&run).filter(|r| !r.state.is_final()).map(|_| (key, run)))
    }

    /// Every `self` ticket the desk has a build run of.
    fn desk_entries(&self) -> Vec<(String, String)> {
        self.tickets
            .list(&Default::default())
            .tickets
            .into_iter()
            .filter(|t| t.kind == Some(Kind::SelfWork))
            .filter_map(|t| self.desk.entry(&t.key).build_run.map(|r| (t.key, r)))
            .collect()
    }

    fn refuse(&self, key: &str, why: String) -> DeskError {
        if let Err(e) = self.tickets.update(key, Update { note: Some(format!("Not built: {why}")), ..Default::default() }, By::Agent) {
            tracing::warn!(key, "the bar's note was not written: {}", e.message());
        }
        DeskError::Conflict(why)
    }
}

impl SelfBar for SelfQueue {
    fn before(&self, t: &Ticket, workflow: &kagent_core::workflow::Definition) -> Result<String, DeskError> {
        if let Some((key, run)) = self.building() {
            return Err(self.refuse(&t.key, format!("a self build is going on: run {run} builds {key}; one at a time")));
        }
        let cap = self.config().builds_per_day;
        let used = self.files.builds((self.now)().date_naive());
        if used >= cap {
            return Err(self.refuse(&t.key, format!("{used} self builds today, the most selfQueue.buildsPerDay allows: build it tomorrow, or raise the cap.")));
        }
        if !workflow.isolated() {
            let why = format!("a self build runs only in a worktree: workflow {} works in the project's folder", workflow.name);
            let _ = self.refuse(&t.key, why.clone());
            return Err(DeskError::Invalid(why));
        }
        let project = t.project.clone().ok_or_else(|| DeskError::Invalid("the ticket has no project".into()))?;
        let root = std::fs::canonicalize(&project).unwrap_or_else(|_| PathBuf::from(&project)).join(".kagent").join("worktrees");
        let built = (self.origin)();
        // The worktrees' folder is never, and never holds, a checkout the running daemon was built from (a daemon run from an older
        // worktree of the project, for one).
        if let Some(c) = built.checkouts.iter().find(|c| c.starts_with(&root)) {
            return Err(self.refuse(&t.key, format!("the build's folder {} holds {}, the checkout the running daemon was built from", root.display(), c.display())));
        }
        if built.exe.as_ref().is_some_and(|e| e.starts_with(&root)) {
            return Err(self.refuse(&t.key, format!("the running daemon's program is inside the build's folder {}", root.display())));
        }
        if let Err(e) = self.files.save_guard(&t.key, &snapshot(&project)) {
            return Err(DeskError::Failed(format!("the owner's snapshot could not be kept: {e}")));
        }
        Ok(format!("self/{}-{}", t.key, slug(&t.title)))
    }

    fn started(&self, key: &str, run: &kagent_core::workflow::Run) {
        if let Err(e) = self.files.add_build((self.now)().date_naive()) {
            tracing::warn!(key, run = %run.id, "the day's count of self builds was not written: {e}");
        }
    }
}
