//! Finding the sessions of a source: the candidates, the id of an import, the folder's project and two file helpers (moved from core.rs).

use std::path::Path;

use chrono::{DateTime, Utc};
use kagent_core::session::SessionMeta;
use sha2::{Digest, Sha256};

use super::super::model::Source;
use super::super::{copilot, zcode};
use super::{Candidate, Env, Locator};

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

pub(super) fn read_meta(path: &Path) -> Option<SessionMeta> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

pub(super) fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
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
