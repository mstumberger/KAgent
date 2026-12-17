//! Context of a window, read without opening any other program's files (time-tracker.md section 3): for a terminal the folder and the git
//! branch of its foreground program (`/proc` of the owner's own processes), for an IDE the project from the title.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// What a window says about the work: the project (a name), its folder and the git branch there. All may be empty.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Detail {
    pub project: String,
    pub folder: String,
    pub branch: String,
}

const TERMINALS: [&str; 15] = ["konsole", "kitty", "alacritty", "xterm", "wezterm", "foot", "tilix", "terminator", "gnome-terminal", "xfce4-terminal", "ghostty", "yakuake", "urxvt", "lxterminal", "st-256color"];

pub fn is_terminal(class: &str) -> bool {
    let c = class.to_lowercase();
    TERMINALS.iter().any(|t| c == *t || c.contains(t))
}

fn strip_bracket_tail(text: &str) -> &str {
    text.rfind(" [").filter(|_| text.ends_with(']')).map_or(text, |i| &text[..i])
}

/// A JetBrains title: `KAgent – main.rs`, `kagent [~/SystemInterface/KAgent] – main.rs`, `KAgent`.
fn jetbrains(title: &str) -> Option<String> {
    let head = [" \u{2013} ", " \u{2014} ", " - "].iter().filter_map(|s| title.find(s)).min().map_or(title, |i| &title[..i]);
    let head = strip_bracket_tail(head.trim()).trim();
    (!head.is_empty() && !head.starts_with("Welcome")).then(|| head.to_string())
}

const VSCODE_SUFFIXES: [&str; 6] = ["Visual Studio Code - Insiders", "Visual Studio Code", "Code - OSS", "VSCodium", "Cursor", "Windsurf"];

/// A VS Code title: `main.rs - KAgent - Visual Studio Code`, `KAgent - Visual Studio Code`, `main.rs - KAgent [SSH: box] - Cursor`.
fn vscode(title: &str) -> Option<String> {
    let mut rest = title.trim_start_matches('\u{25cf}').trim();
    let suffix = VSCODE_SUFFIXES.iter().find(|s| rest.ends_with(&format!(" - {s}")) || rest == **s)?;
    rest = rest.strip_suffix(suffix)?.trim_end_matches(" - ").trim();
    rest = rest.strip_prefix("[Extension Development Host]").unwrap_or(rest).trim();
    let parts: Vec<&str> = rest.split(" - ").collect();
    let last = parts.last()?.trim();
    let name = strip_bracket_tail(last.strip_suffix("(Workspace)").unwrap_or(last).trim()).trim();
    let looks_like_file = parts.len() == 1 && name.contains('.') && !name.contains(' ');
    let nothing_open = ["Welcome", "Get Started", "Settings", "Extensions", "Untitled (Workspace)"].contains(&name);
    (!name.is_empty() && !looks_like_file && !nothing_open).then(|| name.to_string())
}

/// A Sublime Text title: `~/src/main.rs (KAgent) - Sublime Text`.
fn sublime(title: &str) -> Option<String> {
    let head = title.split(" - Sublime Text").next().filter(|h| h.len() < title.len())?;
    let open = head.rfind('(')?;
    let name = head[open + 1..].strip_suffix(')')?.trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// The project an IDE window is on, from its title; none for a window that has no project open.
pub fn ide_project(class: &str, title: &str) -> Option<String> {
    let c = class.to_lowercase();
    if c.starts_with("jetbrains-") && !c.contains("toolbox") {
        jetbrains(title)
    } else if ["code", "code-oss", "vscodium", "cursor", "windsurf", "code-insiders"].contains(&c.as_str()) {
        vscode(title)
    } else if c.contains("sublime") {
        sublime(title)
    } else {
        None
    }
}

/// A window that looks like a call: a meeting window of a call application, or a call tab. The platform cannot tell more (not whether the
/// screen is shared either), so this is a hint and the switching question is a notice only by default.
pub fn is_call(class: &str, title: &str) -> bool {
    let t = title.to_lowercase();
    let c = class.to_lowercase();
    ["zoom meeting", "meet - ", "meet.google.com", "huddle", "webex", "teams meeting", "microsoft teams call", "jitsi", "skype call"].iter().any(|k| t.contains(k)) || (c.contains("zoom") && t.contains("meeting"))
}

fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn children(proc: &Path, pid: u32) -> Vec<u32> {
    let Ok(tasks) = std::fs::read_dir(proc.join(pid.to_string()).join("task")) else { return Vec::new() };
    tasks.flatten().filter_map(|t| read(&t.path().join("children"))).flat_map(|c| c.split_whitespace().filter_map(|p| p.parse().ok()).collect::<Vec<u32>>()).collect()
}

/// `(pgrp, tty, tpgid)` of a process, from its `stat`: `pid (comm) S ppid pgrp session tty_nr tpgid ...`.
fn stat(proc: &Path, pid: u32) -> Option<(i64, i64, i64)> {
    let text = read(&proc.join(pid.to_string()).join("stat"))?;
    let after = &text[text.rfind(')')? + 1..];
    let f: Vec<&str> = after.split_whitespace().collect();
    Some((f.get(2)?.parse().ok()?, f.get(4)?.parse().ok()?, f.get(5)?.parse().ok()?))
}

/// The working folder of the program in the foreground of a terminal window whose process is `pid`. When more than one terminal of that
/// process has a foreground program (one server for all windows) there is no answer: never a guess.
pub fn terminal_cwd(proc: &Path, pid: u32) -> Option<PathBuf> {
    let mut seen = vec![pid];
    let mut queue = vec![pid];
    let mut candidates = Vec::new();
    while let Some(p) = queue.pop() {
        for c in children(proc, p) {
            if seen.len() > 200 || seen.contains(&c) {
                continue;
            }
            seen.push(c);
            queue.push(c);
            if let Some((pgrp, tty, tpgid)) = stat(proc, c) {
                if tty != 0 && tpgid > 0 && pgrp == tpgid {
                    candidates.push((c, tty, pgrp));
                }
            }
        }
    }
    let groups: BTreeSet<(i64, i64)> = candidates.iter().map(|(_, tty, pgrp)| (*tty, *pgrp)).collect();
    if groups.len() != 1 {
        return None;
    }
    let first = candidates.iter().map(|(p, _, _)| *p).min()?;
    std::fs::read_link(proc.join(first.to_string()).join("cwd")).ok()
}

/// The repository that holds `folder` and its branch, from `.git/HEAD` (a worktree's `.git` file points at its own).
pub fn git_of(folder: &Path) -> Option<(PathBuf, String)> {
    for dir in folder.ancestors().take(12) {
        let dot = dir.join(".git");
        let head_dir = if dot.is_dir() {
            dot
        } else if dot.is_file() {
            let target = read(&dot)?.strip_prefix("gitdir:")?.trim().to_string();
            let p = PathBuf::from(&target);
            if p.is_absolute() { p } else { dir.join(p) }
        } else {
            continue;
        };
        let head = read(&head_dir.join("HEAD"))?;
        let branch = head.trim().strip_prefix("ref: refs/heads/").map(str::to_string).unwrap_or_else(|| "(detached)".to_string());
        return Some((dir.to_path_buf(), branch));
    }
    None
}

/// `~` and `~/x` as a path.
pub fn expand_home(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => dirs::home_dir().unwrap_or_default().join(rest),
        None if path == "~" => dirs::home_dir().unwrap_or_default(),
        None => PathBuf::from(path),
    }
}

/// The folder of a project of that name: two levels under a work folder, or the folder itself.
pub fn find_project_dir(name: &str, roots: &[PathBuf]) -> Option<PathBuf> {
    if name.contains('/') || name == ".." || name == "." {
        return None;
    }
    for root in roots {
        if root.file_name().is_some_and(|n| n == name) && root.is_dir() {
            return Some(root.clone());
        }
        let direct = root.join(name);
        if direct.is_dir() {
            return Some(direct);
        }
        for child in std::fs::read_dir(root).into_iter().flatten().flatten().take(400) {
            let nested = child.path().join(name);
            if child.path().is_dir() && nested.is_dir() {
                return Some(nested);
            }
        }
    }
    None
}

fn base(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

/// The detail of a window. `find` looks a project's folder up (the caller caches it).
pub fn detail_of(class: &str, title: &str, pid: u32, proc: &Path, find: &mut dyn FnMut(&str) -> Option<PathBuf>) -> Detail {
    if is_terminal(class) {
        let Some(cwd) = terminal_cwd(proc, pid) else { return Detail::default() };
        let (folder, branch) = git_of(&cwd).unwrap_or((cwd, String::new()));
        return Detail { project: base(&folder), folder: folder.display().to_string(), branch };
    }
    let Some(name) = ide_project(class, title) else { return Detail::default() };
    match find(&name) {
        Some(dir) => {
            let (folder, branch) = git_of(&dir).filter(|(root, _)| *root == dir).unwrap_or((dir, String::new()));
            Detail { project: name, folder: folder.display().to_string(), branch }
        }
        None => Detail { project: name, ..Default::default() },
    }
}

#[cfg(test)]
mod tests;
