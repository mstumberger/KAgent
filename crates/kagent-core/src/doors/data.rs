//! KAgent's own data through the file tools (routes.md section 12.12.4): its folders hold every project's conversations, tickets,
//! runs, memories, the journal and the audit. A file of one conversation is that conversation's content; anything else of them (or a
//! search that would go into them) is given only where every ruled project allows the turn.

use std::path::{Component, Path, PathBuf};

use crate::content_rule::{ContentRules, TurnScope};

/// The paths a file tool's call reads: `path` (with `~`), `image.file` for `read_text`; for `search_files` none is the home folder.
/// `own`: the folder of a boxed worker, which a relative path starts from and which its search without a path reads. `read_text` knows no
/// box: it trims the path and opens it as the daemon does, and is judged the same way.
pub fn paths_of(tool: &str, input: &serde_json::Value, own: Option<&Path>) -> Vec<String> {
    // `read_text` names its file as `image.file`; an empty one reads nothing.
    let path = if tool == "read_text" { input.pointer("/image/file") } else { input.get("path") };
    let path = path.and_then(serde_json::Value::as_str).filter(|p| !p.trim().is_empty());
    let (path, own) = if tool == "read_text" { (path.map(str::trim), None) } else { (path, own) };
    match (tool, path) {
        (_, Some(p)) => {
            let p = crate::tools::files::expand(p);
            vec![own.map_or_else(|| p.clone(), |own| own.join(&p).display().to_string())]
        }
        ("search_files", None) => vec![own.map_or_else(|| crate::tools::files::expand("~"), |own| own.display().to_string())],
        _ => Vec::new(),
    }
}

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

/// The real place of `path`: links resolved when it exists (or its folder does), else `.` and `..` taken out.
fn real(path: &Path) -> PathBuf {
    if let Ok(p) = std::fs::canonicalize(path) {
        return p;
    }
    match (path.parent().and_then(|p| std::fs::canonicalize(p).ok()), path.file_name()) {
        (Some(parent), Some(name)) => parent.join(name),
        _ => lexical(path),
    }
}

/// The session a path under `<sessions>` belongs to: `<id>.jsonl`, `<id>.meta.json` or anything in `<id>/`.
fn session_of(rel: &Path) -> Option<String> {
    let first = rel.components().next()?.as_os_str().to_str()?;
    let id = first.strip_suffix(".meta.json").or_else(|| first.strip_suffix(".jsonl")).unwrap_or(first);
    (!id.is_empty()).then(|| id.to_string())
}

/// Whether a search from `top` would go into `inner` (a folder under it): always without `rg`; with it only when no folder on the way
/// is hidden (rg leaves hidden folders out).
fn search_enters(top: &Path, inner: &Path, rg: bool) -> bool {
    let Ok(rest) = inner.strip_prefix(top) else { return false };
    !rg || !rest.components().any(|c| c.as_os_str().to_str().is_some_and(|n| n.starts_with('.')))
}

/// Where the exports of runs are written (workflows.md section 33.1): KAgent's data too, though outside `<data>`.
pub const EXPORTS: &str = "~/Documents/KAgent/runs";

/// Why the call may not read `path` (`None`: it may): `dirs` are KAgent's `(<config>, <data>)`, `search` says the call descends.
pub fn refusal(rules: &ContentRules, scope: Option<&TurnScope>, dirs: &(PathBuf, PathBuf), path: &str, search: bool, rg: bool) -> Option<String> {
    refusal_with(rules, scope, dirs, Path::new(&crate::tools::files::expand(EXPORTS)), path, search, rg)
}

/// `refusal` with the folder of the exports.
pub(super) fn refusal_with(rules: &ContentRules, scope: Option<&TurnScope>, dirs: &(PathBuf, PathBuf), exports: &Path, path: &str, search: bool, rg: bool) -> Option<String> {
    // Only a path in the exports: a search from above runs and leaves the folder out (`tools::files`).
    let to_exports = real(Path::new(path)).starts_with(real(exports));
    let (config, data) = (real(&dirs.0), real(&dirs.1));
    let at = real(Path::new(path));
    let sessions = data.join("sessions");
    let allowed = if let Some(id) = at.strip_prefix(&sessions).ok().and_then(session_of) {
        match rules.project_of_session(&id) {
            Ok(project) => rules.may_receive(scope, project.as_deref()),
            Err(crate::content_rule::Untold) => rules.may_receive_all(scope),
        }
    } else if to_exports || at.starts_with(&data) || at.starts_with(&config) || (search && (search_enters(&at, &data, rg) || search_enters(&at, &config, rg))) {
        rules.may_receive_all(scope)
    } else {
        true
    };
    (!allowed).then(|| format!("not executed: {path} is KAgent's own data and holds the content of projects under a rule, which is not given to this conversation; the owner reads it on KAgent's pages"))
}
