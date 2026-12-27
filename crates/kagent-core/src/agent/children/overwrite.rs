//! A subagent's whole-file write over a file that was there before it (agents.md section 2b, security work). KAgent keeps its own
//! record of the files each child created or wrote whole; a `write_file` or `write` in any mode but `append` and `create` whose resolved
//! target exists and is not, as the same file, in that record replaces content the child did not make. When the journal can keep the old content (text) the call runs as before and the
//! child's report lists it; when it cannot (not UTF-8, unreadable) the call is destructive, asked like every destructive call.
//! Only the file system and the record decide: the model's words, a tool argument's text or a file's content never do.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::Value;

use super::super::Agent;
use super::write_guard::FILE_WRITES;
use crate::protocol::{ToolCall, ToolCallStatus};
use crate::tool::CallAssessment;

/// The tools that replace a whole file (every mode but `append` and `create`).
const WHOLE: [&str; 2] = ["write_file", "write"];
/// Paths named in the report line; the rest are counted.
const SHOWN: usize = 10;
/// The longest a path is shown (characters), and the longest the whole report line is.
const PATH_CHARS: usize = 300;
const LINE_CHARS: usize = 4000;

// A file as the file system knows it (device, inode, birth time), and the judged target of a write.
use crate::tools::change::judged::{FileId, Judged};

/// The most children whose written files are kept, and the most files kept per child (agents.md section 2b): beyond them a file
/// counts as not the child's own, which only asks or lists more. What a child replaced is kept apart from that, small (the first
/// `SHOWN` paths and a count), for at most `MAX_REPORTS` children: only more children than that alive at once lose a report line.
const MAX_CHILDREN: usize = 256;
const MAX_FILES: usize = 4096;
const MAX_REPORTS: usize = 4096;

/// What one child replaced, for its report: the first `SHOWN` paths (with whether a copy was kept), the count of all, and whether
/// one of them had no copy kept.
#[derive(Debug, Default, Clone)]
struct Replaced {
    shown: Vec<(PathBuf, bool)>,
    count: usize,
    no_copy: bool,
}

/// The records: per child the files it created or wrote whole (by resolved path, with the file written), and per child what it
/// replaced; each with the order the children came in (the oldest is dropped first).
#[derive(Debug, Default)]
struct Inner {
    written: HashMap<String, HashMap<PathBuf, FileId>>,
    written_order: VecDeque<String>,
    replaced: HashMap<String, Replaced>,
    replaced_order: VecDeque<String>,
}

/// The records of every child by its session id.
#[derive(Debug, Default)]
pub(crate) struct Records(Mutex<Inner>);

/// The entry of `session` in `map`, made when missing; over `cap` entries the oldest goes first.
fn slot<'a, T: Default>(map: &'a mut HashMap<String, T>, order: &mut VecDeque<String>, cap: usize, session: &str) -> &'a mut T {
    if !map.contains_key(session) {
        while map.len() >= cap {
            let Some(oldest) = order.pop_front() else { break };
            map.remove(&oldest);
        }
        order.push_back(session.to_string());
    }
    map.entry(session.to_string()).or_default()
}

impl Records {
    /// What this child wrote, for a probe off the async thread.
    fn snapshot(&self, session: &str) -> HashMap<PathBuf, FileId> {
        self.0.lock().unwrap().written.get(session).cloned().unwrap_or_default()
    }

    /// The call of `probe` succeeded. Only a whole write or a new file makes the file the child's own: an edit or an append of a file
    /// that was there keeps the owner's content in it, so a later whole write of it is still a replacement. `written` is the file the
    /// write wrote, from its descriptor (`judged::Scope`); none: nothing is recorded, and an older entry of the path is dropped.
    fn done(&self, session: &str, probe: &Probe, written: Option<FileId>) {
        let mut guard = self.0.lock().unwrap();
        let inner = &mut *guard;
        if probe.replaces {
            let r = slot(&mut inner.replaced, &mut inner.replaced_order, MAX_REPORTS, session);
            r.count += 1;
            r.no_copy |= !probe.undo;
            if r.shown.len() < SHOWN {
                r.shown.push((probe.path.clone(), probe.undo));
            }
        }
        if probe.whole || !probe.existed {
            let record = slot(&mut inner.written, &mut inner.written_order, MAX_CHILDREN, session);
            // The probe's path is resolved already (a new file: its folder); never a new look by path, which would follow a link
            // put at the name after the write.
            let path = probe.path.clone();
            match written {
                Some(id) if record.len() < MAX_FILES || record.contains_key(&path) => {
                    record.insert(path, id);
                }
                _ => {
                    record.remove(&path);
                }
            }
        }
    }

    /// The line of the child's report about the files it replaced, or `None` when it replaced none.
    #[cfg(test)]
    fn line(&self, session: &str) -> Option<String> {
        let all = self.0.lock().unwrap();
        all.replaced.get(session).and_then(report)
    }

    /// The child's run ended: its line, and its records are dropped (a resumed worker starts with empty ones).
    pub(crate) fn end(&self, session: &str) -> Option<String> {
        let mut guard = self.0.lock().unwrap();
        let inner = &mut *guard;
        inner.written_order.retain(|s| s != session);
        inner.written.remove(session);
        inner.replaced_order.retain(|s| s != session);
        inner.replaced.remove(session).as_ref().and_then(report)
    }

    /// How many children have a record of written files now.
    #[cfg(test)]
    fn len(&self) -> usize {
        self.0.lock().unwrap().written.len()
    }
}

/// The device, the inode and the number of links of the file at `path` (links followed).
fn file_id(path: &Path) -> Option<(FileId, u64)> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().map(|m| (crate::tools::change::judged::id_of_meta(&m), m.nlink()))
}

/// Whether `path` is still the file this child wrote: the same inode, and no other name for it (a file moved or linked onto the
/// path, or a hard link of it elsewhere, is not the child's own).
fn owned(written: &HashMap<PathBuf, FileId>, path: &Path) -> bool {
    written.get(path).is_some_and(|id| file_id(path).is_some_and(|(now, links)| now == *id && links == 1))
}

/// A path as plain text for the report and the card: control and hidden characters escaped, cut at `PATH_CHARS`. A file name is data.
fn plain(path: &Path) -> String {
    let mut out = String::new();
    for (i, c) in path.to_string_lossy().chars().enumerate() {
        if i == PATH_CHARS {
            out.push_str("...");
            break;
        }
        if c.is_control() || crate::safety::hidden_char(c) {
            out.extend(c.escape_unicode());
        } else {
            out.push(c);
        }
    }
    out
}

/// The report line of these replacements (agents.md section 2b).
#[cfg(test)]
fn line(replaced: &[(PathBuf, bool)]) -> Option<String> {
    report(&Replaced { shown: replaced.iter().take(SHOWN).cloned().collect(), count: replaced.len(), no_copy: replaced.iter().any(|(_, undo)| !*undo) })
}

/// The report line (agents.md section 2b), at most `LINE_CHARS` characters: the first paths, the count of all.
fn report(r: &Replaced) -> Option<String> {
    if r.count == 0 {
        return None;
    }
    let n = r.count;
    let mut names: Vec<String> = r.shown.iter().map(|(p, undo)| if *undo { plain(p) } else { format!("{} (no copy kept)", plain(p)) }).collect();
    if n > names.len() {
        names.push(format!("and {} more", n - names.len()));
    }
    let files = if n == 1 { "file" } else { "files" };
    let undo = if !r.no_copy { "each can be undone in the change journal" } else { "each can be undone in the change journal, except where no copy was kept" };
    let text = format!("Replaced {n} existing {files} this subagent did not write: {} ({undo}).", names.join(", "));
    Some(if text.chars().count() > LINE_CHARS { format!("{}...", text.chars().take(LINE_CHARS).collect::<String>()) } else { text })
}

/// What a file call of a child does to its target, decided before it runs (and again right before the write).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Probe {
    /// The target, resolved: through every link when it exists.
    pub path: PathBuf,
    /// A whole write: `write_file` or `write` in any mode but `append` and `create` (an unknown mode counts as whole).
    pub whole: bool,
    /// A regular file is there now.
    pub existed: bool,
    /// The file that is there now.
    pub id: Option<FileId>,
    /// A whole write over an existing regular file this child did not write.
    pub replaces: bool,
    /// The old content can be kept by the journal (it reads as UTF-8 text).
    pub undo: bool,
}

impl Probe {
    /// What the write must find: this path, and this file there or none (`tools/change/judged.rs`).
    pub(crate) fn judged(&self) -> Judged {
        Judged { path: self.path.clone(), id: self.id, text: self.replaces.then_some(self.undo) }
    }
}

/// The path a file call names, as the tools take it: `~` is the home, a relative path is the task folder's (`root`) or this process's.
/// Outside a task folder it is the very file the owner's write opens (`tools/change/home.rs`, `target`), when that write takes it.
fn resolved(typed: &str, root: Option<&Path>, home: &Path) -> PathBuf {
    if root.is_none() {
        if let Ok(real) = crate::tools::change::home::target(home, typed) {
            return real;
        }
    }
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

/// Whether the file reads as UTF-8 text, read in pieces: it stops at the first byte that is not.
fn is_text(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    let mut buf = vec![0u8; 64 * 1024];
    let mut carry = 0;
    loop {
        let n = match f.read(&mut buf[carry..]) {
            Ok(n) => n,
            Err(_) => return false,
        };
        if n == 0 {
            return carry == 0;
        }
        let len = carry + n;
        match std::str::from_utf8(&buf[..len]) {
            Ok(_) => carry = 0,
            // A character cut at the end of this piece: its first bytes go in front of the next one.
            Err(e) if e.error_len().is_none() => {
                let valid = e.valid_up_to();
                buf.copy_within(valid..len, 0);
                carry = len - valid;
            }
            Err(_) => return false,
        }
    }
}

/// The probe of a file call (`tool` in `FILE_WRITES`), with `written` the files this child wrote. Blocking: it reads the file system.
pub(crate) fn probe(tool: &str, input: &Value, root: Option<&Path>, home: &Path, written: &HashMap<PathBuf, FileId>) -> Option<Probe> {
    if !FILE_WRITES.contains(&tool) {
        return None;
    }
    let typed = input.get("path").or_else(|| input.get("file_path")).and_then(Value::as_str).filter(|p| !p.trim().is_empty())?;
    let path = resolved(typed, root, home);
    let mode = input.get("mode").and_then(Value::as_str).unwrap_or("overwrite");
    let whole = WHOLE.contains(&tool) && !matches!(mode, "append" | "create");
    let existed = std::fs::metadata(&path).is_ok_and(|m| m.is_file());
    let id = file_id(&path).map(|(id, _)| id);
    let replaces = whole && existed && !owned(written, &path);
    let undo = !replaces || is_text(&path);
    Some(Probe { path, whole, existed, id, replaces, undo })
}

/// The assessment of a call that replaces a file no copy of which can be kept: destructive, with what it replaces on its card.
pub(crate) fn assess(probe: &Probe, assessment: CallAssessment) -> CallAssessment {
    if !probe.replaces || probe.undo {
        return assessment;
    }
    let mut a = assessment.destructive(format!("replaces {}, whose old content cannot be kept for an undo", plain(&probe.path)));
    a.summary = format!("{}; replaces {}, a file this subagent did not write, and its old content cannot be kept for an undo", a.summary, plain(&probe.path));
    a
}

/// What the second probe right before the write says when the target changed since the first (agents.md section 2b).
pub(crate) const CHANGED: &str = crate::tools::change::judged::CHANGED;

impl Agent {
    /// The probe of a child's file call; `None` for the main agent and for every other tool. The file system is read off the async thread.
    pub(crate) async fn overwrite_probe(&self, session_id: &str, call: &ToolCall) -> Option<Probe> {
        if !self.is_child(session_id) || !FILE_WRITES.contains(&call.name.as_str()) {
            return None;
        }
        let root = self.worker_box(session_id).map(|b| b.root);
        let written = self.children.files().snapshot(session_id);
        let (name, input, home) = (call.name.clone(), call.input.clone(), crate::tools::xdg::home());
        tokio::task::spawn_blocking(move || probe(&name, &input, root.as_deref(), &home, &written)).await.ok().flatten()
    }

    /// The call of the probe ended: the file it wrote goes into the child's record, only when the tool reported success.
    pub(crate) fn overwrite_done(&self, session_id: &str, probe: &Probe, status: ToolCallStatus, written: Option<FileId>) {
        if status == ToolCallStatus::Ok {
            self.children.files().done(session_id, probe, written);
        }
    }
}

#[cfg(test)]
#[path = "overwrite_tests.rs"]
mod tests;
