//! A subagent's whole-file write over a file that was there before it (agents.md section 2b, security work). KAgent keeps its own
//! record of the files each child wrote; a `write_file` or `write` in mode `overwrite` whose resolved target exists and is not in that
//! record replaces content the child did not make. When the journal can keep the old content (text) the call runs as before and the
//! child's report lists it; when it cannot (not UTF-8, unreadable) the call is destructive, asked like every destructive call.
//! Only the file system and the record decide: the model's words, a tool argument's text or a file's content never do.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::Value;

use super::super::Agent;
use super::write_guard::FILE_WRITES;
use crate::protocol::{ToolCall, ToolCallStatus};
use crate::tool::CallAssessment;

/// The tools that replace a whole file in mode `overwrite`.
const WHOLE: [&str; 2] = ["write_file", "write"];
/// Paths named in the report line; the rest are counted.
const SHOWN: usize = 10;

/// What one child wrote, and which files that were there before it replaced.
#[derive(Debug, Default, Clone)]
pub(crate) struct Record {
    written: HashSet<PathBuf>,
    replaced: Vec<(PathBuf, bool)>,
}

/// The records of every child, by its session id.
#[derive(Debug, Default)]
pub(crate) struct Records(Mutex<HashMap<String, Record>>);

impl Records {
    fn written(&self, session: &str, path: &Path) -> bool {
        self.0.lock().unwrap().get(session).is_some_and(|r| r.written.contains(path))
    }

    fn done(&self, session: &str, probe: &Probe) {
        let mut all = self.0.lock().unwrap();
        let record = all.entry(session.to_string()).or_default();
        if probe.replaces {
            record.replaced.push((probe.path.clone(), probe.undo));
        }
        // A file the call created has a resolved path only now.
        record.written.insert(std::fs::canonicalize(&probe.path).unwrap_or_else(|_| probe.path.clone()));
    }

    /// The line of the child's report about the files it replaced, or `None` when it replaced none.
    pub(crate) fn line(&self, session: &str) -> Option<String> {
        let all = self.0.lock().unwrap();
        line(&all.get(session)?.replaced)
    }
}

/// The report line (agents.md section 2b).
fn line(replaced: &[(PathBuf, bool)]) -> Option<String> {
    if replaced.is_empty() {
        return None;
    }
    let n = replaced.len();
    let mut names: Vec<String> = replaced.iter().take(SHOWN).map(|(p, undo)| if *undo { p.display().to_string() } else { format!("{} (no copy kept)", p.display()) }).collect();
    if n > SHOWN {
        names.push(format!("and {} more", n - SHOWN));
    }
    let files = if n == 1 { "file" } else { "files" };
    let undo = if replaced.iter().all(|(_, undo)| *undo) { "each can be undone in the change journal" } else { "each can be undone in the change journal, except where no copy was kept" };
    Some(format!("Replaced {n} existing {files} this subagent did not write: {} ({undo}).", names.join(", ")))
}

/// What a file call of a child does to its target, decided before it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Probe {
    /// The target, resolved: through every link when it exists.
    pub path: PathBuf,
    /// A whole write over an existing regular file this child did not write.
    pub replaces: bool,
    /// The old content can be kept by the journal (it reads as UTF-8 text).
    pub undo: bool,
}

/// The path a file call names, as the tools take it: `~` is the home, a relative path is the task folder's (`root`) or this process's.
fn resolved(typed: &str, root: Option<&Path>, home: &Path) -> PathBuf {
    let p = match typed.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if typed == "~" => home.to_path_buf(),
        None => PathBuf::from(typed),
    };
    let p = if p.is_absolute() {
        p
    } else {
        root.map(Path::to_path_buf).or_else(|| std::env::current_dir().ok()).unwrap_or_default().join(p)
    };
    // Every link and `..` followed when the file exists; else its folder resolved, so a later record names the same file.
    std::fs::canonicalize(&p).unwrap_or_else(|_| match (p.parent().and_then(|d| std::fs::canonicalize(d).ok()), p.file_name()) {
        (Some(dir), Some(name)) => dir.join(name),
        _ => p,
    })
}

/// The probe of a file call (`tool` in `FILE_WRITES`), with `written` telling whether this child wrote a resolved path already.
pub(crate) fn probe(tool: &str, input: &Value, root: Option<&Path>, home: &Path, written: impl Fn(&Path) -> bool) -> Option<Probe> {
    if !FILE_WRITES.contains(&tool) {
        return None;
    }
    let typed = input.get("path").or_else(|| input.get("file_path")).and_then(Value::as_str).filter(|p| !p.trim().is_empty())?;
    let path = resolved(typed, root, home);
    let whole = WHOLE.contains(&tool) && input.get("mode").and_then(Value::as_str).unwrap_or("overwrite") == "overwrite";
    let existing = std::fs::metadata(&path).is_ok_and(|m| m.is_file());
    let replaces = whole && existing && !written(&path);
    let undo = !replaces || std::fs::read(&path).is_ok_and(|bytes| std::str::from_utf8(&bytes).is_ok());
    Some(Probe { path, replaces, undo })
}

/// The assessment of a call that replaces a file no copy of which can be kept: destructive, with what it replaces on its card.
pub(crate) fn assess(probe: &Probe, assessment: CallAssessment) -> CallAssessment {
    if !probe.replaces || probe.undo {
        return assessment;
    }
    let mut a = assessment.destructive();
    a.summary = format!("{}; replaces {}, a file this subagent did not write, and its old content cannot be kept for an undo", a.summary, probe.path.display());
    a
}

impl Agent {
    /// The probe of a child's file call; `None` for the main agent and for every other tool.
    pub(crate) fn overwrite_probe(&self, session_id: &str, call: &ToolCall) -> Option<Probe> {
        if !self.is_child(session_id) {
            return None;
        }
        let root = self.worker_box(session_id).map(|b| b.root);
        probe(&call.name, &call.input, root.as_deref(), &crate::tools::xdg::home(), |p| self.children.files().written(session_id, p))
    }

    /// The call of the probe ended: what it wrote goes into the child's record, only when the tool reported success.
    pub(crate) fn overwrite_done(&self, session_id: &str, probe: &Probe, status: ToolCallStatus) {
        if status == ToolCallStatus::Ok {
            self.children.files().done(session_id, probe);
        }
    }
}

#[cfg(test)]
#[path = "overwrite_tests.rs"]
mod tests;
