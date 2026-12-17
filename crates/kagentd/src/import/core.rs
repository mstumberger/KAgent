//! The import itself (import.md section 4): the sessions of a source, one step each, written once and never twice. Synchronous and
//! streamed: the caller runs it on a blocking thread and gets a result per session.

use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use kagent_core::session::{ImportedFrom, SessionMeta, SessionOrigin};
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::build::{Builder, Built, LIMITS};
use super::model::{unknown_format, Entry, Source, Summary};
use super::sources::Sources;
use super::{claude, copilot, redact, zcode};

pub type TokenRedactor = Arc<dyn Fn(&str) -> String + Send + Sync>;

/// What an import runs against.
pub struct Env {
    pub sources: Sources,
    /// `<data>/sessions`: made only when something is written.
    pub sessions: PathBuf,
    /// The folders that are KAgent's projects (canonical).
    pub projects: Vec<PathBuf>,
    /// KAgent's own `<config>` and `<data>`: never a project made by an import.
    pub own: Vec<PathBuf>,
    /// The daemon's own redactor (its token), after the secrets of `redact.rs`.
    pub token: Option<TokenRedactor>,
}

#[derive(Debug, Clone)]
pub struct Request {
    pub source: Source,
    /// Sessions older than this are left (the time of their last change).
    pub since: Option<DateTime<Utc>>,
    /// The keys of the folders chosen (`ProjectScan::key`); empty: every folder.
    pub projects: Vec<String>,
    pub dry_run: bool,
    pub create_projects: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Imported,
    Updated,
    Skipped,
    Failed,
}

pub const R_UNCHANGED: &str = "unchanged";
pub const R_EMPTY: &str = "empty";
pub const R_SUBAGENT: &str = "subagent";
pub const R_OLD: &str = "older than the period";
pub const R_NOT_CHOSEN: &str = "not in the chosen folders";
/// The reasons that only say a filter left the session out.
pub const FILTERED: [&str; 3] = [R_OLD, R_NOT_CHOSEN, R_SUBAGENT];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionResult {
    pub source: &'static str,
    pub source_id: String,
    pub title: String,
    pub folder: Option<String>,
    pub status: Status,
    pub reason: String,
    pub messages: usize,
    pub bad_lines: usize,
    pub cut_messages: usize,
    /// The conversation in KAgent (also for a dry run: the one it would be).
    pub session_id: String,
    /// The KAgent project the conversation is in, when it is in one.
    pub project: Option<String>,
}

/// What a source says about a session before it is read.
pub struct Candidate {
    pub id: String,
    pub key: String,
    pub title: String,
    pub updated: DateTime<Utc>,
    pub subagent: bool,
    /// Why the session is not read at all (a link, a file over the limit): it is a skipped result with this reason.
    pub problem: Option<&'static str>,
    locator: Locator,
}

impl Candidate {
    /// The size of a file session (a database row has none of its own).
    pub fn size(&self) -> u64 {
        match &self.locator {
            Locator::File(_, size) | Locator::Copilot(_, size, _) => *size,
            Locator::Row(_) => 0,
        }
    }
}

enum Locator {
    File(PathBuf, u64),
    /// `events.jsonl` of a Copilot session folder, its size, and what `workspace.yaml` says.
    Copilot(PathBuf, u64, copilot::Meta),
    Row(zcode::ZSession),
}

/// `imp-<source>-<24 hex of sha256(source id)>`: the key of an import.
pub fn session_id(source: Source, source_id: &str) -> String {
    let digest: String = Sha256::digest(source_id.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    format!("imp-{}-{}", source.id(), &digest[..24])
}

/// How Claude Code names the folder of a session: everything but letters, digits and `-` is `-`.
pub fn claude_key(folder: &str) -> String {
    folder.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' }).collect()
}

fn mtime(meta: &std::fs::Metadata) -> DateTime<Utc> {
    meta.modified().ok().map(DateTime::<Utc>::from).unwrap_or_default()
}

/// The sessions of a source, without reading any of them (names, sizes and times; one query for ZCode).
pub fn candidates(env: &Env, source: Source) -> Result<Vec<Candidate>, String> {
    match source {
        Source::Claude => {
            let root = &env.sources.claude;
            let dirs = std::fs::read_dir(root).map_err(|_| format!("{} is not there", root.display()))?;
            let mut out = Vec::new();
            for dir in dirs.flatten().filter(|d| d.path().is_dir()) {
                let key = dir.file_name().to_string_lossy().to_string();
                let Ok(files) = std::fs::read_dir(dir.path()) else { continue };
                for file in files.flatten() {
                    let path = file.path();
                    let Some(stem) = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".jsonl")).map(str::to_string) else { continue };
                    let Ok(meta) = file.metadata() else { continue };
                    if !meta.is_file() {
                        continue;
                    }
                    out.push(Candidate { problem: None, subagent: stem.starts_with("agent-"), title: stem.clone(), id: stem, key: key.clone(), updated: mtime(&meta), locator: Locator::File(path, meta.len()) });
                }
            }
            out.sort_by(|a, b| b.updated.cmp(&a.updated).then(a.id.cmp(&b.id)));
            Ok(out)
        }
        Source::Zcode => {
            let conn = zcode::open(&env.sources.zcode)?;
            Ok(zcode::sessions(&conn)?
                .into_iter()
                .filter(|s| !s.deleted)
                .map(|s| Candidate { problem: None, id: s.id.clone(), key: s.directory.clone(), title: s.title.clone(), updated: zcode::time_ms(s.updated).unwrap_or_default(), subagent: s.subagent, locator: Locator::Row(s) })
                .collect())
        }
        Source::Copilot => copilot_candidates(&env.sources.copilot),
    }
}

/// The session folders of Copilot CLI: a folder (never a link) with an `events.jsonl` (never a link, at most 1 GiB), read without opening
/// a session. A folder that is a link, or a file that is not usable, is a candidate with the reason it will be skipped for.
fn copilot_candidates(root: &Path) -> Result<Vec<Candidate>, String> {
    let dirs = std::fs::read_dir(root).map_err(|_| format!("{} is not there", root.display()))?;
    let mut out = Vec::new();
    for dir in dirs.flatten() {
        let path = dir.path();
        let id = dir.file_name().to_string_lossy().to_string();
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        let events = path.join("events.jsonl");
        let bad = |why: &'static str| Candidate { problem: Some(why), subagent: false, title: id.clone(), id: id.clone(), key: String::new(), updated: DateTime::<Utc>::default(), locator: Locator::Copilot(events.clone(), 0, copilot::Meta::default()) };
        if meta.file_type().is_symlink() {
            out.push(bad(copilot::R_LINK));
            continue;
        }
        if !meta.is_dir() || std::fs::symlink_metadata(&events).is_err() {
            continue;
        }
        let ws = copilot::read_meta(&path);
        let (size, problem) = match copilot::check_file(&events) {
            Ok(n) => (n, None),
            Err(why) => (0, Some(why)),
        };
        let updated = std::fs::symlink_metadata(&events).map(|m| mtime(&m)).unwrap_or_default();
        out.push(Candidate { problem, subagent: false, title: ws.name.clone().unwrap_or_else(|| id.clone()), key: ws.cwd.clone().unwrap_or_default(), id, updated, locator: Locator::Copilot(events, size, ws) });
    }
    out.sort_by(|a, b| b.updated.cmp(&a.updated).then(a.id.cmp(&b.id)));
    Ok(out)
}

fn read_meta(path: &Path) -> Option<SessionMeta> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    kagent_core::atomic::write(path, data)
}

/// The KAgent project of a folder, and a note when there is none.
pub fn project_of(env: &Env, folder: Option<&str>, create: bool) -> (Option<String>, &'static str) {
    let Some(folder) = folder.filter(|f| !f.is_empty()) else { return (None, "the source has no folder for it") };
    // A folder named by another tool's file is read as an absolute path or not at all: never against the folder the daemon runs in, and
    // never with `..` in it. A link is resolved below: the project it leads to is the one the session belongs to.
    let given = Path::new(folder);
    if !given.is_absolute() || given.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return (None, "the folder is not a plain absolute path");
    }
    let Ok(canon) = std::fs::canonicalize(folder).and_then(|p| if p.is_dir() { Ok(p) } else { Err(std::io::ErrorKind::NotFound.into()) }) else { return (None, "folder not found on this machine") };
    if env.projects.contains(&canon) {
        return (Some(canon.to_string_lossy().to_string()), "");
    }
    if env.own.iter().any(|own| canon.starts_with(own)) {
        return (None, "KAgent's own folder");
    }
    if create {
        (Some(canon.to_string_lossy().to_string()), "")
    } else {
        (None, "not a project")
    }
}

struct Parsed {
    built: Built,
    summary: Summary,
}

/// Read one session into `out` (a file, or nothing for a dry run).
fn read_into(env: &Env, source: Source, locator: &Locator, out: &mut dyn Write) -> Result<Parsed, String> {
    let token = env.token.clone();
    let redact_all = move |t: &str| {
        let t = redact::secrets(t);
        match &token {
            Some(f) => f(&t),
            None => t,
        }
    };
    let mut builder = Builder::new(out, source.id(), &redact_all, LIMITS);
    let mut write_error: Option<std::io::Error> = None;
    let mut sink = |e: Entry| {
        if write_error.is_none() {
            if let Err(err) = builder.push(e) {
                write_error = Some(err);
            }
        }
    };
    let summary = match locator {
        Locator::File(path, _) => {
            let file = File::open(path).map_err(|e| format!("cannot read the file: {e}"))?;
            claude::parse_claude(BufReader::with_capacity(256 * 1024, file), &mut sink)
        }
        Locator::Copilot(path, _, meta) => {
            // Never more than the limit, whatever the file has grown to since it was looked at.
            let reader = copilot::open_bounded(path, copilot::MAX_FILE).map_err(|e| format!("cannot read the file: {e}"))?;
            copilot::parse_copilot(reader, meta, &mut sink)
        }
        Locator::Row(session) => {
            let conn = zcode::open(&env.sources.zcode)?;
            zcode::read_session(&conn, session, &mut sink)?
        }
    };
    if let Some(e) = write_error {
        return Err(format!("cannot write: {e}"));
    }
    let built = builder.finish().map_err(|e| format!("cannot write: {e}"))?;
    Ok(Parsed { built, summary })
}

fn stamp_of(env: &Env, c: &Candidate) -> Result<String, String> {
    match &c.locator {
        Locator::File(_, size) | Locator::Copilot(_, size, _) => Ok(format!("{size}:{}", c.updated.timestamp_millis())),
        Locator::Row(s) => {
            let conn = zcode::open(&env.sources.zcode)?;
            Ok(format!("{}:{}", s.updated, zcode::message_count(&conn, &s.id)?))
        }
    }
}

fn result(source: Source, c: &Candidate, status: Status, reason: &str) -> SessionResult {
    SessionResult { source: source.id(), source_id: c.id.clone(), title: c.title.clone(), folder: None, status, reason: reason.to_string(), messages: 0, bad_lines: 0, cut_messages: 0, session_id: session_id(source, &c.id), project: None }
}

/// One session, start to end. Never panics on the data; a failure is a result.
fn import_one(env: &Env, req: &Request, c: &Candidate) -> SessionResult {
    let source = req.source;
    let mut r = result(source, c, Status::Skipped, "");
    if let Some(why) = c.problem {
        r.reason = why.into();
        return r;
    }
    if c.subagent {
        r.reason = R_SUBAGENT.into();
        return r;
    }
    if req.since.is_some_and(|since| c.updated < since) {
        r.reason = R_OLD.into();
        return r;
    }
    if !req.projects.is_empty() && !req.projects.contains(&c.key) {
        r.reason = R_NOT_CHOSEN.into();
        return r;
    }
    let fail = |mut r: SessionResult, why: String| {
        r.status = Status::Failed;
        r.reason = why;
        r
    };
    let stamp = match stamp_of(env, c) {
        Ok(s) => s,
        Err(e) => return fail(r, e),
    };
    let (log_path, meta_path) = (env.sessions.join(format!("{}.jsonl", r.session_id)), env.sessions.join(format!("{}.meta.json", r.session_id)));
    let existing = read_meta(&meta_path).filter(|m| m.imported.is_some());
    if existing.as_ref().and_then(|m| m.imported.as_ref()).is_some_and(|i| i.stamp == stamp) {
        r.reason = R_UNCHANGED.into();
        r.messages = existing.as_ref().and_then(|m| m.imported.as_ref()).map_or(0, |i| i.messages);
        return r;
    }
    // Read it: into a temporary file beside the session, or nowhere for a dry run.
    let tmp = env.sessions.join(format!("{}.jsonl.import", r.session_id));
    let parsed = if req.dry_run {
        read_into(env, source, &c.locator, &mut std::io::sink())
    } else {
        if let Err(e) = std::fs::create_dir_all(&env.sessions) {
            return fail(r, format!("cannot write: {e}"));
        }
        match File::create(&tmp) {
            Ok(f) => {
                let mut w = BufWriter::new(f);
                read_into(env, source, &c.locator, &mut w)
            }
            Err(e) => Err(format!("cannot write: {e}")),
        }
    };
    let cleanup = |tmp: &Path| {
        let _ = std::fs::remove_file(tmp);
    };
    let Parsed { built, summary } = match parsed {
        Ok(p) => p,
        Err(e) => {
            cleanup(&tmp);
            return fail(r, e);
        }
    };
    r.bad_lines = summary.bad_lines;
    r.cut_messages = built.cut_messages;
    r.messages = built.messages;
    if !summary.recognized && summary.lines > 0 {
        cleanup(&tmp);
        r.reason = unknown_format(source);
        return r;
    }
    if built.messages == 0 {
        cleanup(&tmp);
        r.reason = if summary.subagent { R_SUBAGENT } else { R_EMPTY }.into();
        return r;
    }
    let folder = summary.folder.clone();
    let (project, _note) = project_of(env, folder.as_deref(), req.create_projects);
    r.folder = folder;
    r.project = project.clone();
    let title = summary.title.clone().or(built.first_user.clone()).unwrap_or_else(|| "Imported session".into());
    r.title = title.clone();
    let old = existing.as_ref().and_then(|m| m.imported.clone());
    if let Some(old) = old.as_ref().filter(|o| o.hash == built.hash) {
        // The same text again: only the stamp moves.
        cleanup(&tmp);
        if !req.dry_run {
            if let Some(mut meta) = existing.clone() {
                if let Some(i) = meta.imported.as_mut() {
                    i.stamp = stamp;
                }
                let _ = write_atomic(&meta_path, &serde_json::to_vec_pretty(&meta).unwrap_or_default());
            }
        }
        r.messages = old.messages;
        r.reason = R_UNCHANGED.into();
        return r;
    }
    r.status = if existing.is_some() { Status::Updated } else { Status::Imported };
    if req.dry_run {
        return r;
    }
    // What the owner said after the import stays after it.
    let mut tail: Vec<u8> = Vec::new();
    if let (Some(old), true) = (old.as_ref(), log_path.exists()) {
        if let Ok(f) = File::open(&log_path) {
            for line in BufReader::new(f).lines().map_while(Result::ok).filter(|l| !l.trim().is_empty()).skip(old.messages) {
                tail.extend_from_slice(line.as_bytes());
                tail.push(b'\n');
            }
        }
    }
    let tail_messages = tail.iter().filter(|b| **b == b'\n').count();
    if let Err(e) = std::fs::OpenOptions::new().append(true).open(&tmp).and_then(|mut f| f.write_all(&tail)).and_then(|_| std::fs::rename(&tmp, &log_path)) {
        cleanup(&tmp);
        return fail(r, format!("cannot write: {e}"));
    }
    let now = Utc::now();
    let updated = summary.updated.unwrap_or(c.updated);
    let mut meta = existing.clone().unwrap_or_else(|| {
        let mut m = SessionMeta::new(r.session_id.clone(), &title, SessionOrigin::Chat, None, summary.started.unwrap_or(updated));
        m.updated_at = updated;
        m.renamed = true;
        m
    });
    if existing.is_some() {
        if !meta.renamed {
            meta.title = title;
        }
        if tail_messages == 0 {
            meta.updated_at = updated;
        }
        if meta.project.is_none() {
            meta.project = project;
        }
        if old.as_ref().is_some_and(|o| o.messages != built.messages) {
            // The indexes of a summary moved with the import.
            meta.summary = None;
            meta.summary_upto = None;
        }
    } else {
        meta.project = project;
    }
    meta.message_count = built.messages + tail_messages;
    meta.imported = Some(ImportedFrom { source: source.id().into(), source_id: c.id.clone(), label: source.label().into(), stamp, hash: built.hash, imported_at: now, messages: built.messages });
    if let Err(e) = write_atomic(&meta_path, &serde_json::to_vec_pretty(&meta).unwrap_or_default()) {
        return fail(r, format!("cannot write: {e}"));
    }
    r
}

/// Import the sessions of a source. `progress` gets each result as it is made, with how many are done of how many.
pub fn run(env: &Env, req: &Request, progress: &mut dyn FnMut(usize, usize, &SessionResult)) -> Result<Vec<SessionResult>, String> {
    let list = candidates(env, req.source)?;
    let total = list.len();
    let mut out = Vec::with_capacity(total);
    for (i, c) in list.iter().enumerate() {
        let r = import_one(env, req, c);
        progress(i + 1, total, &r);
        out.push(r);
    }
    Ok(out)
}
