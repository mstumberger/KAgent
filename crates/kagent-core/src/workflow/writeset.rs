//! A task's write-set and action list (workflows.md section 25.6, OH-3): the patterns of `may_change`, how a path is matched (after `..`
//! and symlinks are resolved), whether two patterns can match one path, and the closed list of actions. Pure functions: the file tools
//! (`agent::children::write_guard`), the plan check and the diff check (`writeset_check`) use them.

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const MAX_PATTERNS: usize = 30;
pub const MAX_PATTERN: usize = 200;
/// Folders no write-set covers: the repository's own and the engine's.
pub const RESERVED: [&str; 2] = [".git", ".kagent"];

/// What a worker of a task may do beyond reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Edit,
    Test,
    Commit,
}

impl Action {
    pub fn word(self) -> &'static str {
        match self {
            Self::Edit => "edit",
            Self::Test => "test",
            Self::Commit => "commit",
        }
    }
}

/// A refused write of a worker, recorded on its task (at most `MAX_REFUSALS`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteRefusal {
    pub at: chrono::DateTime<chrono::Utc>,
    /// `tool` (a file tool or the shell refused the call) or `diff` (the round's changes, before it was accepted); for a protected path
    /// (section 31) `protect` and `protect_diff`.
    pub how: String,
    /// The task's round it was refused in; 0 in a run of before it was recorded.
    #[serde(default)]
    pub round: u32,
    #[serde(default)]
    pub tool: String,
    #[serde(default)]
    pub path: String,
    pub why: String,
}

pub const MAX_REFUSALS: usize = 50;

/// `[edit, test]`: what a task gets when the plan names no actions.
pub fn default_actions() -> Vec<Action> {
    vec![Action::Edit, Action::Test]
}

/// The words of a plan's `actions`, each checked against the closed list.
pub fn parse_actions(words: &[String]) -> Result<Vec<Action>, String> {
    let mut out: Vec<Action> = Vec::new();
    for w in words {
        let a = match w.trim().to_lowercase().as_str() {
            "edit" => Action::Edit,
            "test" => Action::Test,
            "commit" => Action::Commit,
            other => return Err(format!("`{other}` is not an action a worker may take: edit, test, commit")),
        };
        if !out.contains(&a) {
            out.push(a);
        }
    }
    out.sort();
    Ok(out)
}

pub(super) fn has_glob(component: &str) -> bool {
    component.contains('*') || component.contains('?')
}

/// Why a pattern of `may_change` is refused at plan time, or `None`.
pub fn pattern_problem(p: &str) -> Option<String> {
    let t = p.trim();
    if t.is_empty() || t.chars().count() > MAX_PATTERN {
        return Some(format!("1 to {MAX_PATTERN} characters"));
    }
    if t.starts_with('/') || t.starts_with('~') {
        return Some(format!("`{t}` is not relative to the task's folder"));
    }
    if t.contains('[') || t.contains(']') || t.contains('\\') {
        return Some(format!("`{t}`: `[`, `]` and `\\` are not part of a pattern (use `*`, `?` and `**`)"));
    }
    let parts: Vec<&str> = t.trim_end_matches('/').split('/').collect();
    if parts.iter().any(|c| c.is_empty()) {
        return Some(format!("`{t}` has an empty path component"));
    }
    if parts.iter().any(|c| *c == "." || *c == "..") {
        return Some(format!("`{t}`: `.` and `..` are not allowed"));
    }
    if RESERVED.contains(&parts[0]) {
        return Some(format!("`{t}` is under {}, which no task may change", parts[0]));
    }
    if parts.iter().any(|c| c.contains("**") && *c != "**") {
        return Some(format!("`{t}`: `**` stands alone as a path component"));
    }
    None
}

pub(super) fn components(p: &str) -> Vec<&str> {
    p.trim().trim_end_matches('/').split('/').filter(|c| !c.is_empty()).collect()
}

/// `*` and `?` inside one component.
fn component_match(pattern: &[char], name: &[char]) -> bool {
    match pattern.split_first() {
        None => name.is_empty(),
        Some(('*', rest)) => (0..=name.len()).any(|i| component_match(rest, &name[i..])),
        Some(('?', rest)) => !name.is_empty() && component_match(rest, &name[1..]),
        Some((c, rest)) => name.first() == Some(c) && component_match(rest, &name[1..]),
    }
}

pub(super) fn comp_eq(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    component_match(&p, &n)
}

/// The pattern matches the path itself or a folder above it (a pattern covers what is under what it names).
fn match_parts(pattern: &[&str], path: &[&str]) -> bool {
    match pattern.split_first() {
        None => true,
        Some((&"**", rest)) => (0..=path.len()).any(|i| match_parts(rest, &path[i..])),
        Some((p, rest)) => path.split_first().is_some_and(|(n, tail)| comp_eq(p, n) && match_parts(rest, tail)),
    }
}

/// Whether `rel` (relative to the task's folder, `/` between components, resolved) is covered by `pattern`. Case-sensitive.
pub fn matches(pattern: &str, rel: &str) -> bool {
    // The path is a real name: a blank at its ends is part of it.
    let path: Vec<&str> = rel.split('/').filter(|c| !c.is_empty()).collect();
    !path.is_empty() && match_parts(&components(pattern), &path)
}

pub fn matches_any(patterns: &[String], rel: &str) -> bool {
    patterns.iter().any(|p| matches(p, rel))
}

/// A path under `.git` or `.kagent`.
pub fn reserved(rel: &str) -> bool {
    components(rel).first().is_some_and(|c| RESERVED.contains(c))
}

/// Whether one path can be covered by both patterns. Two wildcard components at the same place count as overlapping.
pub fn overlap(a: &str, b: &str) -> bool {
    overlap_parts(&components(a), &components(b))
}

fn overlap_parts(a: &[&str], b: &[&str]) -> bool {
    match (a.split_first(), b.split_first()) {
        // A pattern that ends covers everything under it.
        (None, _) | (_, None) => true,
        (Some((&"**", rest)), _) => overlap_parts(rest, b) || overlap_parts(a, &b[1..]),
        (_, Some((&"**", rest))) => overlap_parts(a, rest) || overlap_parts(&a[1..], b),
        (Some((x, ra)), Some((y, rb))) => {
            let same = match (has_glob(x), has_glob(y)) {
                (false, false) => x == y,
                (true, false) => comp_eq(x, y),
                (false, true) => comp_eq(y, x),
                (true, true) => true,
            };
            same && overlap_parts(ra, rb)
        }
    }
}

/// `.` and `..` taken out without touching the disk.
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

/// Symlinks resolved component by component, a dangling one included (its target is where a write would land), at most 40 links.
fn real(path: &Path) -> PathBuf {
    let mut todo: Vec<std::ffi::OsString> = lexical(path).components().rev().map(|c| c.as_os_str().to_os_string()).collect();
    let mut out = PathBuf::new();
    let mut hops = 0;
    while let Some(part) = todo.pop() {
        let next = out.join(&part);
        match std::fs::symlink_metadata(&next) {
            Ok(m) if m.file_type().is_symlink() && hops < 40 => {
                hops += 1;
                let Ok(target) = std::fs::read_link(&next) else { return next };
                let full = if target.is_absolute() { target } else { out.join(target) };
                let full = lexical(&full);
                out = PathBuf::new();
                todo.extend(full.components().rev().map(|c| c.as_os_str().to_os_string()));
            }
            _ => out = next,
        }
    }
    out
}

/// A path a tool names, as a path relative to the task's folder `root` with `/` between components: `~` expanded, a relative path
/// joined to `root`, `.` and `..` taken out, symlinks resolved. `Err` when it is outside the folder (or is the folder itself).
pub fn relative(root: &Path, path: &str, home: &Path) -> Result<String, String> {
    let p = path.trim();
    let given = match p.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if p == "~" => home.to_path_buf(),
        None if Path::new(p).is_absolute() => PathBuf::from(p),
        None => root.join(p),
    };
    let resolved = real(&lexical(&given));
    let base = real(&lexical(root));
    match resolved.strip_prefix(&base) {
        Ok(rel) if !rel.as_os_str().is_empty() => Ok(rel.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect::<Vec<_>>().join("/")),
        _ => Err(format!("{} is outside the task's folder {}", resolved.display(), base.display())),
    }
}

/// The git subcommands a command runs: the word after each `git` (or `.../git`), its global options skipped. Quotes are taken off and
/// the usual separators split the words; a first line only (the diff check is the one that cannot be talked around).
pub fn git_subcommands(command: &str) -> Vec<String> {
    let cleaned: String = command.chars().map(|c| if matches!(c, '\'' | '"' | '`' | '(' | ')' | '{' | '}') { ' ' } else { c }).collect();
    let words: Vec<&str> = cleaned.split(|c: char| c.is_whitespace() || matches!(c, ';' | '&' | '|' | '\n')).filter(|w| !w.is_empty()).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < words.len() {
        if words[i] == "git" || words[i].ends_with("/git") {
            let mut j = i + 1;
            while j < words.len() && words[j].starts_with('-') {
                // Global options that take a value as the next word.
                if matches!(words[j], "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace" | "--exec-path") {
                    j += 1;
                }
                j += 1;
            }
            if let Some(sub) = words.get(j) {
                out.push(sub.to_string());
            }
            i = j;
        }
        i += 1;
    }
    out
}

/// Subcommands that make or move commits: a worker runs them only with `commit` in its actions.
pub const COMMIT_LIKE: [&str; 9] = ["commit", "merge", "rebase", "cherry-pick", "revert", "am", "tag", "update-ref", "reset"];

/// Why a `shell` command of a worker with `actions` is refused, or `None`. `read_only`: the call's assessment.
pub fn shell_refusal(command: &str, read_only: bool, actions: &[Action]) -> Option<String> {
    let subs = git_subcommands(command);
    if subs.iter().any(|s| s == "push") {
        return Some("a worker never pushes (git push)".into());
    }
    if !actions.contains(&Action::Commit) {
        if let Some(s) = subs.iter().find(|s| COMMIT_LIKE.contains(&s.as_str())) {
            return Some(format!("this task's actions do not include commit (git {s})"));
        }
    }
    if !read_only && !actions.contains(&Action::Test) {
        return Some("this task's actions do not include test: it runs no command that is not read-only".into());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs_cover_one_component_double_stars_any_and_a_plain_path_what_is_under_it() {
        assert!(matches("src/auth", "src/auth/login.rs") && matches("src/auth/", "src/auth") && !matches("src/auth", "src/authx/a.rs"));
        assert!(matches("src/*.rs", "src/a.rs") && !matches("src/*.rs", "src/x/a.rs"));
        assert!(matches("src/**/*.rs", "src/a.rs") && matches("src/**/*.rs", "src/x/y/a.rs") && !matches("src/**/*.rs", "lib/a.rs"));
        assert!(matches("**", "anything/at/all") && matches("docs/?.md", "docs/a.md") && !matches("docs/?.md", "docs/ab.md"));
        assert!(!matches("src/Auth.rs", "src/auth.rs") && !matches("src/auth.rs", "src/Auth.rs"), "case-sensitive");
    }

    #[test]
    fn a_pattern_is_relative_and_plain() {
        for bad in ["/etc/x", "~/x", "../x", "src/../x", "./src", "a//b", "src/[ab].rs", ".git/config", ".kagent/x", "src/a**", ""] {
            assert!(pattern_problem(bad).is_some(), "{bad}");
        }
        for ok in ["src", "src/", "src/**", "**/*.md", "Cargo.toml", "web/src/views/runs/*.tsx", ".github/workflows/ci.yml"] {
            assert!(pattern_problem(ok).is_none(), "{ok}");
        }
    }

    #[test]
    fn two_patterns_overlap_when_one_path_can_match_both() {
        assert!(overlap("src/auth/**", "src/auth/login.rs"));
        assert!(overlap("src", "src/a.rs") && overlap("src/*.rs", "src/a.rs") && overlap("**/*.rs", "web/a.rs"));
        assert!(overlap("src/*.rs", "src/a*"), "two wildcards at one place are taken as overlapping");
        assert!(!overlap("src/auth", "src/authz") && !overlap("src/*.rs", "src/a.md") && !overlap("docs/**", "src/**") && !overlap("src/a.rs", "src/A.rs"));
    }

    #[test]
    fn actions_are_a_closed_list() {
        assert_eq!(parse_actions(&["test".into(), "EDIT".into(), "edit".into()]).unwrap(), vec![Action::Edit, Action::Test]);
        assert!(parse_actions(&["push".into()]).unwrap_err().contains("`push` is not an action"));
        assert_eq!(default_actions(), vec![Action::Edit, Action::Test]);
    }

    #[test]
    fn a_path_is_resolved_before_it_is_matched() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("p");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(dir.path().join("outside")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("outside"), root.join("src/link")).unwrap();
        std::os::unix::fs::symlink(root.join("docs"), root.join("src/to_docs")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("outside/new.rc"), root.join("src/dangling")).unwrap();
        let home = dir.path();
        assert_eq!(relative(&root, "src/new.rs", home).unwrap(), "src/new.rs");
        assert_eq!(relative(&root, &root.join("src/../src/a.rs").to_string_lossy(), home).unwrap(), "src/a.rs");
        assert!(relative(&root, "src/../../outside/a.rs", home).is_err(), "`..` out of the folder");
        assert!(relative(&root, "src/link/a.rs", home).is_err(), "a symlink to a folder outside");
        assert_eq!(relative(&root, "src/to_docs/a.md", home).unwrap(), "docs/a.md", "a symlink inside is matched by its target");
        assert!(relative(&root, "src/dangling", home).is_err(), "a dangling symlink to a file outside");
        assert_eq!(relative(&root, "~/p/src/b.rs", home).unwrap(), "src/b.rs");
        assert!(relative(&root, ".", home).is_err(), "the folder itself is no file");
        assert!(reserved(".git/hooks/pre-commit") && reserved(".kagent/worktrees/x") && !reserved("src/.git_keep"));
    }

    #[test]
    fn the_shell_guard_reads_git_subcommands() {
        let edit_test = default_actions();
        assert_eq!(git_subcommands("cd x && git -C sub -c a=b commit -m 'x' ; /usr/bin/git push"), vec!["commit", "push"]);
        assert!(shell_refusal("git commit -am wip", false, &edit_test).unwrap().contains("do not include commit"));
        assert!(shell_refusal("sh -c 'git commit -m x'", false, &edit_test).is_some());
        assert!(shell_refusal("git reset --soft HEAD~1", false, &edit_test).is_some());
        assert!(shell_refusal("git push origin main", false, &[Action::Edit, Action::Test, Action::Commit]).unwrap().contains("never pushes"));
        assert!(shell_refusal("git commit -m x", false, &[Action::Edit, Action::Test, Action::Commit]).is_none());
        assert!(shell_refusal("git status", true, &edit_test).is_none() && shell_refusal("cargo test", false, &edit_test).is_none());
        assert!(shell_refusal("cargo test", false, &[Action::Edit]).unwrap().contains("do not include test"));
        assert!(shell_refusal("ls", true, &[Action::Edit]).is_none(), "a read-only command needs no action");
    }
}
