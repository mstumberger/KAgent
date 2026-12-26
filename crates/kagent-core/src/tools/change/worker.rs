//! `write_file`, `write` and `edit_file` of a workflow worker (workflows.md section 29.6, security work): only inside its task's folder,
//! through `sandbox::confine` (no `..`, no symlink anywhere, no hard link, not `.git` or `.kagent`, a folder swapped meanwhile leads
//! nowhere), never a system file of the root helper. The journal, the undo and the stale-file check are the same as the owner's.

use serde_json::json;

use super::home::STOPPED;
use super::judged::{self, Judged, CHANGED, MOVED};
use super::{backup_file, changed_on_disk, replacement_diff};
use crate::sandbox::confine;
use crate::sandbox::worker::WorkerBox;
use crate::tool::{ToolContext, ToolOutput};
use crate::tools::privop::record_user;

/// A worker's write of `content` to `typed` (`mode`: overwrite, append or create).
pub(super) async fn write(ctx: &ToolContext, wbox: &WorkerBox, typed: &str, content: &str, mode: &str, judged: Option<Judged>) -> anyhow::Result<ToolOutput> {
    let rel = match confine::relative(&wbox.root, typed, &crate::tools::xdg::home()) {
        Ok(r) => r,
        Err(why) => return Ok(ToolOutput::error(format!("not written: {why}"))),
    };
    let path = wbox.root.join(&rel);
    let shown = path.display().to_string();
    if mode != "create" && super::super::seen::stale(&ctx.session_id, &shown) {
        return Ok(changed_on_disk(&shown));
    }
    let j = judged.clone();
    let prev = match blocking(&wbox.root, &rel, move |root, rel| confine::read_in_judged(root, rel, j.as_ref())).await {
        Ok(p) => p,
        Err(why) => return Ok(stopped(why, "not written", &path)),
    };
    if mode == "create" && prev.is_some() {
        return Ok(ToolOutput::error(format!("{shown} already exists (mode create)")));
    }
    let backup = match &prev {
        Some(p) => Some(backup_file(ctx, p)?),
        None => None,
    };
    let new_content = match (mode, &prev) {
        ("append", Some(p)) => format!("{p}{content}"),
        _ => content.to_string(),
    };
    let (text, create) = (new_content.clone(), mode == "create");
    let cancel = ctx.cancel.clone();
    match blocking(&wbox.root, &rel, move |root, rel| if cancel.is_cancelled() { Err(STOPPED.into()) } else { confine::write_in_judged(root, rel, &text, create, judged.as_ref()) }).await {
        Ok(id) => judged::wrote(id),
        Err(why) => return Ok(stopped(why, "not written", &path)),
    }
    super::super::seen::remember(&ctx.session_id, &shown);
    // `root`: the undo stays in the task's folder (tools.md section 8, `undo_change`).
    let undo = json!({"kind": "user", "action": "restore_file", "path": path, "backup": backup, "root": wbox.root});
    let after_backup = backup_file(ctx, &new_content)?;
    record_user(ctx, "write_file", &format!("{mode} {shown}"), json!({"kind": "user", "action": "write_file", "path": path, "bytes": new_content.len(), "afterBackup": after_backup}), true, Some(undo), prev.map(|p| format!("{} bytes", p.len())), Some(format!("{} bytes", new_content.len())), "")
}

/// A worker's edit: one exact snippet replaced in a file of its task's folder.
pub(super) async fn edit(ctx: &ToolContext, wbox: &WorkerBox, typed: &str, old: &str, new: &str, judged: Option<Judged>) -> anyhow::Result<ToolOutput> {
    let rel = match confine::relative(&wbox.root, typed, &crate::tools::xdg::home()) {
        Ok(r) => r,
        Err(why) => return Ok(ToolOutput::error(format!("not edited: {why}"))),
    };
    let path = wbox.root.join(&rel);
    let shown = path.display().to_string();
    let j = judged.clone();
    let content = match blocking(&wbox.root, &rel, move |root, rel| confine::read_in_judged(root, rel, j.as_ref())).await {
        Ok(Some(c)) => c,
        Ok(None) => return Ok(ToolOutput::error(format!("{shown}: not found"))),
        Err(why) => return Ok(stopped(why, "not edited", &path)),
    };
    if super::super::seen::stale(&ctx.session_id, &shown) {
        return Ok(changed_on_disk(&shown));
    }
    let count = content.matches(old).count();
    if count != 1 {
        return Ok(ToolOutput::error(format!("`old` occurs {count} times in {shown}; it must occur exactly once. Include more surrounding text.")));
    }
    let updated = content.replacen(old, new, 1);
    let diff = replacement_diff(&content, old, new);
    let backup = backup_file(ctx, &content)?;
    let text = updated.clone();
    let cancel = ctx.cancel.clone();
    match blocking(&wbox.root, &rel, move |root, rel| if cancel.is_cancelled() { Err(STOPPED.into()) } else { confine::write_in_judged(root, rel, &text, false, judged.as_ref()) }).await {
        Ok(id) => judged::wrote(id),
        Err(why) => return Ok(stopped(why, "not edited", &path)),
    }
    super::super::seen::remember(&ctx.session_id, &shown);
    // `root`: the undo stays in the task's folder (tools.md section 8, `undo_change`).
    let undo = json!({"kind": "user", "action": "restore_file", "path": path, "backup": backup, "root": wbox.root});
    let after_backup = backup_file(ctx, &updated)?;
    record_user(ctx, "edit_file", &format!("edit {shown}"), json!({"kind": "user", "action": "edit_file", "path": path, "afterBackup": after_backup}), true, Some(undo), None, None, &diff)
}

/// A refusal of `confine`: `not_done` when the file is not the judged one (agents.md section 2b), the unknown outcome when the
/// name moved during the write, else the error.
fn stopped(why: String, what: &str, path: &std::path::Path) -> ToolOutput {
    if why == CHANGED {
        ToolOutput { content: why, is_error: true, kind: crate::tool::ResultKind::NotDone }
    } else if why == MOVED {
        judged::moved(path)
    } else {
        ToolOutput::error(format!("{what}: {why}"))
    }
}

/// Run a file operation of `confine` on a blocking thread: an open or a read never holds a thread of the runtime.
async fn blocking<T: Send + 'static>(root: &std::path::Path, rel: &std::path::Path, op: impl FnOnce(&std::path::Path, &std::path::Path) -> Result<T, String> + Send + 'static) -> Result<T, String> {
    let (root, rel) = (root.to_path_buf(), rel.to_path_buf());
    tokio::task::spawn_blocking(move || op(&root, &rel)).await.map_err(|e| format!("the file operation did not finish: {e}"))?
}
