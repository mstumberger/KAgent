//! Change tools (docs/specs/tools.md sections 4 and 8): package, power_profile,
//! write_file, edit_file, measure, undo_change, list_changes. Every mutation goes
//! through the change journal so it can be listed and undone.

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use serde_json::{json, Value};

use super::privop::{apply_root, query_root};

/// A workflow worker's writes (workflows.md section 29.6).
mod worker;
/// The home rule: the file really written is judged, a link as the last part too (tools.md section 4).
pub(crate) mod home;
/// The file a subagent's write was judged on (agents.md section 2b).
pub(crate) mod judged;
/// The owner's write and edit of a home path, through one open file (tools.md section 4).
mod owner;
pub(crate) use owner::{edit_home, write_home};
mod package;
mod power;
pub use package::Package;
pub use power::PowerProfile;
use crate::agent::hooks::protect;
use crate::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/".into())
}

/// The resolved file a write of `p` changes under $HOME (a link as the last part resolved too); `None` when refused.
fn home_path(p: &str) -> Option<PathBuf> {
    home::target(&home(), p).ok()
}

/// Same allowlist as the root helper's write_file (priv-ops.md).
fn root_editable(p: &str) -> bool {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(r"^(/etc/sysctl\.d/99-kagent\.conf|/etc/modprobe\.d/kagent-[A-Za-z0-9_-]{1,64}\.conf|/etc/systemd/system/[A-Za-z0-9@_.:-]{1,128}\.d/kagent-[A-Za-z0-9_-]{1,64}\.conf|/etc/systemd/journald\.conf\.d/kagent-[A-Za-z0-9_-]{1,64}\.conf|/etc/NetworkManager/conf\.d/kagent-[A-Za-z0-9_-]{1,64}\.conf|/etc/udev/rules\.d/90-kagent-[A-Za-z0-9_-]{1,64}\.rules)$").unwrap()
    })
    .is_match(p)
}

fn backup_file(ctx: &ToolContext, content: &str) -> anyhow::Result<PathBuf> {
    let dir = ctx.services()?.journal.dir().to_path_buf();
    let p = dir.join(format!("bak_{}", uuid::Uuid::new_v4().simple()));
    std::fs::write(&p, content)?;
    Ok(p)
}

/// Minimal line diff of one replacement, for approval cards and results.
pub fn replacement_diff(content: &str, old: &str, new: &str) -> String {
    let start = content.find(old).map(|i| content[..i].matches('\n').count() + 1).unwrap_or(1);
    let mut out = format!("@@ line {start} @@\n");
    for l in old.lines() {
        out.push_str(&format!("-{l}\n"));
    }
    for l in new.lines() {
        out.push_str(&format!("+{l}\n"));
    }
    out
}

// ---------------------------------------------------------------- write_file / edit_file

pub struct WriteFile {
    contract: ToolContract,
}

impl WriteFile {
    pub fn new() -> Self {
        Self {
            contract: ToolContract::read_only(
                "write_file",
                "Write a text file under the user's home (overwrite, append or create). The previous content is backed up so the change can be undone. For system config files use edit_file on an allowed kagent-* path.",
                json!({"type":"object","required":["path","content"],"properties":{
                    "path":{"type":"string","description":"~/... or an absolute path inside $HOME"},
                    "content":{"type":"string"},
                    "mode":{"type":"string","enum":["overwrite","append","create"],"description":"default overwrite; create fails if the file exists"}
                }}),
            )
            .mutating(SideEffect::Workspace, Risk::Medium),
        }
    }
}

impl Default for WriteFile {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Tool for WriteFile {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    fn assess(&self, input: &Value) -> CallAssessment {
        let path = input.get("path").and_then(Value::as_str).unwrap_or("?");
        let canon = home_path(path).map(|p| p.display().to_string()).unwrap_or_else(|| path.to_string());
        let mut a = CallAssessment::from_contract(&self.contract, format!("write {canon}"), format!("write {canon}"));
        // KAgent's own configuration (hooks.md section 5): a card in every mode, never rememberable.
        if protect::is_protected(path) {
            a = a.destructive(protect::change_reason(&protect::resolved(path)));
            a.risk = Risk::High;
        }
        a.widens = protect::instructions::is_skill(path);
        a.refuse = kubeconfig(path);
        a
    }
    async fn preview(&self, input: &Value, _ctx: &ToolContext) -> Option<String> {
        let path = home_path(input.get("path")?.as_str()?)?;
        let content = input.get("content")?.as_str()?;
        let existing = tokio::fs::metadata(&path).await.ok().map(|m| m.len());
        let head: String = content.lines().take(15).collect::<Vec<_>>().join("\n");
        Some(format!(
            "{} {} ({} bytes{})\n---\n{head}",
            input.get("mode").and_then(Value::as_str).unwrap_or("overwrite"),
            path.display(),
            content.len(),
            existing.map(|n| format!(", replaces {n} bytes")).unwrap_or_else(|| ", new file".into())
        ))
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let path_s = input.get("path").and_then(Value::as_str).unwrap_or_default();
        let content = input.get("content").and_then(Value::as_str).unwrap_or_default();
        let mode = input.get("mode").and_then(Value::as_str).unwrap_or("overwrite");
        write_now(&ctx, path_s, content, mode).await
    }
}

/// Why `path` is not written: a kubeconfig (kubernetes.md section 8), as written, from a worker's own folder, or as the file a write really
/// opens (`link/../config` is another file once the link is followed).
fn kubeconfig(path: &str) -> Option<String> {
    let base = crate::sandbox::worker::WorkerBox::current().map_or_else(|| PathBuf::from("."), |w| w.root.clone());
    let opened = home::target(&home(), path).ok();
    protect::kube::write_refusal(path, &base).or_else(|| protect::kube::write_refusal(opened?.to_str()?, &base))
}

/// The shared body of `write_file` and `write`: the path must be under `$HOME`, the
/// previous content is backed up for the undo, and the change is recorded.
async fn write_now(ctx: &ToolContext, path_s: &str, content: &str, mode: &str) -> anyhow::Result<ToolOutput> {
    if !matches!(mode, "overwrite" | "append" | "create") {
        return Ok(ToolOutput::error(format!("mode must be overwrite, append or create, not {mode:?}: nothing was written")));
    }
    if let Some(why) = kubeconfig(path_s) {
        return Ok(ToolOutput::error(why));
    }
    // What the second look of a subagent's call judged (agents.md section 2b): read here, on the call's own task.
    let judged = judged::current();
    if let Some(wbox) = crate::sandbox::worker::WorkerBox::current() {
        return worker::write(ctx, &wbox, path_s, content, mode, judged).await;
    }
    write_home(ctx, &home(), path_s, content, mode, judged).await
}

/// `write`: the write of `write_file` under the name coding models know (Claude Code's
/// Write). `path` or `file_path` name the file; everything else is the same.
pub struct Write {
    contract: ToolContract,
}

impl Write {
    pub fn new() -> Self {
        Self {
            contract: ToolContract::read_only(
                "write",
                "Write a text file (overwrite, append or create), the same as write_file under the name Claude Code uses: give `content` and `path` (or `file_path`). The previous content is backed up so the change can be undone.",
                json!({"type":"object","required":["content"],"properties":{
                    "content":{"type":"string"},
                    "path":{"type":"string","description":"~/... or an absolute path inside $HOME"},
                    "file_path":{"type":"string","description":"the same as path"},
                    "mode":{"type":"string","enum":["overwrite","append","create"],"description":"default overwrite; create fails if the file exists"}
                }}),
            )
            .mutating(SideEffect::Workspace, Risk::Medium),
        }
    }
}

impl Default for Write {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Tool for Write {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    fn assess(&self, input: &Value) -> CallAssessment {
        let path = input.get("path").or_else(|| input.get("file_path")).and_then(Value::as_str).unwrap_or("?");
        let canon = home_path(path).map(|p| p.display().to_string()).unwrap_or_else(|| path.to_string());
        let mut a = CallAssessment::from_contract(&self.contract, format!("write {canon}"), format!("write {canon}"));
        // KAgent's own configuration (hooks.md section 5): a card in every mode, never rememberable.
        if protect::is_protected(path) {
            a = a.destructive(protect::change_reason(&protect::resolved(path)));
            a.risk = Risk::High;
        }
        a.widens = protect::instructions::is_skill(path);
        a.refuse = kubeconfig(path);
        a
    }

    async fn preview(&self, input: &Value, _ctx: &ToolContext) -> Option<String> {
        let path = home_path(input.get("path").or_else(|| input.get("file_path"))?.as_str()?)?;
        let content = input.get("content")?.as_str()?;
        let existing = tokio::fs::metadata(&path).await.ok().map(|m| m.len());
        let head: String = content.lines().take(15).collect::<Vec<_>>().join("\n");
        Some(format!(
            "{} {} ({} bytes{})\n---\n{head}",
            input.get("mode").and_then(Value::as_str).unwrap_or("overwrite"),
            path.display(),
            content.len(),
            existing.map(|n| format!(", replaces {n} bytes")).unwrap_or_else(|| ", new file".into())
        ))
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let path_s = input.get("path").or_else(|| input.get("file_path")).and_then(Value::as_str).unwrap_or_default();
        if path_s.is_empty() {
            return Ok(ToolOutput::error("write needs `path` (or `file_path`) and `content`"));
        }
        let content = input.get("content").and_then(Value::as_str).unwrap_or_default();
        let mode = input.get("mode").and_then(Value::as_str).unwrap_or("overwrite");
        write_now(&ctx, path_s, content, mode).await
    }
}

pub struct EditFile {
    contract: ToolContract,
}

impl EditFile {
    pub fn new() -> Self {
        Self {
            contract: ToolContract::read_only(
                "edit_file",
                "Replace one exact text snippet in a file (must occur exactly once). Works on files in $HOME, and on system config files KAgent manages (/etc/sysctl.d/99-kagent.conf, /etc/modprobe.d/kagent-*.conf, /etc/systemd/system/*.d/kagent-*.conf, ...) through the root helper. Undoable.",
                json!({"type":"object","required":["path","old","new"],"properties":{
                    "path":{"type":"string"},
                    "old":{"type":"string","description":"exact existing text, including whitespace"},
                    "new":{"type":"string","description":"replacement text"}
                }}),
            )
            .mutating(SideEffect::Workspace, Risk::Medium),
        }
    }
}

impl Default for EditFile {
    fn default() -> Self {
        Self::new()
    }
}

async fn read_any(ctx: &ToolContext, home: &Path, path: &str) -> anyhow::Result<String> {
    if root_editable(path) {
        let r = query_root(ctx, &json!({"op": "read_root", "path": path, "tailLines": 2000})).await?;
        if !r.ok {
            anyhow::bail!("cannot read {path}: {}", r.message.unwrap_or_default());
        }
        return Ok(r.stdout);
    }
    let p = match home::target(home, path) {
        Ok(p) => p,
        Err(home::Refused::Link(why)) => anyhow::bail!("{why}"),
        Err(home::Refused::Outside) => anyhow::bail!("{path} is neither in $HOME nor an allowed kagent-* system config path"),
    };
    match home::read_async(p).await {
        Ok(r) => Ok(r?),
        Err(why) => anyhow::bail!("{why}"),
    }
}

#[async_trait]
impl Tool for EditFile {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    fn assess(&self, input: &Value) -> CallAssessment {
        let path = input.get("path").and_then(Value::as_str).unwrap_or("?");
        let mut a = CallAssessment::from_contract(&self.contract, format!("edit {path}"), format!("edit {path}"));
        if root_editable(path) {
            a.privileged = true;
            a.always_ask = true;
            a.risk = Risk::High;
        }
        // KAgent's own configuration (hooks.md section 5): a card in every mode, never rememberable.
        if protect::is_protected(path) {
            a = a.destructive(protect::change_reason(&protect::resolved(path)));
            a.risk = Risk::High;
        }
        a.widens = protect::instructions::is_skill(path);
        a.refuse = kubeconfig(path);
        a
    }
    async fn preview(&self, input: &Value, ctx: &ToolContext) -> Option<String> {
        let path = input.get("path")?.as_str()?;
        let content = read_any(ctx, &home(), path).await.ok()?;
        Some(replacement_diff(&content, input.get("old")?.as_str()?, input.get("new")?.as_str()?))
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let path = input.get("path").and_then(Value::as_str).unwrap_or_default().to_string();
        let old = input.get("old").and_then(Value::as_str).unwrap_or_default();
        let new = input.get("new").and_then(Value::as_str).unwrap_or_default();
        if old.is_empty() {
            return Ok(ToolOutput::error("old must not be empty"));
        }
        if let Some(why) = kubeconfig(&path) {
            return Ok(ToolOutput::error(why));
        }
        // A workflow worker edits only inside its task's folder, never a system file (workflows.md section 29.6).
        let judged = judged::current();
        if let Some(wbox) = crate::sandbox::worker::WorkerBox::current() {
            return worker::edit(&ctx, &wbox, &path, old, new, judged).await;
        }
        if root_editable(&path) {
            return edit_root(&ctx, &path, old, new).await;
        }
        edit_home(&ctx, &home(), &path, old, new, judged).await
    }
}

/// The owner's edit of a system file KAgent manages: read and written through the root helper.
async fn edit_root(ctx: &ToolContext, path: &str, old: &str, new: &str) -> anyhow::Result<ToolOutput> {
    let content = match read_any(ctx, &home(), path).await {
        Ok(c) => c,
        Err(e) => return Ok(ToolOutput::error(format!("{e:#}"))),
    };
    let count = content.matches(old).count();
    if count != 1 {
        return Ok(ToolOutput::error(format!("`old` occurs {count} times in {path}; it must occur exactly once. Include more surrounding text.")));
    }
    let updated = content.replacen(old, new, 1);
    let diff = replacement_diff(&content, old, new);
    let mut out = apply_root(ctx, "edit_file", &format!("edit {path}"), json!({"op": "write_file", "path": path, "content": updated, "mode": "0644"})).await?;
    out.content.push_str(&diff);
    Ok(out)
}

/// A file the session read has changed since: nothing is written (agent-loop.md C.2).
fn changed_on_disk(path: &str) -> ToolOutput {
    ToolOutput::not_done(&format!("{path} changed on disk since you read it, so nothing was written"), "read it again with read_file, then make the change")
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_kube;
