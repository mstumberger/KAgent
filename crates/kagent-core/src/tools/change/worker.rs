//! `write_file`, `write` and `edit_file` of a workflow worker (workflows.md section 29.6, security work): only inside its task's folder,
//! through `sandbox::confine` (no `..`, no symlink anywhere, no hard link, not `.git` or `.kagent`, a folder swapped meanwhile leads
//! nowhere), never a system file of the root helper. The journal, the undo and the stale-file check are the same as the owner's.

use serde_json::json;

use super::{backup_file, changed_on_disk, replacement_diff};
use crate::sandbox::confine;
use crate::sandbox::worker::WorkerBox;
use crate::tool::{ToolContext, ToolOutput};
use crate::tools::privop::record_user;

/// A worker's write of `content` to `typed` (`mode`: overwrite, append or create).
pub(super) async fn write(ctx: &ToolContext, wbox: &WorkerBox, typed: &str, content: &str, mode: &str) -> anyhow::Result<ToolOutput> {
    let rel = match confine::relative(&wbox.root, typed, &crate::tools::xdg::home()) {
        Ok(r) => r,
        Err(why) => return Ok(ToolOutput::error(format!("not written: {why}"))),
    };
    let path = wbox.root.join(&rel);
    let shown = path.display().to_string();
    if mode != "create" && super::super::seen::stale(&ctx.session_id, &shown) {
        return Ok(changed_on_disk(&shown));
    }
    let prev = match confine::read_in(&wbox.root, &rel) {
        Ok(p) => p,
        Err(why) => return Ok(ToolOutput::error(format!("not written: {why}"))),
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
    if let Err(why) = confine::write_in(&wbox.root, &rel, &new_content, mode == "create") {
        return Ok(ToolOutput::error(format!("not written: {why}")));
    }
    super::super::seen::remember(&ctx.session_id, &shown);
    let undo = json!({"kind": "user", "action": "restore_file", "path": path, "backup": backup});
    let after_backup = backup_file(ctx, &new_content)?;
    record_user(ctx, "write_file", &format!("{mode} {shown}"), json!({"kind": "user", "action": "write_file", "path": path, "bytes": new_content.len(), "afterBackup": after_backup}), true, Some(undo), prev.map(|p| format!("{} bytes", p.len())), Some(format!("{} bytes", new_content.len())), "")
}

/// A worker's edit: one exact snippet replaced in a file of its task's folder.
pub(super) async fn edit(ctx: &ToolContext, wbox: &WorkerBox, typed: &str, old: &str, new: &str) -> anyhow::Result<ToolOutput> {
    let rel = match confine::relative(&wbox.root, typed, &crate::tools::xdg::home()) {
        Ok(r) => r,
        Err(why) => return Ok(ToolOutput::error(format!("not edited: {why}"))),
    };
    let path = wbox.root.join(&rel);
    let shown = path.display().to_string();
    let content = match confine::read_in(&wbox.root, &rel) {
        Ok(Some(c)) => c,
        Ok(None) => return Ok(ToolOutput::error(format!("{shown}: not found"))),
        Err(why) => return Ok(ToolOutput::error(format!("not edited: {why}"))),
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
    if let Err(why) = confine::write_in(&wbox.root, &rel, &updated, false) {
        return Ok(ToolOutput::error(format!("not edited: {why}")));
    }
    super::super::seen::remember(&ctx.session_id, &shown);
    let undo = json!({"kind": "user", "action": "restore_file", "path": path, "backup": backup});
    let after_backup = backup_file(ctx, &updated)?;
    record_user(ctx, "edit_file", &format!("edit {shown}"), json!({"kind": "user", "action": "edit_file", "path": path, "afterBackup": after_backup}), true, Some(undo), None, None, &diff)
}
