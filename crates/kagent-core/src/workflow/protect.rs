//! Protected paths of a run (workflows.md section 31, security work): the owner's patterns on the implementer step and on the run. No
//! worker may change what they cover. The engine's side is `protect_run.rs`, the snapshot `protect_walk.rs`, the tool level
//! `agent::children::write_guard`. There is a way to add a protection and none to take one away.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::definition::{Definition, Role, Step};
use super::writeset;

/// Patterns on a definition's step, and in one request of the owner.
pub const MAX_STEP: usize = 50;
/// Patterns on a run.
pub const MAX_RUN: usize = 100;

/// One protected pattern of a run and where it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Protected {
    pub pattern: String,
    pub by: By,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    Definition,
    Owner,
}

/// The patterns alone.
pub fn patterns(protected: &[Protected]) -> Vec<String> {
    protected.iter().map(|p| p.pattern.clone()).collect()
}

/// A pattern as it is kept and compared: `docs/` is `docs`.
fn plain(pattern: &str) -> &str {
    pattern.trim().trim_end_matches('/')
}

/// `more` added to `to`; one that is there already is not added twice.
pub fn add(to: &mut Vec<Protected>, more: &[String], by: By, at: DateTime<Utc>) {
    for p in more {
        if !to.iter().any(|o| plain(&o.pattern) == plain(p)) {
            to.push(Protected { pattern: plain(p).to_string(), by, at });
        }
    }
}

/// The protections of a run that starts: those a re-run carries, and the definition's.
pub fn at_start(def: &Definition, carried: Vec<Protected>, now: DateTime<Utc>) -> Vec<Protected> {
    let mut out = carried;
    if let Some(step) = def.step(Role::Implementer) {
        add(&mut out, &step.protect, By::Definition, now);
    }
    out
}

/// What is wrong with a list of patterns, naming the entry (`protect[1]: ...`), or `None`.
pub fn list_problem(list: &[String]) -> Option<String> {
    if list.len() > MAX_STEP {
        return Some(format!("protect: 1 to {MAX_STEP} patterns, not {}", list.len()));
    }
    let problem = |p: &str| p.chars().any(char::is_control).then(|| "no control characters".to_string()).or_else(|| writeset::pattern_problem(p));
    list.iter().enumerate().find_map(|(i, p)| problem(p).map(|why| format!("protect[{i}]: {why}")))
}

/// What is wrong with the `protect` of a step, or `None`.
pub fn step_problem(step: &Step) -> Option<String> {
    if step.protect.is_empty() {
        return None;
    }
    if step.role != Role::Implementer {
        return Some("protect: only the implementer step has `protect`".into());
    }
    list_problem(&step.protect)
}

/// Reads a run's protected patterns when they are needed (the engine's copy, so an added one counts at once). `None`: the run or the
/// engine is gone, and the reader refuses.
pub type Source = Arc<dyn Fn() -> Option<Vec<String>> + Send + Sync>;

/// The line of an answer that says the worker is blocked (`Blocked: ...`, a list or bold mark before it allowed): data, one clean line.
pub fn blocked_line(answer: &str) -> Option<String> {
    let line = answer.lines().map(|l| l.trim_start_matches([' ', '\t', '*', '-', '`', '>'])).find(|l| l.starts_with("Blocked:"))?;
    Some(super::worktree::clean_line(line, 200))
}

/// The sentence of a file tool that refuses `path` (section 31.2).
pub fn tool_refusal(path: &str) -> String {
    format!("{path} is protected by the owner for this run and no worker may change it. Do not try another way. If the task cannot be done without it, stop and end your answer with a line `Blocked: {path} is protected` and say what you would have changed.")
}

/// Every name the kernel looks at to reach `path` (absolute), symlinks followed one at a time, the last one where a write would land.
/// `None`: it cannot be resolved (more than 40 links, a folder that cannot be read).
fn trail(path: &Path) -> Option<Vec<PathBuf>> {
    let parts = |p: &Path| p.components().rev().map(|c| c.as_os_str().to_os_string()).collect::<Vec<OsString>>();
    let mut todo = parts(path);
    let (mut out, mut seen, mut hops) = (PathBuf::new(), Vec::new(), 0);
    while let Some(part) = todo.pop() {
        match Path::new(&part).components().next() {
            Some(Component::ParentDir) => {
                out.pop();
                continue;
            }
            Some(Component::CurDir) | None => continue,
            _ => {}
        }
        let next = out.join(&part);
        match std::fs::symlink_metadata(&next) {
            Ok(m) if m.file_type().is_symlink() => {
                hops += 1;
                if hops > 40 {
                    return None;
                }
                let target = std::fs::read_link(&next).ok()?;
                seen.push(next);
                if target.is_absolute() {
                    out = PathBuf::new();
                }
                todo.extend(parts(&target));
                continue;
            }
            Ok(_) => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => {}
            Err(_) => return None,
        }
        out = next;
    }
    seen.push(out);
    Some(seen)
}

/// `path` without `.` and `..`, the disk not asked.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// The protected path a tool's `typed` path is, passes through or leads to, or `None`: nothing protected is touched. A path that cannot
/// be resolved is protected (section 31.2).
pub fn covers(root: &Path, patterns: &[String], typed: &str, home: &Path) -> Option<String> {
    if patterns.is_empty() {
        return None;
    }
    let unread = || Some(typed.trim().to_string());
    let Some(real_root) = trail(&lexical(root)).and_then(|t| t.last().cloned()) else { return unread() };
    let bases = [lexical(root), real_root.clone()];
    let rel = |p: &Path| bases.iter().find_map(|b| p.strip_prefix(b).ok()).map(|r| r.to_string_lossy().to_string()).filter(|r| !r.is_empty());
    // A protected path that itself leads through symlinks: where it leads to is protected too.
    let mut all = patterns.to_vec();
    for p in patterns {
        let parts = writeset::components(p);
        let plain = parts.iter().take_while(|c| !writeset::has_glob(c)).count();
        let Some(end) = trail(&real_root.join(parts[..plain].join("/"))).and_then(|t| t.last().cloned()) else { continue };
        if let Some(there) = rel(&end) {
            all.push([vec![there.as_str()], parts[plain..].to_vec()].concat().join("/"));
        }
    }
    for t in [typed, typed.trim()] {
        let given = match t.strip_prefix("~/") {
            Some(rest) => home.join(rest),
            None if t == "~" => home.to_path_buf(),
            None => root.join(t),
        };
        // `..` taken out before the links are followed, as the tools do it, and after, as the kernel does it.
        for path in [lexical(&given), given] {
            let Some(names) = trail(&path) else { return unread() };
            let hit = std::iter::once(&path).chain(&names).filter_map(|p| rel(p)).find(|r| writeset::matches_any(&all, r));
            if hit.is_some() {
                return hit;
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    /// A folder with a protected script, a folder beside it, and links between them.
    fn folder() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap().join("p");
        for d in ["scripts", "src", "real"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        std::fs::write(root.join("scripts/gate.sh"), "gate").unwrap();
        std::fs::write(root.join("src/a.rs"), "a").unwrap();
        (dir, root)
    }

    #[test]
    fn a_path_is_protected_by_its_name_its_links_and_its_target() {
        let (dir, root) = folder();
        let home = dir.path().join("home");
        let list = ["scripts/gate.sh".to_string(), "keep/**".into(), "via/x.txt".into()];
        symlink("../scripts/gate.sh", root.join("src/into")).unwrap();
        symlink(root.join("scripts"), root.join("src/dir")).unwrap();
        std::fs::create_dir(root.join("keep")).unwrap();
        symlink("../src/a.rs", root.join("keep/out")).unwrap();
        symlink("nowhere", root.join("keep/dangling")).unwrap();
        symlink("real", root.join("via")).unwrap();
        let hit = |p: &str| covers(&root, &list, p, &home);
        for p in ["scripts/gate.sh", "./scripts//gate.sh", "src/../scripts/gate.sh", "src/dir/../scripts/gate.sh", " scripts/gate.sh ", "src/into", "src/dir/gate.sh", "keep/new", "keep/out", "keep/dangling", "via/x.txt", "real/x.txt"] {
            assert!(hit(p).is_some(), "{p}");
        }
        assert!(hit(&root.join("scripts/gate.sh").to_string_lossy()).is_some(), "absolute");
        for p in ["src/a.rs", "scripts/other.sh", "scripts/Gate.sh", "real/y.txt", "keeper", "/etc/hosts", "~/scripts/gate.sh"] {
            assert_eq!(hit(p), None, "{p}");
        }
        assert_eq!(covers(&root, &["~x".to_string()], "src/a.rs", &home), None);
        assert_eq!(covers(&root, &[], "scripts/gate.sh", &home), None, "nothing is protected without a pattern");
    }

    #[test]
    fn a_path_that_cannot_be_resolved_is_protected() {
        let (dir, root) = folder();
        symlink("b", root.join("a")).unwrap();
        symlink("a", root.join("b")).unwrap();
        let list = ["scripts/gate.sh".to_string()];
        assert_eq!(covers(&root, &list, "a", dir.path()).as_deref(), Some("a"));
        assert!(tool_refusal("x").contains("`Blocked: x is protected`"));
    }

    #[test]
    fn a_blocked_line_is_one_clean_line_of_the_answer() {
        assert_eq!(blocked_line("Result: nothing\n  **Blocked: x is\u{202E} protected\nmore").as_deref(), Some("Blocked: x is protected"));
        assert_eq!(blocked_line("I was not Blocked: at all\nblocked"), None);
        assert!(blocked_line(&format!("Blocked: {}", "x".repeat(900))).unwrap().chars().count() <= 203);
    }

    #[test]
    fn a_pattern_is_added_once_and_keeps_where_it_came_from() {
        let mut list = Vec::new();
        add(&mut list, &["docs/".into(), ".env".into()], By::Definition, Utc::now());
        add(&mut list, &["docs".into(), "src".into()], By::Owner, Utc::now());
        assert_eq!(list.iter().map(|p| (p.pattern.as_str(), p.by)).collect::<Vec<_>>(), [("docs", By::Definition), (".env", By::Definition), ("src", By::Owner)]);
    }

    #[test]
    fn a_bad_pattern_is_named_and_an_unknown_field_is_refused() {
        for bad in ["/etc/x", "~/x", "../x", "a//b", "[ab]", ".git/hooks", ".kagent", "", "a**", "a\nb"] {
            let why = list_problem(&["ok".into(), bad.to_string()]).unwrap_or_default();
            assert!(why.starts_with("protect[1]: "), "{bad}: {why}");
        }
        assert!(list_problem(&vec!["a".to_string(); MAX_STEP + 1]).unwrap().contains("1 to 50"));
        assert_eq!(list_problem(&["scripts/gate.sh".into(), "tests/fixtures/**".into(), ".env".into()]), None);
        assert!(serde_json::from_str::<Protected>(r#"{"pattern":"a","by":"owner","at":"2030-01-01T00:00:00Z","off":true}"#).is_err());
    }
}
