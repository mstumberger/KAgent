//! Removing the items the owner ticked (docs/specs/health.md section 7.3). The client names ids of the LAST listing and nothing else: the
//! plan of each item is checked again here, against the machine as it is now, and anything that is not on the closed list of that group is
//! refused. Commands run with an argument list, never a shell, never root. Each removal is a change of the journal.

use std::path::Path;

use serde::Serialize;
use serde_json::json;

use super::guard::{self, clean_text, valid_ref};
use super::model::*;
use super::{browsers, dev, docker, docker_parse, models, state, Cx};
use crate::health::collect::Ran;
use crate::health::fix_exec::record;
use crate::health::procfs::Holders;
use crate::health::trash;
use crate::tool::ToolContext;

#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize)]
pub struct Confirm {
    pub count: usize,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemResult {
    pub id: String,
    pub ok: bool,
    pub error: Option<String>,
    pub trashed: bool,
    pub bytes: u64,
    pub change: Option<String>,
}

#[derive(Debug, PartialEq)]
pub enum RemoveError {
    /// 400 `invalid_input`.
    Invalid(String),
    /// 400 `list_only`.
    ListOnly,
    /// 409.
    Conflict(String),
}

impl std::fmt::Display for RemoveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RemoveError::Invalid(m) | RemoveError::Conflict(m) => f.write_str(m),
            RemoveError::ListOnly => f.write_str("the virtual machines are listed only: remove a machine in the program that made it"),
        }
    }
}

/// Is this id, from an agent or a client, one of the cleanup groups (or an item of one)? The `health` tool refuses to remove from all of them.
pub fn names_a_group(id: &str) -> bool {
    let id = id.trim().to_ascii_lowercase();
    let head = id.strip_prefix("cleanup:").unwrap_or(&id);
    let head = head.split(':').next().unwrap_or("");
    Group::parse(head).is_some()
}

fn check_trash(group: Group, item: &Item, path: &Path, parent: &Path, cx: &Cx, holders: &Holders) -> Result<(), String> {
    if path.parent() != Some(parent) {
        return Err("not directly in its folder".into());
    }
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    match group {
        Group::Dev => {
            if dev::trash_paths(&cx.dirs).iter().any(|p| p == path) {
                // a known cache folder
            } else {
                let manifest = dev::target_ok(path, cx)?;
                let newest = dev::newest_in_build(path, &manifest, cx);
                if item.stamp.map(|s| s.1) != newest {
                    return Err("changed since the list was made".into());
                }
            }
        }
        Group::Models => {
            // A model file may sit in a folder inside the models folder (local-models.md section 13C.6), never through a link.
            let model_file = super::own_models::inside_models_dir(&cx.keep, parent) && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gguf"));
            if !models::trash_parents(cx).iter().any(|p| p == parent) && !model_file {
                return Err("not in a model folder".into());
            }
            // The models folder is shared: only what KAgent made there is ever moved to the trash (models-folder.md section 4).
            if !cx.keep.models_dir.as_os_str().is_empty() && path.starts_with(&cx.keep.models_dir) && !super::own_models::kagent_owns(&cx.keep, path) {
                return Err("belongs to another program: KAgent never removes it".into());
            }
            if name.starts_with('.') || name.is_empty() {
                return Err("a dot name".into());
            }
            if parent == cx.dirs.hf_hub && models::hub_title(&name).is_none() {
                return Err("not a Hugging Face cache folder".into());
            }
            if Some(parent) == cx.keep.ocr_root.as_deref() && !["lit", "models", "tessdata"].contains(&name.as_str()) {
                return Err("not an OCR folder".into());
            }
            if let Some(why) = models::in_use_now(cx, parent, &name) {
                return Err(why);
            }
        }
        Group::Old => {
            let m = guard::old_file_ok(path, &cx.env.home, cx.env.uid, &cx.keep, item.stamp)?;
            use std::os::unix::fs::MetadataExt;
            if item.last_used.is_some_and(|t| m.atime().max(m.mtime()) > t) {
                return Err("read or changed since the list was made".into());
            }
        }
        Group::Browsers => browsers::check_removal(cx, path, parent, holders)?,
        _ => return Err("this group does not move files to the trash".into()),
    }
    guard::directly_in(path, parent, !matches!(group, Group::Old | Group::Browsers))?;
    let held = holders.holding(path);
    if !held.is_empty() {
        return Err(format!("a running process holds it (pid {})", held[0]));
    }
    Ok(())
}

fn check_cmd(group: Group, item: &Item, argv: &[String], cx: &Cx, holders: &Holders) -> Result<(), String> {
    if crate::health::guard::is_root_program(argv) {
        return Err("a root command is never run".into());
    }
    let a: Vec<&str> = argv.iter().map(String::as_str).collect();
    match (group, a.as_slice()) {
        (Group::Dev, ["cargo", "clean", "--manifest-path", manifest, "--target-dir", target]) => {
            let t = Path::new(target);
            let m = dev::target_ok(t, cx)?;
            if m != Path::new(manifest) || item.path.as_deref() != Some(*target) {
                return Err("the command does not match the item".into());
            }
            if item.stamp.map(|s| s.1) != dev::newest_in_build(t, &m, cx) {
                return Err("changed since the list was made".into());
            }
            if !holders.holding(t).is_empty() {
                return Err("a running process holds it".into());
            }
            Ok(())
        }
        (Group::Dev, _) => {
            let known = dev::known_commands(&cx.dirs);
            let Some(spec) = dev::specs(&cx.dirs).into_iter().find(|s| item.id == format!("dev:{}", s.id)) else { return Err("not a known cache".into()) };
            if !known.iter().any(|k| k == argv) || !spec.tools.contains(&a[0]) || spec.args != &a[1..] {
                return Err("not the clean command of this cache".into());
            }
            if std::fs::symlink_metadata(&spec.path).is_ok_and(|m| m.file_type().is_symlink()) {
                return Err("the cache folder is a link: the command would clean what it points at".into());
            }
            if !holders.holding(&spec.path).is_empty() {
                return Err("a running process holds it".into());
            }
            Ok(())
        }
        (Group::Docker, [tool, kind @ ("image" | "container"), "rm", r]) if docker::TOOLS.contains(tool) && valid_ref(r) && item.id == format!("docker:{kind}:{tool}:{r}") => Ok(()),
        (Group::Docker, ["docker", "builder", "prune", "-f"]) if item.id == "docker:buildcache:docker" => Ok(()),
        (Group::Models, ["ollama", "rm", r]) if valid_ref(r) && item.id == format!("models:ollama:{r}") => match models::in_use_now(cx, Path::new(""), r) {
            Some(why) => Err(why),
            None => Ok(()),
        },
        _ => Err("not a command this group may run".into()),
    }
}

/// Docker: containers and volumes are looked at once more right before they are removed.
async fn docker_in_use(cx: &Cx, item: &Item) -> Option<String> {
    let [_, kind, tool, name] = item.id.splitn(4, ':').collect::<Vec<_>>()[..] else { return None };
    if !matches!(kind, "image" | "volume") {
        return None;
    }
    let Ran::Out(out) = cx.runner.run(&[tool, "ps", "-a", "--format", "{{json .}}"]).await else { return Some("the containers could not be listed again: not removed".into()) };
    let refs = docker_parse::parse_refs(&out).ok()?;
    if kind == "image" {
        docker_parse::image_user(name, &refs).map(|u| format!("used by the container {}", clean_text(u, 80)))
    } else {
        refs.mounts.iter().any(|m| m == name || m.starts_with(&format!("{name}/"))).then(|| "a container mounts it".to_string())
    }
}

/// Remove the ticked items of `last`. Every id must be in it; `confirm` must name the count and the total of exactly these items.
pub async fn remove_items(cx: &Cx, ctx: &ToolContext, group: Group, last: &GroupList, ids: &[String], confirm: Confirm) -> Result<Vec<ItemResult>, RemoveError> {
    if group == Group::Vms {
        return Err(RemoveError::ListOnly);
    }
    if ids.is_empty() || ids.len() > MAX_ITEMS {
        return Err(RemoveError::Invalid(format!("tick between 1 and {MAX_ITEMS} items")));
    }
    // A volume is data: no id of one is ever removed, whatever the list says or a client sends.
    if let Some(v) = ids.iter().find(|i| i.starts_with("docker:volume:")) {
        return Err(RemoveError::Invalid(format!("{} is a volume: KAgent never removes a volume. Run docker volume rm <name> yourself", clean_text(v, 80))));
    }
    let mut picked: Vec<&Item> = Vec::new();
    for id in ids {
        if picked.iter().any(|p| &p.id == id) {
            return Err(RemoveError::Invalid(format!("{} is ticked twice", clean_text(id, 80))));
        }
        match last.items.iter().find(|i| &i.id == id) {
            Some(i) => picked.push(i),
            None => return Err(RemoveError::Invalid(format!("{} is not in the last list: list the group again", clean_text(id, 80)))),
        }
    }
    let sum: u64 = picked.iter().map(|i| i.bytes).sum();
    if confirm.count != picked.len() || confirm.bytes != sum {
        return Err(RemoveError::Conflict("the list changed: look again".into()));
    }
    let holders = cx.holders();
    let mut out = Vec::new();
    for item in picked {
        let mut r = ItemResult { id: item.id.clone(), ok: false, error: None, trashed: false, bytes: item.bytes, change: None };
        match run_one(cx, ctx, group, item, &holders).await {
            Ok((trashed, change)) => {
                r.ok = true;
                r.trashed = trashed;
                r.change = change;
            }
            Err(e) => r.error = Some(clean_text(&e, 300)),
        }
        out.push(r);
    }
    Ok(out)
}

async fn run_one(cx: &Cx, ctx: &ToolContext, group: Group, item: &Item, holders: &Holders) -> Result<(bool, Option<String>), String> {
    if item.id.starts_with("docker:volume:") || matches!(&item.plan, Plan::Cmd(a) if a.iter().any(|w| w == "volume")) {
        return Err("a volume is data: KAgent never removes one. Run docker volume rm <name> yourself".into());
    }
    if !item.removable || !matches!(item.state, State::Safe | State::Warn) {
        return Err(item.warning.clone().unwrap_or_else(|| "this item cannot be removed".into()));
    }
    match &item.plan {
        Plan::None => Err("this item cannot be removed".into()),
        Plan::Cmd(argv) => {
            check_cmd(group, item, argv, cx, holders)?;
            if group == Group::Docker {
                if let Some(why) = docker_in_use(cx, item).await {
                    return Err(why);
                }
            }
            let a: Vec<&str> = argv.iter().map(String::as_str).collect();
            match cx.runner.run(&a).await {
                Ran::Out(_) => {
                    let change = record(ctx, &format!("{} ({})", argv.join(" "), group.name()), json!({"kind": "user", "action": "health_cleanup_remove", "group": group.id(), "id": item.id, "argv": argv, "bytes": item.bytes}), None, Some(format!("{} bytes", item.bytes)), Some("removed".into()), Some("a command: not undoable".into()));
                    Ok((false, change))
                }
                Ran::Missing(p) => Err(format!("{p} is not installed")),
                Ran::Failed { text, .. } => Err(text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("the command failed").to_string()),
            }
        }
        Plan::Trash { path, parent } => {
            // The folder is resolved once, before the checks; the move goes through that folder, opened, so a folder on the way
            // swapped for a link after the checks is refused (health.md section 7.3). `directly_in` alone compares the folder
            // with itself (`parent` is the item's own folder), so it could not see such a swap.
            let real_parent = parent.canonicalize().map_err(|e| format!("{}: {e}", parent.display()))?;
            check_trash(group, item, path, parent, cx, holders, )?;
            let in_trash = trash::trash(path, &real_parent, &cx.env.trash)?;
            // `root`: the undo puts it back only inside the group's folder (tools.md section 8, `undo_change`).
            let undo = json!({"kind": "user", "action": "restore_moved", "from": in_trash, "to": path, "root": parent.canonicalize().ok()});
            let change = record(ctx, &format!("move {} to the trash ({})", path.display(), group.name()), json!({"kind": "user", "action": "health_cleanup_trash", "group": group.id(), "id": item.id, "path": path, "trashed": in_trash}), Some(undo), Some(path.display().to_string()), Some(in_trash.display().to_string()), None);
            Ok((true, change))
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub results: Vec<ItemResult>,
    pub removed: usize,
    pub failed: usize,
    pub freed_bytes: u64,
    pub trashed_bytes: u64,
    pub before: u64,
    pub after: u64,
    pub list: GroupList,
}

/// The owner's removal on this machine: the last listing, the removal, a new listing measured against the old.
pub async fn remove_real(ctx: &ToolContext, group: Group, ids: &[String], confirm: Confirm) -> Result<Outcome, RemoveError> {
    let Some(last) = state::last(group) else { return Err(RemoveError::Invalid("the group was not listed yet".into())) };
    let cancel = state::begin(group, state::Phase::Removing).map_err(RemoveError::Conflict)?;
    let params = state::params(group);
    let mut cx = Cx::real(ctx, group, params, cancel.clone());
    cx.runner = std::sync::Arc::new(crate::health::collect::ExecRunner::new(ctx).timeout(300));
    let res = remove_items(&cx, ctx, group, &last, ids, confirm).await;
    let results = match res {
        Ok(r) => r,
        Err(e) => {
            state::end_removal(group, None);
            return Err(e);
        }
    };
    let after_cx = Cx::real(ctx, group, params, cancel);
    let mut fresh = super::list_group(group, &after_cx).await;
    fresh.group = Some(group);
    let (before, after) = (last.total_bytes, fresh.total_bytes);
    let trashed_bytes = results.iter().filter(|r| r.ok && r.trashed).map(|r| r.bytes).sum();
    state::end_removal(group, Some(fresh.clone()));
    Ok(Outcome { removed: results.iter().filter(|r| r.ok).count(), failed: results.iter().filter(|r| !r.ok).count(), freed_bytes: before.saturating_sub(after), trashed_bytes, before, after, list: fresh, results })
}
