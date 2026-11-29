//! The plan of a fix (docs/specs/health.md section 4): what exactly will change for ONE cause, from fresh
//! facts. The same plan is the approval card and the list `fix_exec` works through.

use std::path::PathBuf;

use super::group::{group_causes, removable_dumps, removable_ram, restoring, safe_id};
use super::model::*;
use super::parse::human;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrashKind {
    /// A known cache under the home.
    Cache,
    /// A crash report of the owner in the crash folder.
    CrashReport,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// Remove these saved-session groups (`group`, the command it had) from `file`; the file is backed up first.
    RemoveSession { file: PathBuf, expected_parent: PathBuf, groups: Vec<(String, String)> },
    /// Remove an autostart file; it is backed up first.
    RemoveAutostart { file: PathBuf, expected_parent: PathBuf, command: String },
    /// Move to the trash.
    TrashPath { path: PathBuf, expected_parent: PathBuf, bytes: u64, kind: TrashKind },
    /// Delete a leftover folder in a RAM-backed root (the trash would be a disk).
    DeleteRam { path: PathBuf, root: PathBuf, bytes: u64 },
    /// `systemctl --user reset-failed` for these units.
    ResetUserUnits { units: Vec<String> },
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub id: String,
    pub items: Vec<Item>,
    /// Said on the card: what stays and what is not run.
    pub kept: Vec<String>,
}

impl Plan {
    /// Bytes freed at once (RAM-backed folders deleted).
    pub fn frees(&self) -> u64 {
        self.items.iter().map(|i| if let Item::DeleteRam { bytes, .. } = i { *bytes } else { 0 }).sum()
    }
    /// Bytes moved to the trash (freed when it is emptied).
    pub fn moves(&self) -> u64 {
        self.items.iter().map(|i| if let Item::TrashPath { bytes, .. } = i { *bytes } else { 0 }).sum()
    }
}

pub fn describe(i: &Item) -> String {
    match i {
        Item::RemoveSession { file, groups, .. } => format!("edit {}: remove {} saved-session entries ({}); the file is copied next to itself first, Changes can undo it", file.display(), groups.len(), groups.iter().map(|g| g.1.chars().take(60).collect::<String>()).collect::<Vec<_>>().join("; ")),
        Item::RemoveAutostart { file, command, .. } => format!("remove the autostart file {} ({}); copied next to itself first, Changes can undo it", file.display(), command.chars().take(60).collect::<String>()),
        Item::TrashPath { path, bytes, .. } => format!("move {} ({}) to the trash; Changes can put it back", path.display(), human(*bytes)),
        Item::DeleteRam { path, bytes, .. } => format!("delete {} ({}) from RAM-backed storage: it cannot be put back", path.display(), human(*bytes)),
        Item::ResetUserUnits { units } => format!("systemctl --user reset-failed {}: clears a display flag, cannot be undone", units.join(" ")),
    }
}

/// The card: every item, what is freed, what is kept, and what is NOT run.
pub fn render_plan(p: &Plan, cause: &Cause) -> String {
    let mut out = format!("Fix {} - {}\nThis will change exactly:\n", p.id, cause.title);
    for i in &p.items {
        out.push_str(&format!("- {}\n", describe(i)));
    }
    out.push_str(&format!("Frees at once: {}. Moved to the trash (freed when it is emptied): {}.\n", human(p.frees()), human(p.moves())));
    for k in &p.kept {
        out.push_str(&format!("Kept: {k}\n"));
    }
    for a in &cause.actions {
        if let Action::OwnerCommand { commands } = a {
            out.push_str("NOT run by KAgent (shown for you): ");
            out.push_str(&commands.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join(" ; "));
            out.push('\n');
        }
    }
    out
}

/// The plan for the cause `id` from fresh facts. `named`: the exact files the owner named.
pub fn plan_fix(id: &str, facts: &Facts, env: &Env, named: &[PathBuf]) -> Result<(Plan, Cause), String> {
    let causes = group_causes(facts, env);
    let Some(cause) = causes.into_iter().find(|c| c.id == id) else {
        return Err(format!("no cause '{id}' now: run health scan and use an id from it"));
    };
    if !cause.has_no_root() {
        return Err(format!("{id} has nothing KAgent can do without root: use the commands shown for it"));
    }
    let mut items = Vec::new();
    let mut kept = Vec::new();
    let kind = id.split(':').next().unwrap_or("");
    match (kind, id) {
        ("crash", _) => {
            let session: &[SessionEntry] = facts.session.get().map(|v| v.as_slice()).unwrap_or(&[]);
            let rows = facts.crashes.get().ok_or("the crash log is not available")?;
            let Some(exe) = rows.iter().find(|e| format!("crash:{}", safe_id(&e.program())) == id).map(|e| e.exe.clone()) else {
                return Err(format!("no crashes of {id} now"));
            };
            let mut by_file: std::collections::BTreeMap<PathBuf, Vec<&SessionEntry>> = Default::default();
            for e in restoring(session, &exe) {
                by_file.entry(e.file.clone()).or_default().push(e);
            }
            for (file, entries) in by_file {
                let expected_parent = file.parent().map(|p| p.to_path_buf()).unwrap_or_default();
                if entries[0].kind == SessionKind::Autostart {
                    items.push(Item::RemoveAutostart { file, expected_parent, command: entries[0].command.clone() });
                } else {
                    items.push(Item::RemoveSession { file, expected_parent, groups: entries.iter().map(|e| (e.group.clone(), e.command.clone())).collect() });
                }
            }
            kept.push("the other saved-session entries, the crash log and the core dumps (removing dumps needs root: the command is shown)".into());
        }
        ("units", "units:user") => {
            let units: Vec<String> = facts.failed_user.get().map(|u| u.iter().map(|x| x.name.clone()).collect()).unwrap_or_default();
            items.push(Item::ResetUserUnits { units });
            kept.push("the units themselves: only their failed state is reset".into());
        }
        ("disk", "disk:crash-reports") => {
            let rows = facts.crash_reports.get().ok_or("the crash folder is not available")?;
            let free = removable_dumps(rows, env.uid, env.now, named);
            for r in &free {
                items.push(Item::TrashPath { path: r.path.clone(), expected_parent: env.crash_dir.clone(), bytes: r.bytes, kind: TrashKind::CrashReport });
            }
            kept.push(format!("{} crash reports that are newer than 7 days (unless you name them), or another user's", rows.len() - free.len()));
        }
        ("disk", "disk:caches") => {
            for c in facts.caches.get().into_iter().flatten().filter(|c| c.bytes > 0) {
                items.push(Item::TrashPath { path: c.path.clone(), expected_parent: c.path.parent().map(|p| p.to_path_buf()).unwrap_or_default(), bytes: c.bytes, kind: TrashKind::Cache });
            }
            kept.push("everything under the home that is not a known cache".into());
        }
        ("ram" | "kagent", "ram:leftovers" | "kagent:temp") => {
            let entries = facts.ram.get().ok_or("the RAM-backed folders are not available")?;
            for e in removable_ram(entries, env.uid, Some(id == "kagent:temp")) {
                let root = e.path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
                items.push(Item::DeleteRam { path: e.path.clone(), root, bytes: e.bytes });
            }
            kept.push("folders a running process holds, other users' folders, unknown names and anything that is not a folder".into());
        }
        _ => return Err(format!("{id} has nothing KAgent can do without root")),
    }
    if items.is_empty() {
        return Err(format!("nothing to change for {id} now: everything it listed is held, newer than the limit, or gone"));
    }
    Ok((Plan { id: id.to_string(), items, kept }, cause))
}
