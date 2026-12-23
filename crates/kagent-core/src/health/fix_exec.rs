//! Doing a plan (docs/specs/health.md section 4): each item is checked again at the moment it runs, backed
//! up or trashed, and written to the change journal with its undo. Nothing here runs root.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::collect::{Area, Runner};
use super::fix::{describe, plan_fix, Item, Plan, TrashKind};
use super::guard;
use super::model::*;
use super::parse::human;
use super::procfs::Holders;
use super::session;
use super::trash;
use crate::tools::change::home;
use crate::journal::{Change, ChangeJournal, ChangeStatus};
use crate::tool::{ResultKind, ToolContext, ToolOutput};

#[derive(Debug, Clone)]
pub enum Outcome {
    Done { what: String, change: Option<String>, freed: u64, moved: u64, pending: Option<String> },
    Skipped { what: String, why: String },
}

fn skip(i: &Item, why: impl Into<String>) -> Outcome {
    Outcome::Skipped { what: describe(i), why: why.into() }
}

/// A journal entry of tool `health`; `None` when there is no journal (a standalone context).
pub(crate) fn record(ctx: &ToolContext, summary: &str, op: Value, undo: Option<Value>, before: Option<String>, after: Option<String>, note: Option<String>) -> Option<String> {
    let services = ctx.services.as_deref()?;
    let change = Change {
        id: ChangeJournal::new_id(),
        ts: chrono::Utc::now(),
        session_id: ctx.session_id.clone(),
        call_id: ctx.call_id.clone(),
        tool: "health".into(),
        summary: summary.into(),
        op,
        undo,
        privileged: false,
        status: ChangeStatus::Applied,
        before,
        after,
        undone_at: None,
        note,
    };
    services.journal.save(&change).ok()?;
    Some(change.id)
}

/// The text `text` of the resolved file `real` copied next to it: `<file>.kagent-bak-<YYYYMMDD-HHMMSS>`, created new and never
/// through a link (a name that is taken, by a dangling link too, gets the next number).
fn backup_next_to(real: &Path, text: &str) -> Result<PathBuf, String> {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let taken = |p: &Path| std::fs::symlink_metadata(p).is_ok();
    let mut target = PathBuf::from(format!("{}.kagent-bak-{stamp}", real.display()));
    let mut n = 1;
    while taken(&target) {
        target = PathBuf::from(format!("{}.kagent-bak-{stamp}-{n}", real.display()));
        n += 1;
    }
    home::write(&target, text, true).map_err(|e| format!("the backup failed ({e}): nothing was changed"))?;
    Ok(target)
}

/// The text of the resolved file `real`, opened without following a link.
fn read_text(real: &Path) -> Result<String, String> {
    match home::read(real) {
        Ok(Ok(t)) => Ok(t),
        Ok(Err(_)) => Err("cannot be read".into()),
        Err(why) => Err(why),
    }
}

/// The undo of an edited or removed file: the backup back to the resolved file, inside the folder the fix named.
fn restore_undo(real: &Path, backup: &Path) -> Value {
    json!({"kind": "user", "action": "restore_file", "path": real, "backup": backup, "root": real.parent()})
}

/// `path` with its folder resolved.
fn resolved(path: &Path) -> Result<PathBuf, String> {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else { return Err(format!("{} names no file", path.display())) };
    parent.canonicalize().map(|p| p.join(name)).map_err(|e| format!("{}: {e}", parent.display()))
}

fn valid_unit(u: &str) -> bool {
    !u.is_empty() && u.len() <= 200 && u.chars().all(|c| c.is_ascii_alphanumeric() || "@_.:-\\".contains(c))
}

async fn run_item(item: &Item, env: &Env, ctx: &ToolContext, runner: &dyn Runner, named: &[PathBuf]) -> Outcome {
    match item {
        Item::RemoveSession { file, expected_parent, groups } => {
            let real = match guard::check_in_home(file, expected_parent, &env.home) {
                Ok(r) => r,
                Err(e) => return skip(item, e),
            };
            let text = match read_text(&real) {
                Ok(t) => t,
                Err(e) => return skip(item, e),
            };
            let now = session::parse_session_groups(&text);
            let drop: Vec<String> = groups.iter().filter(|(g, c)| now.iter().any(|n| &n.0 == g && (n.2 == *c || (n.2.is_empty() && n.1 == *c)))).map(|(g, _)| g.clone()).collect();
            if drop.is_empty() {
                return skip(item, "the file changed since the scan: those entries are not there any more");
            }
            let backup = match backup_next_to(&real, &text) {
                Ok(b) => b,
                Err(e) => return skip(item, e),
            };
            let new = session::remove_groups(&text, &drop);
            // Written through the opened folder: a temporary file created new in it, renamed over the file.
            if let Err(e) = home::in_folder(&real).and_then(|(_dir, at)| crate::atomic::write(&at, new.as_bytes()).map_err(|e| e.to_string())) {
                return skip(item, format!("the write failed ({e}); the backup {} is intact", backup.display()));
            }
            let change = record(ctx, &format!("remove {} saved-session entries from {}", drop.len(), real.display()), json!({"kind": "user", "action": "health_edit", "path": real, "removedGroups": drop, "backup": backup}), Some(restore_undo(&real, &backup)), Some(format!("{} entries", now.len())), Some(format!("{} entries", now.len() - drop.len())), None);
            Outcome::Done { what: format!("removed {} saved-session entries from {} (backup {})", drop.len(), real.display(), backup.display()), change, freed: 0, moved: 0, pending: Some("the saved session is read at the next login".into()) }
        }
        Item::RemoveAutostart { file, expected_parent, .. } => {
            let real = match guard::check_in_home(file, expected_parent, &env.home) {
                Ok(r) => r,
                Err(e) => return skip(item, e),
            };
            let backup = match read_text(&real).and_then(|t| backup_next_to(&real, &t)) {
                Ok(b) => b,
                Err(e) => return skip(item, e),
            };
            // Removed through the opened folder: a folder swapped meanwhile is refused, a link is removed as a link.
            if let Err(e) = home::in_folder(&real).and_then(|(_dir, at)| std::fs::remove_file(at).map_err(|e| e.to_string())) {
                return skip(item, format!("{e}; the backup {} is intact", backup.display()));
            }
            let change = record(ctx, &format!("remove the autostart file {}", real.display()), json!({"kind": "user", "action": "health_remove", "path": real, "backup": backup}), Some(restore_undo(&real, &backup)), Some("present".into()), Some("removed".into()), None);
            Outcome::Done { what: format!("removed {} (backup {})", real.display(), backup.display()), change, freed: 0, moved: 0, pending: Some("autostart files are read at the next login".into()) }
        }
        Item::TrashPath { path, expected_parent, bytes, kind } => {
            let allowed = match kind {
                TrashKind::Cache => guard::is_known_cache(&env.home, path),
                TrashKind::CrashReport => {
                    let meta = std::fs::symlink_metadata(path);
                    use std::os::unix::fs::MetadataExt;
                    expected_parent == &env.crash_dir
                        && path.parent() == Some(env.crash_dir.as_path())
                        && path.file_name().is_some_and(|n| guard::is_dump_name(&n.to_string_lossy()))
                        && meta.as_ref().is_ok_and(|m| m.is_file() && m.uid() == env.uid && guard::dump_deletable(path, m.mtime(), env.now, named))
                }
            };
            if !allowed {
                return skip(item, "not on the list of what may be removed (known caches under the home, your own crash reports older than 7 days or named)");
            }
            // A cache must stay under the home folder through every link on the way; a crash report directly in the crash folder.
            let real = match kind {
                TrashKind::Cache => guard::check_in_home(path, expected_parent, &env.home),
                TrashKind::CrashReport => guard::check_in_parent(path, expected_parent).and_then(|()| resolved(path)),
            };
            let real = match real {
                Ok(r) => r,
                Err(e) => return skip(item, e),
            };
            if !home::existing_inside(&env.home, &env.trash) {
                return skip(item, format!("the trash folder {} leads outside your home folder: not followed", env.trash.display()));
            }
            let held = Holders::read(&env.proc_root).holding(path);
            if !held.is_empty() {
                return skip(item, format!("a running process holds it (pid {})", held.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(", ")));
            }
            // `real` is resolved (every folder on the way): the move goes through its folder, opened and compared with it.
            let Some(real_parent) = real.parent().map(Path::to_path_buf) else { return skip(item, "no folder") };
            match trash::trash(&real, &real_parent, &env.trash) {
                Ok(in_trash) => {
                    let undo = json!({"kind": "user", "action": "restore_moved", "from": in_trash, "to": real, "root": real.parent()});
                    let change = record(ctx, &format!("move {} to the trash", real.display()), json!({"kind": "user", "action": "health_trash", "path": real, "trashed": in_trash}), Some(undo), Some(real.display().to_string()), Some(in_trash.display().to_string()), None);
                    Outcome::Done { what: format!("moved {} ({}) to the trash", path.display(), human(*bytes)), change, freed: 0, moved: *bytes, pending: None }
                }
                Err(e) => skip(item, e),
            }
        }
        Item::DeleteRam { path, root, bytes } => {
            use std::os::unix::fs::MetadataExt;
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if !env.ram_roots.contains(root) || path.parent() != Some(root.as_path()) {
                return skip(item, "not directly in a RAM-backed folder");
            }
            if guard::leftover_pattern(&name).is_none() {
                return skip(item, "its name is not a known leftover pattern");
            }
            if let Err(e) = guard::check_in_parent(path, root) {
                return skip(item, e);
            }
            let Ok(meta) = std::fs::symlink_metadata(path) else { return skip(item, "gone") };
            if !meta.is_dir() || meta.uid() != env.uid {
                return skip(item, "not a folder of yours");
            }
            let held = Holders::read(&env.proc_root).holding(path);
            if !held.is_empty() {
                return skip(item, format!("a running process holds it (pid {})", held.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(", ")));
            }
            match std::fs::remove_dir_all(path) {
                Ok(()) => {
                    let change = record(ctx, &format!("delete the leftover folder {}", path.display()), json!({"kind": "user", "action": "health_delete", "path": path, "bytes": bytes}), None, Some(format!("{} in RAM", human(*bytes))), Some("deleted".into()), Some("RAM-backed: not undoable".into()));
                    Outcome::Done { what: format!("deleted {} ({})", path.display(), human(*bytes)), change, freed: *bytes, moved: 0, pending: None }
                }
                Err(e) => skip(item, e.to_string()),
            }
        }
        Item::ResetUserUnits { units } => {
            let units: Vec<&String> = units.iter().filter(|u| valid_unit(u)).collect();
            if units.is_empty() {
                return skip(item, "no valid unit name");
            }
            let mut argv = vec!["systemctl", "--user", "reset-failed"];
            argv.extend(units.iter().map(|u| u.as_str()));
            match runner.run(&argv).await {
                super::collect::Ran::Out(_) => {
                    let change = record(ctx, &format!("systemctl --user reset-failed ({} units)", units.len()), json!({"kind": "user", "action": "health_reset_failed", "units": units}), None, Some("failed".into()), Some("reset".into()), Some("a display flag: not undoable".into()));
                    Outcome::Done { what: format!("reset the failed state of {} user units", units.len()), change, freed: 0, moved: 0, pending: None }
                }
                super::collect::Ran::Missing(p) => skip(item, format!("{p} is not installed")),
                super::collect::Ran::Failed { text, .. } => skip(item, text.lines().next().unwrap_or("failed").to_string()),
            }
        }
    }
}

pub async fn execute(plan: &Plan, env: &Env, ctx: &ToolContext, runner: &dyn Runner, named: &[PathBuf]) -> Vec<Outcome> {
    let mut out = Vec::new();
    for item in &plan.items {
        out.push(run_item(item, env, ctx, runner, named).await);
    }
    out
}

/// The approval card for a fix: the plan from fresh facts.
pub async fn preview_fix(runner: &dyn Runner, env: &Env, id: &str, named: &[PathBuf]) -> String {
    let facts = super::collect::collect(runner, env, &super::areas_for(id)).await;
    match plan_fix(id, &facts, env, named) {
        Ok((plan, cause)) => super::fix::render_plan(&plan, &cause),
        Err(e) => format!("Nothing would change: {e}"),
    }
}

/// The whole fix of one cause: plan from fresh facts, execute, collect again, say what changed.
pub async fn fix_with(runner: &dyn Runner, env: &Env, ctx: &ToolContext, id: &str, named: &[PathBuf]) -> ToolOutput {
    let areas: Vec<Area> = super::areas_for(id);
    let facts = super::collect::collect(runner, env, &areas).await;
    let (plan, cause) = match plan_fix(id, &facts, env, named) {
        Ok(p) => p,
        Err(e) => return ToolOutput::not_done(&e, "run health scan and ask for the commands shown, or pick another cause"),
    };
    let before = cause.bytes;
    let outcomes = execute(&plan, env, ctx, runner, named).await;
    let (done, skipped): (Vec<&Outcome>, Vec<&Outcome>) = outcomes.iter().partition(|o| matches!(o, Outcome::Done { .. }));
    let mut text = format!("Fix {id}\n");
    let (mut freed, mut moved, mut pending) = (0, 0, Vec::new());
    for o in &outcomes {
        match o {
            Outcome::Done { what, change, freed: f, moved: m, pending: p } => {
                text.push_str(&format!("done: {what}{}\n", change.as_ref().map(|c| format!(" (change id {c}, undo_change)")).unwrap_or_default()));
                freed += f;
                moved += m;
                pending.extend(p.clone());
            }
            Outcome::Skipped { what, why } => text.push_str(&format!("skipped: {what} - {why}\n")),
        }
    }
    if done.is_empty() {
        return ToolOutput::not_done(&format!("every item of {id} was refused when it was checked again ({})", skipped.len()), "run health scan again; nothing was changed");
    }
    text.push_str(&format!("Freed at once: {}. Moved to the trash: {}.\n", human(freed), human(moved)));
    // The same collectors again for this cause.
    let (report, _) = super::scan_with(runner, env, &areas).await;
    match report.causes.iter().find(|c| c.id == id) {
        None => text.push_str(&format!("Re-check: {id} is not found any more.\n")),
        Some(c) => text.push_str(&format!("Re-check: {id} is still listed, {} -> {} ({} found). What is left: {}\n", human(before), human(c.bytes), c.count, c.actions.iter().map(|a| match a { Action::NoRoot { .. } => "a part KAgent can do".to_string(), Action::OwnerCommand { .. } => "commands for you".to_string(), Action::NotFixable { reason } => reason.clone() }).collect::<Vec<_>>().join("; "))),
    }
    super::merge_recheck(id, &report);
    pending.sort();
    pending.dedup();
    if pending.is_empty() && skipped.is_empty() {
        return ToolOutput { content: text, is_error: false, kind: ResultKind::Ok };
    }
    let missing = [pending.iter().map(|p| format!("not yet confirmed: {p}")).collect::<Vec<_>>().join("; "), if !skipped.is_empty() { format!("{} items were skipped", skipped.len()) } else { Default::default() }].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("; ");
    let mut o = ToolOutput::partial(&format!("{} of {} items done", done.len(), outcomes.len()), &missing, "ask the owner to restart the program or log in again, then run health scan to confirm");
    o.content = format!("{text}\n{}", o.content);
    o
}
