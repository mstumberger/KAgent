//! Find the instruction files of other agents (import.md section 10): a fixed table of names in fixed places, read as DATA. A file is
//! untrusted text written to steer an agent: nothing in it is followed, run or sent anywhere here. The scan reads files and nothing
//! else; it knows nothing of memory (the states of a file are added by the route, `instructions_http.rs`).
//!
//! Guards, each with its own test: names from the table only, no link followed (a file, a folder or a parent), regular files only,
//! inside the file's own root, at most 64 KiB read, caps on projects, files, entries, depth, a deadline, KAgent's own folders never,
//! a path with a control character never.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

use super::instructions_prep::{cut, Prepared, SHOWN};

mod scan;

pub use scan::scan;

/// The most a file may hold; the read takes one byte more, so a file that grows after the check cannot fill the memory.
pub const MAX_FILE: u64 = 64 * 1024;
const MAX_PROJECTS: usize = 50;
const MAX_LISTED: usize = 200;
const MAX_DEPTH: usize = 3;
const MAX_PER_FOLDER: usize = 500;
const MAX_PER_RULES: usize = 50;
/// Notes kept; the rest is one "N more" line (a repository full of links must not make a huge answer).
const MAX_NOTES: usize = 100;

/// The agent a file belongs to: the id is what the memory keeps (`importedFrom`), the label what the owner reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agent {
    Claude,
    Codex,
    Copilot,
    AgentsMd,
}

impl Agent {
    pub fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Copilot => "copilot",
            Self::AgentsMd => "agents-md",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Copilot => "Copilot",
            Self::AgentsMd => "AGENTS.md (Codex, Copilot and others)",
        }
    }
}

/// One row of the table (import.md section 10.1).
struct Row {
    /// A file, or a rules folder with the ending its files must have.
    rel: &'static str,
    rules: Option<&'static str>,
    kind: &'static str,
    agent: Agent,
}

const fn file(rel: &'static str, kind: &'static str, agent: Agent) -> Row {
    Row { rel, rules: None, kind, agent }
}

const fn folder(rel: &'static str, ending: &'static str, kind: &'static str, agent: Agent) -> Row {
    Row { rel, rules: Some(ending), kind, agent }
}

/// U1 to U4, under `<home>/.claude` and `<home>/.codex`.
const USER_CLAUDE: [Row; 2] = [file("CLAUDE.md", "claude-md", Agent::Claude), folder("rules", ".md", "claude-rule", Agent::Claude)];
const USER_CODEX: [Row; 2] = [file("AGENTS.md", "codex-agents", Agent::Codex), file("AGENTS.override.md", "codex-override", Agent::Codex)];
/// P1 to P8, under a project folder.
const PROJECT: [Row; 8] = [
    file("CLAUDE.md", "claude-md", Agent::Claude),
    file(".claude/CLAUDE.md", "claude-md", Agent::Claude),
    file("CLAUDE.local.md", "claude-local", Agent::Claude),
    folder(".claude/rules", ".md", "claude-rule", Agent::Claude),
    file("AGENTS.md", "agents-md", Agent::AgentsMd),
    file("AGENTS.override.md", "codex-override", Agent::Codex),
    file(".github/copilot-instructions.md", "copilot", Agent::Copilot),
    folder(".github/instructions", ".instructions.md", "copilot-path", Agent::Copilot),
];

/// Where a file applies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    User,
    Project(PathBuf),
}

/// A file that is not offered, with the reason (shown as text).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub path: String,
    pub reason: String,
}

/// A file that was read: offered, or refused for its text (`refusal`).
#[derive(Debug, Clone)]
pub struct Found {
    /// 16 hex of the sha256 of the canonical path.
    pub key: String,
    pub agent: Agent,
    pub kind: &'static str,
    pub scope: Scope,
    /// The canonical path as read; `shown` is for the owner's eyes.
    pub path: PathBuf,
    pub shown: String,
    pub size: u64,
    /// `sha256:<64 hex>` of the raw bytes.
    pub hash: String,
    pub name: String,
    pub description: String,
    pub prepared: Option<Prepared>,
    pub refusal: Option<String>,
}

#[derive(Debug, Default)]
pub struct Scan {
    pub notes: Vec<Note>,
    pub found: Vec<Found>,
}

/// A file or a rules folder to look at, with the root its canonical parent must be inside.
struct Cand {
    path: PathBuf,
    root: PathBuf,
    row: &'static Row,
    scope: Scope,
}

fn tilde(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) => format!("~/{}", rest.display()).trim_end_matches('/').to_string(),
        Err(_) => path.display().to_string(),
    }
}

/// A path as the owner reads it: `~` for the home, hidden characters visible, cut.
pub(super) fn shown_path(path: &Path, home: &Path) -> String {
    cut(&kagent_core::safety::shown(&tilde(path, home), false), SHOWN)
}

fn control(path: &Path) -> bool {
    path.to_string_lossy().chars().any(char::is_control)
}

/// A rules folder being walked.
struct Rules<'a> {
    row: &'static Row,
    ending: &'static str,
    root: &'a Path,
    scope: &'a Scope,
}

#[derive(Default)]
struct Counts {
    listed: usize,
    over: usize,
}

struct Walk<'a> {
    home: &'a Path,
    own: Vec<PathBuf>,
    deadline: Instant,
    notes: Vec<Note>,
    cands: Vec<Cand>,
    seen: HashSet<PathBuf>,
    /// Notes past `MAX_NOTES`, counted and not kept.
    more: usize,
}

impl Walk<'_> {
    fn note(&mut self, path: &Path, reason: &str) {
        if self.notes.len() >= MAX_NOTES {
            self.more += 1;
            return;
        }
        self.notes.push(Note { path: shown_path(path, self.home), reason: reason.to_string() });
    }

    fn late(&self) -> bool {
        Instant::now() >= self.deadline
    }

    fn inside_own(&self, path: &Path) -> bool {
        self.own.iter().any(|o| path.starts_with(o))
    }

    fn add(&mut self, row: &'static Row, root: &Path, scope: &Scope, path: PathBuf) {
        if self.seen.insert(path.clone()) {
            self.cands.push(Cand { path, root: root.to_path_buf(), row, scope: scope.clone() });
        }
    }

    /// The rows of the table under one root.
    fn rows(&mut self, rows: &'static [Row], base: &Path, root: &Path, scope: &Scope) {
        for row in rows {
            let path = base.join(row.rel);
            match row.rules {
                None => {
                    if std::fs::symlink_metadata(&path).is_ok() {
                        self.add(row, root, scope, path);
                    }
                }
                Some(ending) => self.rules(&Rules { row, ending, root, scope }, &path),
            }
        }
    }

    /// A rules folder: files whose name ends in `ending`, at most `MAX_DEPTH` levels below it.
    fn rules(&mut self, r: &Rules, dir: &Path) {
        let Ok(meta) = std::fs::symlink_metadata(dir) else { return };
        if meta.file_type().is_symlink() {
            self.note(dir, "is a link: not followed");
            return;
        }
        if !meta.is_dir() {
            return;
        }
        let mut counts = Counts::default();
        self.rules_in(r, dir, 0, &mut counts);
        if counts.over > 0 {
            self.note(dir, &format!("{} files not listed (over {MAX_PER_RULES} in one rules folder)", counts.over));
        }
    }

    fn rules_in(&mut self, r: &Rules, dir: &Path, depth: usize, counts: &mut Counts) {
        let Ok(mut read) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = read.by_ref().take(MAX_PER_FOLDER).flatten().collect();
        let rest = read.count();
        if rest > 0 {
            self.note(dir, &format!("{rest} entries not read (over {MAX_PER_FOLDER} in one folder)"));
        }
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            if self.late() {
                return;
            }
            let path = e.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
            if meta.file_type().is_symlink() {
                self.note(&path, "is a link: not followed");
            } else if meta.is_dir() {
                if depth + 1 > MAX_DEPTH {
                    self.note(&path, "is too deep: skipped");
                } else {
                    self.rules_in(r, &path, depth + 1, counts);
                }
            } else if path.file_name().is_some_and(|n| n.to_string_lossy().ends_with(r.ending)) {
                if counts.listed >= MAX_PER_RULES {
                    counts.over += 1;
                } else {
                    counts.listed += 1;
                    self.add(r.row, r.root, r.scope, path);
                }
            }
        }
    }
}
