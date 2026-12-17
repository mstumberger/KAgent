//! The session index (coders.md section 7.1): the conversations Claude Code and Codex keep in their own folders, read only. The walk is
//! bounded in files (the newest `MAX_FILES` of each tool), in bytes (two windows of each file, `transcript.rs`) and in time (`BUDGET`);
//! a file is never held whole and never followed through a link; nothing is written in the tools' folders. A file that cannot be read is
//! skipped with its reason and keeps no stale record.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime};

use kagent_core::agent::children::history::{is_session_id, CoderSession, SessionState, Skipped, Stamp};
use kagent_core::agent::children::CoderTool;
use serde_json::Value;

use super::inuse::{recent, Held};
use super::transcript::{each_line, facts_of, Facts};

/// The newest files of each tool that are looked at.
pub const MAX_FILES: usize = 2000;
/// The whole walk stops after this.
pub const BUDGET: Duration = Duration::from_secs(3);
/// At most this many skipped files are named.
const MAX_SKIPPED: usize = 50;

/// Where the tools keep their conversations.
#[derive(Debug, Clone)]
pub struct Roots {
    /// `$CLAUDE_CONFIG_DIR`, else `~/.claude`.
    pub claude: PathBuf,
    /// `$CODEX_HOME`, else `~/.codex`.
    pub codex: PathBuf,
}

impl Roots {
    /// The owner's, or under `KAGENT_IMPORT_HOME` (a test daemon: then the tools' own variables are not read either).
    pub fn from_env() -> Self {
        if let Some(home) = std::env::var_os("KAGENT_IMPORT_HOME").map(PathBuf::from) {
            return Self { claude: home.join(".claude"), codex: home.join(".codex") };
        }
        let home = dirs::home_dir().unwrap_or_else(|| "/".into());
        let var = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
        Self { claude: var("CLAUDE_CONFIG_DIR").unwrap_or_else(|| home.join(".claude")), codex: var("CODEX_HOME").unwrap_or_else(|| home.join(".codex")) }
    }
}

/// One conversation file found by the walk.
#[derive(Debug, Clone)]
pub struct Found {
    pub tool: CoderTool,
    pub id: String,
    pub path: PathBuf,
    pub len: u64,
    pub modified: SystemTime,
    /// Claude Code: the name of the folder it is in (the encoded project folder).
    pub key: String,
    pub facts: Facts,
}

/// What a walk gives.
#[derive(Debug, Default)]
pub struct Walk {
    pub found: Vec<Found>,
    pub cut: bool,
    pub skipped: Vec<Skipped>,
}

/// What a record is made with besides its file.
pub struct Known<'a> {
    /// The known projects, canonical.
    pub projects: &'a [PathBuf],
    /// The conversations runs of KAgent made: id -> (child session, title).
    pub made: &'a HashMap<String, (String, String)>,
    pub busy: &'a [String],
    pub held: &'a Held,
    /// Codex's `thread_name` of each id.
    pub names: &'a HashMap<String, String>,
}

pub struct Index {
    roots: RwLock<Roots>,
    proc: RwLock<PathBuf>,
    budget: RwLock<Duration>,
    cache: Mutex<HashMap<PathBuf, (u64, SystemTime, Facts)>>,
}

/// How Claude Code names a project's folder: every character that is not an ASCII letter or digit is `-`, per UTF-16 code unit.
pub fn encode(folder: &str) -> String {
    folder.chars().flat_map(|c| if c.is_ascii_alphanumeric() { vec![c] } else { vec!['-'; c.len_utf16()] }).collect()
}

fn skip(skipped: &mut Vec<Skipped>, path: &Path, reason: impl Into<String>) {
    if skipped.len() < MAX_SKIPPED {
        skipped.push(Skipped { file: path.display().to_string(), reason: reason.into() });
    }
}

/// The folders (never links) in `dir`.
fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect()
}

impl Index {
    pub fn new(roots: Roots) -> Self {
        Self { roots: RwLock::new(roots), proc: RwLock::new(PathBuf::from("/proc")), budget: RwLock::new(BUDGET), cache: Mutex::new(HashMap::new()) }
    }

    pub fn roots(&self) -> Roots {
        self.roots.read().unwrap().clone()
    }

    #[cfg(test)]
    pub fn set_roots(&self, roots: Roots) {
        *self.roots.write().unwrap() = roots;
    }

    #[cfg(test)]
    pub fn set_proc(&self, proc: PathBuf) {
        *self.proc.write().unwrap() = proc;
    }

    #[cfg(test)]
    pub fn set_budget(&self, budget: Duration) {
        *self.budget.write().unwrap() = budget;
    }

    /// The conversation files of `tool`, newest first, at most `MAX_FILES`, with the folder each is in.
    /// The walk stops at `deadline` (the second value says it was cut).
    fn files(&self, tool: CoderTool, skipped: &mut Vec<Skipped>, deadline: Instant) -> (Vec<(PathBuf, String, std::fs::Metadata)>, bool) {
        let roots = self.roots();
        let mut out = Vec::new();
        let late = || Instant::now() >= deadline;
        let mut add = |path: PathBuf, key: String| match std::fs::symlink_metadata(&path) {
            Ok(m) if m.file_type().is_symlink() => skip(skipped, &path, "a link: not followed"),
            Ok(m) if m.is_file() => out.push((path, key, m)),
            _ => {}
        };
        let jsonl = |p: &Path| p.extension().is_some_and(|x| x == "jsonl");
        match tool {
            CoderTool::Claude => {
                for dir in subdirs(&roots.claude.join("projects")) {
                    if late() {
                        return (Vec::new(), true);
                    }
                    let key = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    let Ok(rd) = std::fs::read_dir(&dir) else { continue };
                    for f in rd.flatten().map(|e| e.path()).filter(|p| jsonl(p)) {
                        add(f, key.clone());
                    }
                }
            }
            CoderTool::Codex => {
                for year in subdirs(&roots.codex.join("sessions")) {
                    for month in subdirs(&year) {
                        for day in subdirs(&month) {
                            if late() {
                                return (Vec::new(), true);
                            }
                            let Ok(rd) = std::fs::read_dir(&day) else { continue };
                            for f in rd.flatten().map(|e| e.path()).filter(|p| jsonl(p) && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("rollout-"))) {
                                add(f, String::new());
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        out.sort_by_key(|(_, _, m)| std::cmp::Reverse(m.modified().unwrap_or(SystemTime::UNIX_EPOCH)));
        out.truncate(MAX_FILES);
        (out, false)
    }

    /// The id a file's name carries: Claude Code's `<uuid>.jsonl`, Codex's `rollout-<time>-<uuid>.jsonl`.
    fn id_of(tool: CoderTool, path: &Path) -> Option<String> {
        let stem = path.file_stem()?.to_str()?;
        let id = match tool {
            CoderTool::Codex => stem.get(stem.len().checked_sub(36)?..)?,
            _ => stem,
        };
        is_session_id(id).then(|| id.to_ascii_lowercase())
    }

    /// Walk the tools' folders (of `tool`, or of both).
    pub fn walk(&self, tool: Option<CoderTool>) -> Walk {
        let deadline = Instant::now() + *self.budget.read().unwrap();
        let mut walk = Walk::default();
        let mut seen: HashSet<PathBuf> = HashSet::new();
        'tools: for t in [CoderTool::Claude, CoderTool::Codex].into_iter().filter(|t| tool.is_none_or(|w| w == *t)) {
            let (files, cut) = self.files(t, &mut walk.skipped, deadline);
            if cut {
                walk.cut = true;
                break 'tools;
            }
            for (path, key, meta) in files {
                if Instant::now() >= deadline {
                    walk.cut = true;
                    break 'tools;
                }
                let Some(id) = Self::id_of(t, &path) else {
                    skip(&mut walk.skipped, &path, "not a session id");
                    continue;
                };
                let (len, modified) = (meta.len(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH));
                let cached = self.cache.lock().unwrap().get(&path).filter(|(l, m, _)| *l == len && *m == modified).map(|(_, _, f)| f.clone());
                let facts = match cached {
                    Some(f) => f,
                    None => match facts_of(t, &path, len) {
                        Ok(f) => {
                            self.cache.lock().unwrap().insert(path.clone(), (len, modified, f.clone()));
                            f
                        }
                        Err(e) => {
                            self.cache.lock().unwrap().remove(&path);
                            let why = if e.raw_os_error() == Some(40) { "a link: not followed".to_string() } else { format!("not readable: {e}") };
                            skip(&mut walk.skipped, &path, why);
                            continue;
                        }
                    },
                };
                seen.insert(path.clone());
                if facts.skip.is_some() {
                    continue;
                }
                // A file that says it is another conversation than its name is not trusted with either (coders.md section 7.1).
                if facts.id.as_deref().is_some_and(|inner| inner != id) {
                    skip(&mut walk.skipped, &path, "not readable: its inner id is not the id in its name");
                    continue;
                }
                walk.found.push(Found { tool: t, id, path, len, modified, key, facts });
            }
        }
        // What was not seen leaves the cache (it cannot be listed from a stale record); a cut walk keeps the rest.
        if !walk.cut {
            self.cache.lock().unwrap().retain(|p, _| seen.contains(p) || tool.is_some());
        }
        walk.found.sort_by_key(|f| std::cmp::Reverse(f.facts.last.map(|t| t.timestamp()).unwrap_or_else(|| f.modified.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0))));
        walk
    }

    /// The processes' open files under the tools' folders, and their command lines.
    pub fn held(&self) -> Held {
        let roots = self.roots();
        let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        Held::scan(&self.proc.read().unwrap(), &[canon(&roots.claude), canon(&roots.codex)], Instant::now() + *self.budget.read().unwrap())
    }

    /// Codex's `thread_name` of each id (`session_index.jsonl`, its last MiB).
    pub fn codex_names(&self) -> HashMap<String, String> {
        let path = self.roots().codex.join("session_index.jsonl");
        let mut names = HashMap::new();
        let size = std::fs::symlink_metadata(&path).ok().filter(|m| m.is_file()).map(|m| m.len()).unwrap_or(0);
        let from = size.saturating_sub(1 << 20);
        let _ = each_line(&path, from, 1 << 20, |v: Value| {
            if let (Some(id), Some(name)) = (v.get("id").and_then(Value::as_str), v.get("thread_name").and_then(Value::as_str)) {
                let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect();
                if !name.is_empty() && names.len() < 20_000 {
                    names.insert(id.to_ascii_lowercase(), name);
                }
            }
        });
        names
    }
}

/// The project a folder is in: the longest known project that is it or holds it.
fn project_of(folder: &str, projects: &[PathBuf]) -> Option<PathBuf> {
    let path = std::fs::canonicalize(folder).unwrap_or_else(|_| PathBuf::from(folder));
    projects.iter().filter(|p| path.starts_with(p)).max_by_key(|p| p.as_os_str().len()).cloned()
}

/// The folder of a Claude Code conversation without a `cwd`: the one known project whose encoding is the name of its folder (a name
/// over 200 characters on its first 200).
fn decoded(key: &str, projects: &[PathBuf]) -> Option<PathBuf> {
    let matches = |p: &&PathBuf| {
        let e = encode(&p.to_string_lossy());
        if key.len() > 200 { e.len() > 200 && e.get(..200) == key.get(..200) } else { e == key }
    };
    let mut hits = projects.iter().filter(matches);
    match (hits.next(), hits.next()) {
        (Some(one), None) => Some(one.clone()),
        _ => None,
    }
}

/// The record of a found file (the title is not yet redacted).
pub fn record(f: &Found, known: &Known) -> CoderSession {
    let (folder, project) = match f.facts.cwd.as_deref() {
        Some(cwd) => (Some(cwd.to_string()), project_of(cwd, known.projects)),
        None if f.tool == CoderTool::Claude => decoded(&f.key, known.projects).map(|p| (Some(p.display().to_string()), Some(p))).unwrap_or((None, None)),
        None => (None, None),
    };
    let made = known.made.get(&f.id);
    let title = made.map(|(_, t)| t.clone()).filter(|t| !t.is_empty()).or_else(|| f.facts.custom.clone()).or_else(|| known.names.get(&f.id).cloned()).or_else(|| f.facts.title()).unwrap_or_else(|| "(no title)".into());
    // Codex cannot continue a copy (the facts name no fork): a Codex process that works in the folder holds its conversations.
    let codex_there = f.tool == CoderTool::Codex && folder.as_deref().is_some_and(|d| known.held.tool_in("codex", Path::new(d)));
    let state = if known.busy.iter().any(|b| b == &f.id) {
        SessionState::Running
    } else if known.held.holds(&f.path, &f.id) || recent(f.modified) || codex_there {
        SessionState::InUse
    } else if folder.as_deref().is_some_and(|d| !Path::new(d).is_dir()) {
        SessionState::FolderGone
    } else {
        SessionState::Idle
    };
    let updated = f.facts.last.or_else(|| Some(chrono::DateTime::<chrono::Utc>::from(f.modified)));
    use std::os::unix::fs::MetadataExt;
    let folder_id = folder.as_deref().and_then(|d| std::fs::metadata(d).ok()).map(|m| (m.dev(), m.ino()));
    let stamp = Some(Stamp { len: f.len, modified: f.modified, folder: folder_id });
    let refusal = f.facts.extra_roots.then(|| "this Codex conversation could write folders besides its own (writable roots), and a resume would give them back: it is not resumed".to_string());
    CoderSession { tool: f.tool, id: f.id.clone(), title, folder, project: project.map(|p| p.display().to_string()), updated, kagent: made.map(|(run, _)| run.clone()), state, stamp, refusal }
}

#[cfg(test)]
#[path = "index_tests.rs"]
pub(crate) mod tests;
