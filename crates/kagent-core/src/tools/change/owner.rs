//! `write_file`, `write` and `edit_file` on a home path (tools.md section 4; security work): the path is resolved once
//! (`home::target`), the file is opened once (`home::Opened`), the old content is read from that open file and the same open file is
//! cut and written. A judgment of the call (agents.md section 2b, `judged.rs`) is checked on that open. The undo names the resolved
//! home folder as its `root` (tools.md section 8), so it stays inside it.

use std::path::Path;

use serde_json::json;

use super::home::{self, Stop};
use super::judged::{self, Judged, CHANGED};
use super::{backup_file, changed_on_disk, replacement_diff};
use crate::tool::{ResultKind, ToolContext, ToolOutput};
use crate::tools::privop::record_user;

/// The answer when the file is not the judged one, or changed after the open: nothing was written.
fn changed() -> ToolOutput {
    ToolOutput { content: CHANGED.into(), is_error: true, kind: ResultKind::NotDone }
}

/// The answer of a stopped write: `not_done` when the file changed, the unknown outcome when the name moved during the write
/// (`path`), else the error with `what` ("not written", "not edited").
fn stopped(stop: Stop, what: &str, path: &Path) -> ToolOutput {
    match stop {
        Stop::Changed => changed(),
        Stop::Moved => judged::moved(path),
        Stop::Failed(why) => ToolOutput::error(format!("{what}: {why}")),
    }
}

/// The owner's write under `home`: the resolved file is judged and written, and the journal names it (tools.md section 4).
pub(crate) async fn write_home(ctx: &ToolContext, home: &Path, path_s: &str, content: &str, mode: &str, judged: Option<Judged>) -> anyhow::Result<ToolOutput> {
    let path = match home::target(home, path_s) {
        Ok(p) => p,
        Err(home::Refused::Link(why)) => return Ok(ToolOutput::error(why)),
        Err(home::Refused::Outside) => return Ok(ToolOutput::error(format!("{path_s} is not inside your home directory (or its folder does not exist). System files: use edit_file on an allowed kagent-* config path."))),
    };
    if mode != "create" && super::super::seen::stale(&ctx.session_id, &path.display().to_string()) {
        return Ok(changed_on_disk(&path.display().to_string()));
    }
    let judged_text = judged.as_ref().and_then(|j| j.text);
    let opened = match home::open_async(path.clone(), judged).await {
        Ok(o) => o,
        Err(stop) => return Ok(stopped(stop, "not written", &path)),
    };
    let (opened, prev) = match home::text_async(opened).await {
        Ok(x) => x,
        Err(stop) => return Ok(stopped(stop, "not written", &path)),
    };
    // Whether the file is there is the open, not a read as text: append or create never replaces a file that is not text.
    let exists = opened.exists();
    let prev = prev.and_then(Result::ok);
    // Judged text (a copy kept, no card), not text now: rewritten in place since the judgment (agents.md section 2b).
    if judged_text == Some(true) && exists && prev.is_none() {
        return Ok(changed());
    }
    if mode == "create" && exists {
        return Ok(ToolOutput::error(format!("{} already exists (mode create)", path.display())));
    }
    if mode == "append" && exists && prev.is_none() {
        return Ok(ToolOutput::error(format!("{} is not UTF-8 text: append would replace it; nothing was written", path.display())));
    }
    let backup = match &prev {
        Some(p) => Some(backup_file(ctx, p)?),
        None => None,
    };
    let new_content = match (mode, &prev) {
        ("append", Some(p)) => format!("{p}{content}"),
        _ => content.to_string(),
    };
    match home::write_opened(opened, new_content.clone(), ctx.cancel.clone()).await {
        Ok(id) => judged::wrote(id),
        Err(stop) => return Ok(stopped(stop, "not written", &path)),
    }
    super::super::seen::remember(&ctx.session_id, &path.display().to_string());
    // `root`: the undo stays inside the resolved home folder (tools.md section 8, `undo_change`). A file that was there but is not
    // text has no copy: no undo at all, never one that would remove the file as if the write had created it.
    let no_copy = exists && prev.is_none();
    let undo = (!no_copy).then(|| json!({"kind": "user", "action": "restore_file", "path": path, "backup": backup, "root": home.canonicalize().ok()}));
    // The text that was written, for the diff view (diff.md section 3).
    let after_backup = backup_file(ctx, &new_content)?;
    let mut out = record_user(ctx, "write_file", &format!("{mode} {}", path.display()), json!({"kind": "user", "action": "write_file", "path": path, "bytes": new_content.len(), "afterBackup": after_backup}), true, undo, prev.map(|p| format!("{} bytes", p.len())), Some(format!("{} bytes", new_content.len())), "")?;
    if no_copy {
        out.content.push_str("\nNo copy of the old content was kept (it is not UTF-8 text), so this change cannot be undone.");
    }
    Ok(out)
}

/// The owner's edit of a home path: resolved once, read and written through one open file (tools.md section 4).
pub(crate) async fn edit_home(ctx: &ToolContext, home: &Path, path: &str, old: &str, new: &str, judged: Option<Judged>) -> anyhow::Result<ToolOutput> {
    let p = match home::target(home, path) {
        Ok(p) => p,
        Err(home::Refused::Link(why)) => return Ok(ToolOutput::error(why)),
        Err(home::Refused::Outside) => return Ok(ToolOutput::error(format!("{path} is neither in $HOME nor an allowed kagent-* system config path"))),
    };
    let opened = match home::open_async(p.clone(), judged).await {
        Ok(o) => o,
        Err(stop) => return Ok(stopped(stop, "not edited", &p)),
    };
    let content = match home::text_async(opened).await {
        Ok((o, Some(Ok(c)))) => (o, c),
        Ok((_, None)) => return Ok(ToolOutput::error(format!("{}: not found", p.display()))),
        Ok((_, Some(Err(e)))) => return Ok(ToolOutput::error(format!("{}: {e}", p.display()))),
        Err(stop) => return Ok(stopped(stop, "not edited", &p)),
    };
    let (opened, content) = content;
    if super::super::seen::stale(&ctx.session_id, &p.display().to_string()) {
        return Ok(changed_on_disk(path));
    }
    let count = content.matches(old).count();
    if count != 1 {
        return Ok(ToolOutput::error(format!("`old` occurs {count} times in {path}; it must occur exactly once. Include more surrounding text.")));
    }
    let updated = content.replacen(old, new, 1);
    let diff = replacement_diff(&content, old, new);
    let backup = backup_file(ctx, &content)?;
    match home::write_opened(opened, updated.clone(), ctx.cancel.clone()).await {
        Ok(id) => judged::wrote(id),
        Err(stop) => return Ok(stopped(stop, "not edited", &p)),
    }
    super::super::seen::remember(&ctx.session_id, &p.display().to_string());
    // `root`: the undo stays inside the resolved home folder (tools.md section 8, `undo_change`).
    let undo = json!({"kind": "user", "action": "restore_file", "path": p, "backup": backup, "root": home.canonicalize().ok()});
    let after_backup = backup_file(ctx, &updated)?;
    record_user(ctx, "edit_file", &format!("edit {}", p.display()), json!({"kind": "user", "action": "edit_file", "path": p, "afterBackup": after_backup}), true, Some(undo), None, None, &diff)
}
