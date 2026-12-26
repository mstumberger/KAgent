//! The scan of the instruction files: the walk over the table, and the guarded read of one file (moved from instructions.rs).

use std::collections::HashSet;
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::Instant;

use kagent_core::platform::open_flags::{O_NOFOLLOW, O_NONBLOCK};

use super::super::core::TokenRedactor;
use super::super::instructions_prep::{description_of, hash_of, hex_of, name_of, prepare};
use super::{control, shown_path, tilde, Cand, Found, Note, Scan, Scope, Walk, MAX_FILE, MAX_LISTED, MAX_NOTES, MAX_PROJECTS, PROJECT, USER_CLAUDE, USER_CODEX};

/// Read the instruction files of `home` and of `projects` (canonical folders the owner made projects). `own` are KAgent's config and
/// data folders: nothing in them is read. A deadline already past, or passed on the way, lists nothing.
pub fn scan(home: &Path, projects: &[PathBuf], own: &[PathBuf], token: Option<&TokenRedactor>, deadline: Instant) -> Scan {
    let home = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    let own: Vec<PathBuf> = own.iter().map(|o| std::fs::canonicalize(o).unwrap_or_else(|_| o.clone())).collect();
    let mut w = Walk { home: &home, own, deadline, notes: Vec::new(), cands: Vec::new(), seen: HashSet::new(), more: 0 };
    let timed_out = |w: &Walk| Scan { notes: vec![Note { path: tilde(w.home, w.home), reason: "the look took too long: nothing is listed".into() }], found: Vec::new() };
    if w.late() {
        return timed_out(&w);
    }
    for (dir, rows) in [(".claude", &USER_CLAUDE), (".codex", &USER_CODEX)] {
        let base = home.join(dir);
        match std::fs::symlink_metadata(&base) {
            Ok(m) if m.file_type().is_symlink() => w.note(&base, "is a link: not followed"),
            Ok(m) if m.is_dir() => w.rows(rows, &base, &base, &Scope::User),
            _ => {}
        }
    }
    let mut left = 0;
    for (i, p) in projects.iter().enumerate() {
        if i >= MAX_PROJECTS {
            left += 1;
            continue;
        }
        let canon = std::fs::canonicalize(p).unwrap_or_else(|_| p.clone());
        if control(&canon) {
            w.note(&canon, "the path holds a control character");
        } else if w.inside_own(&canon) {
            w.note(&canon, "KAgent's own folder");
        } else if canon.is_dir() {
            w.rows(&PROJECT, &canon, &canon, &Scope::Project(canon.clone()));
        }
    }
    if left > 0 {
        w.notes.push(Note { path: "projects".into(), reason: format!("{left} project folders not read (over {MAX_PROJECTS})") });
    }
    if w.late() {
        return timed_out(&w);
    }
    let cands = std::mem::take(&mut w.cands);
    let mut out = Scan::default();
    let total = cands.len();
    for (i, c) in cands.into_iter().enumerate() {
        if w.late() {
            return timed_out(&w);
        }
        if out.found.len() >= MAX_LISTED {
            w.notes.push(Note { path: "files".into(), reason: format!("{} files not listed (over {MAX_LISTED} in all)", total - i) });
            break;
        }
        match read_one(&w, &c, token) {
            Ok(Some(f)) => out.found.push(f),
            Ok(None) => {}
            Err(reason) => w.note(&c.path, &reason),
        }
    }
    if w.more > 0 {
        let reason = format!("{} more notes not listed (over {MAX_NOTES})", w.more);
        w.notes.push(Note { path: "notes".into(), reason });
    }
    out.notes = w.notes;
    out
}

/// One file: the checks on the path, one open without following a link, the checks again on the opened handle, the read, `prepare`.
/// `Ok(None)` for a file that is not there; `Err` is why it is not offered.
pub(super) fn read_one(w: &Walk, c: &Cand, token: Option<&TokenRedactor>) -> Result<Option<Found>, String> {
    let path = &c.path;
    if control(path) {
        return Err("the path holds a control character".into());
    }
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot be read ({})", e.kind())),
    };
    if meta.file_type().is_symlink() {
        return Err("is a link: not followed".into());
    }
    if !meta.is_file() {
        return Err("is not a regular file".into());
    }
    if meta.len() > MAX_FILE {
        return Err("file over 64 KiB".into());
    }
    let canon = std::fs::canonicalize(path).map_err(|e| format!("cannot be read ({})", e.kind()))?;
    let parent = canon.parent().unwrap_or(&canon);
    if !parent.starts_with(&c.root) || w.inside_own(&canon) {
        return Err(if w.inside_own(&canon) { "KAgent's own folder".into() } else { "outside the folder".into() });
    }
    #[cfg(test)]
    super::super::instructions_hook::run(path);
    let file = std::fs::OpenOptions::new().read(true).custom_flags(O_NOFOLLOW | O_NONBLOCK).open(path).map_err(|e| format!("cannot be read ({})", e.kind()))?;
    // The opened handle is checked again: a swap between the check and the open is caught here. A parent folder swapped for a link
    // after the checks above is followed by the open (`O_NOFOLLOW` guards the last name only), so the root and KAgent's own folders are
    // judged again on where the HANDLE really is, and a file with another name for it (a hard link) is refused.
    let opened = file.metadata().map_err(|e| format!("cannot be read ({})", e.kind()))?;
    let real = kagent_core::sandbox::confine::real_of(&file)?;
    if w.inside_own(&real) {
        return Err("KAgent's own folder".into());
    }
    if !real.parent().is_some_and(|p| p.starts_with(&c.root)) {
        return Err("outside the folder".into());
    }
    if opened.nlink() > 1 {
        return Err("has more than one hard link".into());
    }
    if !opened.is_file() {
        return Err("is not a regular file".into());
    }
    if opened.len() > MAX_FILE {
        return Err("file over 64 KiB".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut bytes).map_err(|e| format!("cannot be read ({})", e.kind()))?;
    if bytes.len() as u64 > MAX_FILE {
        return Err("file over 64 KiB".into());
    }
    let hash = hash_of(&bytes);
    let shown = shown_path(&canon, w.home);
    let label = c.row.agent.label();
    let stem = c.row.rules.map(|ending| {
        let n = canon.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        n.strip_suffix(ending).unwrap_or(&n).to_string()
    });
    let scope_word = match &c.scope {
        Scope::User => "user".to_string(),
        Scope::Project(p) => p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "root".into()),
    };
    let name = name_of(c.row.kind, stem.as_deref(), &scope_word, &canon.to_string_lossy(), &hash);
    let (prepared, refusal) = match prepare(&bytes, label, &shown, crate::memory::today(), token) {
        Ok(p) => (Some(p), None),
        Err(why) => (None, Some(why)),
    };
    Ok(Some(Found {
        key: hex_of(&canon.to_string_lossy(), 16),
        agent: c.row.agent,
        kind: c.row.kind,
        scope: c.scope.clone(),
        description: description_of(label, &shown),
        size: bytes.len() as u64,
        path: canon,
        shown,
        hash,
        name,
        prepared,
        refusal,
    }))
}
