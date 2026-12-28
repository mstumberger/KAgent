//! The write-set of a task enforced by the engine (workflows.md section 25.6, OH-3): the plan check (required, commit, overlap of
//! tasks that can run at the same time), the guard of a worker's calls, and the diff check before a round is accepted, because a
//! shell command can write too.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Weak};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::definition::{Definition, Role};
use super::engine::Engine;
use super::gitrun::Git;
use super::model::{PlanDoc, Run, Task, TaskState};
use super::writeset::{self, Action, WriteRefusal, MAX_REFUSALS};
use crate::agent::children::write_guard::{Refused, WriteGuard};

/// At most this many paths of a shared folder are kept in a baseline.
pub const MAX_BASELINE: usize = 2000;

/// The shared folder when a task's first round started: HEAD and a SHA-256 of each file `git status` listed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Baseline {
    #[serde(default)]
    pub head: Option<String>,
    #[serde(default)]
    pub entries: BTreeMap<String, String>,
}

/// The plan's write-sets against the definition: kept only when it asks for them; then every task has one, `commit` only when the
/// definition allows it, and two tasks that can run at the same time do not overlap. `Err` lists the problems, one per line.
pub fn plan_problems(def: &Definition, plan: &mut PlanDoc) -> Result<(), String> {
    if !def.write_sets() {
        for t in &mut plan.tasks {
            t.may_change = None;
            t.actions = None;
        }
        return Ok(());
    }
    let mut problems: Vec<String> = Vec::new();
    for (i, t) in plan.tasks.iter().enumerate() {
        if t.may_change.is_none() {
            problems.push(format!("tasks[{i}].may_change: every task needs the paths it may change (this workflow asks for a write-set)"));
        }
        if t.actions.as_ref().is_some_and(|a| a.contains(&Action::Commit)) && !def.workers_commit() {
            problems.push(format!("tasks[{i}].actions: the workflow does not let workers commit: leave `commit` out"));
        }
    }
    if def.parallel() > 1 {
        let ancestors = ancestors(&plan.tasks);
        for (i, a) in plan.tasks.iter().enumerate() {
            for b in &plan.tasks[i + 1..] {
                if ancestors[&a.id].contains(b.id.as_str()) || ancestors[&b.id].contains(a.id.as_str()) {
                    continue;
                }
                let pairs = a.may_change.iter().flatten().flat_map(|x| b.may_change.iter().flatten().map(move |y| (x, y)));
                if let Some((x, y)) = pairs.into_iter().find(|(x, y)| writeset::overlap(x, y)) {
                    problems.push(format!("{} `{x}` and {} `{y}` overlap and can run at the same time: make one depend on the other or split the files", a.id, b.id));
                }
            }
        }
    }
    if problems.is_empty() {
        return Ok(());
    }
    problems.truncate(8);
    Err(problems.join("\n"))
}

/// Every task each task depends on, directly or through others.
fn ancestors(tasks: &[Task]) -> HashMap<String, BTreeSet<&str>> {
    let by_id: HashMap<&str, &Task> = tasks.iter().map(|t| (t.id.as_str(), t)).collect();
    tasks
        .iter()
        .map(|t| {
            let mut seen: BTreeSet<&str> = BTreeSet::new();
            let mut stack: Vec<&str> = t.depends_on.iter().map(String::as_str).collect();
            while let Some(d) = stack.pop() {
                if seen.insert(d) {
                    stack.extend(by_id.get(d).into_iter().flat_map(|x| x.depends_on.iter().map(String::as_str)));
                }
            }
            (t.id.clone(), seen)
        })
        .collect()
}

fn in_git(dir: &Path) -> bool {
    Git::new(dir).run("rev-parse", &["--is-inside-work-tree"]).is_ok_and(|o| o.success && o.stdout.trim() == "true")
}

fn head(dir: &Path) -> Option<String> {
    Git::new(dir).ok("rev-parse", &["--verify", "HEAD^{commit}"]).ok()
}

/// The paths `git status` lists (untracked files one by one, both sides of a rename), `.kagent` left out. `status` can run a filter of
/// the repository: the guard first, in that folder; a refusal is the error (coders.md section 8.2).
fn status_paths(dir: &Path) -> Result<Vec<String>, String> {
    let git = Git::new(dir);
    super::worktree::guard(&git)?;
    let Ok(out) = git.run("status", &["--porcelain=v1", "-z", "--untracked-files=all"]) else { return Ok(Vec::new()) };
    let mut paths = Vec::new();
    let mut fields = out.stdout.split('\0').filter(|f| !f.is_empty());
    while let Some(f) = fields.next() {
        if f.len() < 4 {
            continue;
        }
        let (code, path) = (&f[..2], &f[3..]);
        paths.push(path.to_string());
        if code.contains('R') || code.contains('C') {
            if let Some(old) = fields.next() {
                paths.push(old.to_string());
            }
        }
    }
    paths.retain(|p| !p.starts_with(".kagent/"));
    Ok(paths)
}

fn names(dir: &Path, from: &str, to: &str) -> Vec<String> {
    Git::new(dir).run("diff", &["--name-only", "-z", from, to]).map(|o| o.stdout.split('\0').filter(|p| !p.is_empty()).map(str::to_string).collect()).unwrap_or_default()
}

fn digest(path: &Path) -> String {
    match std::fs::read(path) {
        Ok(bytes) => format!("{:x}", Sha256::digest(&bytes)),
        Err(_) if path.is_dir() => "folder".into(),
        Err(_) => "absent".into(),
    }
}

/// The shared folder now (nothing listed when the guard refuses: the diff check says so later).
pub fn snapshot(dir: &Path) -> Baseline {
    let entries = status_paths(dir).unwrap_or_default().into_iter().take(MAX_BASELINE).map(|p| (digest(&dir.join(&p)), p)).map(|(d, p)| (p, d)).collect();
    Baseline { head: head(dir), entries }
}

/// The paths of a shared folder that differ from `base`: an entry that changed, came or went, and what the commits since it touched.
pub fn changed_since(dir: &Path, base: &Baseline) -> Result<Vec<String>, String> {
    status_paths(dir)?;
    let now = snapshot(dir);
    let mut out: BTreeSet<String> = BTreeSet::new();
    for p in base.entries.keys().chain(now.entries.keys()) {
        let before = base.entries.get(p).cloned().unwrap_or_else(|| "clean".into());
        let after = now.entries.get(p).cloned().unwrap_or_else(|| if base.entries.contains_key(p) { digest(&dir.join(p)) } else { "clean".into() });
        // A path that was dirty and is clean now: changed when its content differs from what was recorded.
        if before != after {
            out.insert(p.clone());
        }
    }
    if let (Some(a), Some(b)) = (&base.head, &now.head) {
        if a != b {
            out.extend(names(dir, a, b));
        }
    }
    Ok(out.into_iter().filter(|p| !p.starts_with(".kagent/")).collect())
}

/// What a round left outside its write-set.
#[derive(Debug, Default)]
pub struct Outside {
    pub paths: Vec<String>,
    /// HEAD moved during the round and the task may not commit: (from, to).
    pub committed: Option<(String, String)>,
    /// The folder was not read: the guard refused `status` there ("not read: <why>").
    pub not_read: Option<String>,
}

impl Outside {
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty() && self.committed.is_none() && self.not_read.is_none()
    }
}

/// The paths a round changed that its write-set does not cover (any change without `edit`).
pub fn outside_paths(changed: &[String], patterns: &[String], actions: &[Action], others: &[String]) -> Vec<String> {
    changed
        .iter()
        .filter(|p| !writeset::matches_any(others, p))
        .filter(|p| !actions.contains(&Action::Edit) || writeset::reserved(p) || !writeset::matches_any(patterns, p))
        .cloned()
        .collect()
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(f).await.ok()
}

impl Engine {
    /// The folder a task works in: its worktree, else the project.
    pub(super) fn task_folder(run: &Run, task: &Task) -> String {
        task.worktree.as_ref().map_or_else(|| run.project.clone(), |w| w.path.clone())
    }

    /// Limit an implementer's writes: never a protected path of the run (section 31), and only its task's write-set when it has one.
    pub(super) fn guard_worker(self: &Arc<Self>, run_id: &str, task_id: &str, role: Role, session: &str) {
        if role != Role::Implementer {
            return;
        }
        let Some(run) = self.get(run_id) else { return };
        let Some(task) = run.task(task_id) else { return };
        let (patterns, actions) = task.write_set().map_or((None, Vec::new()), |(p, a)| (Some(p.to_vec()), a));
        let me: Weak<Engine> = Arc::downgrade(self);
        let (r, t) = (run_id.to_string(), task_id.to_string());
        let report: crate::agent::children::write_guard::Report = Arc::new(move |no: &Refused| {
            if let Some(engine) = me.upgrade() {
                engine.record_refusal(&r, &t, no.how, &no.tool, &no.path, &no.why);
            }
        });
        let guard = WriteGuard { root: Self::task_folder(&run, task).into(), patterns, actions, protected: self.protected_of(run_id), home: crate::tools::xdg::home(), report: Some(report) };
        self.agent.set_write_guard(session, Some(guard));
    }

    /// Record a refused write on the task: at most `MAX_REFUSALS`, and as many of each kind about a protected path, so that no other
    /// refusals crowd those out (a second violation is known by the first one's record).
    pub(super) fn record_refusal(&self, run: &str, task: &str, how: &str, tool: &str, path: &str, why: &str) {
        let at = self.now();
        let _ = self.modify(run, |r| {
            if let Some(t) = r.task_mut(task) {
                let kind = |h: &str| if h.starts_with("protect") { h.to_string() } else { String::new() };
                if t.write_refusals.iter().filter(|w| kind(&w.how) == kind(how)).count() < MAX_REFUSALS {
                    let round = t.round;
                    t.write_refusals.push(WriteRefusal { at, round, how: how.into(), tool: tool.into(), path: path.into(), why: crate::agent::children::cut(why, 300).to_string() });
                }
            }
        });
    }

    /// At the start of an implementer round of a task with a write-set: HEAD of its folder, and for a shared folder the baseline once.
    pub(super) async fn round_start(&self, run: &Run, task: &Task) -> Option<String> {
        task.write_set()?;
        let dir = std::path::PathBuf::from(Self::task_folder(run, task));
        let shared = task.worktree.is_none() && task.baseline.is_none();
        let (git, head, base) = blocking(move || {
            let git = in_git(&dir);
            let base = (git && shared).then(|| snapshot(&dir));
            (git, if git { head(&dir) } else { None }, base)
        })
        .await?;
        if let Some(b) = base {
            let _ = self.modify(&run.id, |r| {
                if let Some(t) = r.task_mut(&task.id) {
                    t.baseline = Some(b);
                }
            });
        }
        if git { head } else { None }
    }

    /// What the round left outside the write-set (workflows.md section 25.6); empty without a write-set or without git.
    pub(super) async fn outside(&self, run: &Run, task_id: &str, head_at_start: Option<&str>) -> Outside {
        let Some(run) = self.get(&run.id) else { return Outside::default() };
        let Some(task) = run.task(task_id).cloned() else { return Outside::default() };
        let Some((patterns, actions)) = task.write_set().map(|(p, a)| (p.to_vec(), a)) else { return Outside::default() };
        // Paths of another task of the run that has started are that task's (a shared folder).
        let others: Vec<String> = if task.worktree.is_some() {
            Vec::new()
        } else {
            run.tasks.iter().filter(|o| o.id != task.id && !matches!(o.state, TaskState::Waiting | TaskState::Blocked)).flat_map(|o| o.may_change.clone().unwrap_or_default()).collect()
        };
        let dir = std::path::PathBuf::from(Self::task_folder(&run, &task));
        let (tree, baseline, start) = (task.worktree.clone(), task.baseline.clone(), head_at_start.map(str::to_string));
        let found = blocking(move || {
            if !in_git(&dir) {
                return (Ok(Vec::new()), None);
            }
            let now = head(&dir);
            let changed: Result<Vec<String>, String> = match (&tree, &baseline) {
                (Some(w), _) => status_paths(&dir).map(|mut c| {
                    if let Some(h) = &now {
                        c.extend(names(&dir, &w.base_sha, h));
                    }
                    c.sort();
                    c.dedup();
                    c
                }),
                (None, Some(b)) => changed_since(&dir, b),
                (None, None) => Ok(Vec::new()),
            };
            let moved = match (start, now) {
                (Some(a), Some(b)) if a != b => Some((a, b)),
                _ => None,
            };
            (changed, moved)
        })
        .await
        .unwrap_or_else(|| (Ok(Vec::new()), None));
        let (changed, not_read) = match found.0 {
            Ok(c) => (c, None),
            Err(why) => (Vec::new(), Some(format!("not read: {why}"))),
        };
        let paths = outside_paths(&changed, &patterns, &actions, &others);
        let committed = found.1.filter(|_| !actions.contains(&Action::Commit));
        Outside { paths, committed, not_read }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outside_paths_follow_the_set_the_actions_and_the_other_tasks() {
        let set = vec!["src/auth".to_string()];
        let changed = vec!["src/auth/a.rs".to_string(), "README.md".to_string(), "docs/x.md".to_string()];
        assert_eq!(outside_paths(&changed, &set, &writeset::default_actions(), &[]), ["README.md", "docs/x.md"]);
        assert_eq!(outside_paths(&changed, &set, &writeset::default_actions(), &["docs/**".to_string()]), ["README.md"], "another task's path is its own");
        assert_eq!(outside_paths(&changed, &set, &[Action::Test], &[]).len(), 3, "without edit every change is outside");
    }

    #[test]
    fn the_diff_check_never_runs_a_filter_of_the_repository() {
        // coders.md section 8.2: `status` in a task's folder stands behind the guard; a refusal is said, nothing runs.
        let (d, project) = crate::workflow::worktree_tests::repo();
        let raw = crate::workflow::worktree_tests::raw;
        let p = Path::new(&project);
        std::fs::write(p.join(".gitattributes"), "*.txt filter=evil\n").unwrap();
        std::fs::write(p.join("a.txt"), "x\n").unwrap();
        raw(&project, &["add", "."]);
        raw(&project, &["commit", "-q", "-m", "attributes"]);
        let mark = d.path().join("ran");
        raw(&project, &["config", "filter.evil.clean", &format!("touch '{}'; cat", mark.display())]);
        std::thread::sleep(std::time::Duration::from_millis(1100));
        std::fs::write(p.join("a.txt"), "y\n").unwrap();
        let _ = snapshot(p);
        let _ = changed_since(p, &Baseline::default());
        assert!(!mark.exists(), "the planted filter never ran");
        assert!(status_paths(p).unwrap_err().contains("filter.evil.clean"));
    }
}
