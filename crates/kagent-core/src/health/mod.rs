//! Health check and cleanup (docs/specs/health.md): find (read-only collectors and pure parsers),
//! explain (findings grouped by cause), act (fixes that need no root, after approval, each with a
//! backup and a journal entry). Nothing here runs root.

pub mod cleanup;
pub mod collect;
pub mod disk;
pub mod fix;
pub mod fix_exec;
pub mod group;
pub mod group_disk;
pub mod guard;
pub mod history;
pub mod kernels;
pub mod leftovers;
pub mod model;
pub mod own_temp;
pub mod parse;
pub mod procfs;
pub mod render;
pub mod rootcmds;
pub mod session;
pub mod trash;
pub mod usage;
pub mod usage_state;
pub mod walk;
pub mod weekly;

#[cfg(test)]
mod samples;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_leftovers;
#[cfg(test)]
mod tests_group;
#[cfg(test)]
mod tests_kernels;
#[cfg(test)]
mod tests_fix;
#[cfg(test)]
mod tests_never;
#[cfg(test)]
mod tests_fix_link;
#[cfg(test)]
mod tests_own_temp;

use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::Mutex;

pub use model::*;

use crate::tool::ToolContext;

/// Where the system keeps crash reports; health moves the owner's old ones to the trash from here.
pub const CRASH_DIR: &str = "/var/crash";

/// This machine, as the fixes and the grouping see it.
pub fn real_env(ctx: &ToolContext) -> Env {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let uid = std::fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(0);
    Env {
        trash: home.join(".local/share/Trash"),
        home,
        uid,
        now: chrono::Utc::now().timestamp(),
        pm: crate::platform::package_manager(),
        desktop: crate::platform::desktop(),
        proc_root: "/proc".into(),
        ram_roots: ram_roots(uid),
        crash_dir: CRASH_DIR.into(),
        own_journal_dir: ctx.services.as_ref().map(|s| s.journal.dir().to_path_buf()),
    }
}

/// `/tmp`, `/dev/shm` and the runtime folder, those of them that are really RAM (a `/tmp` on disk is not
/// scanned: a leftover there is a disk folder, and the trash is the only way out of it).
pub fn ram_roots(uid: u32) -> Vec<PathBuf> {
    let mounts = parse::parse_ram_mounts(&std::fs::read_to_string("/proc/self/mounts").unwrap_or_default());
    ["/tmp".to_string(), "/dev/shm".to_string(), format!("/run/user/{uid}")].into_iter().map(PathBuf::from).filter(|p| mounts.contains(p)).collect()
}

/// The areas a cause's id belongs to: a fix re-checks only these.
pub fn areas_for(id: &str) -> Vec<collect::Area> {
    use collect::Area::*;
    match id.split(':').next().unwrap_or("") {
        "crash" => vec![Crashes],
        "units" => vec![Units],
        "disk" => vec![Disk, Crashes],
        "ram" | "mem" => vec![Memory],
        "kagent" => vec![Memory, Own],
        _ => collect::ALL_AREAS.to_vec(),
    }
}

pub async fn scan_with(r: &dyn collect::Runner, env: &Env, areas: &[collect::Area]) -> (Report, Facts) {
    let started = std::time::Instant::now();
    let facts = collect::collect(r, env, areas).await;
    let report = Report {
        scanned_at: chrono::Utc::now().to_rfc3339(),
        took_ms: started.elapsed().as_millis() as u64,
        causes: group::group_causes(&facts, env),
        unavailable: group::unavailable(&facts),
    };
    (report, facts)
}

static LAST: Mutex<Option<Report>> = Mutex::new(None);

/// The last full scan of this daemon run (in memory).
pub fn last_report() -> Option<Report> {
    LAST.lock().unwrap().clone()
}

/// After a fix: the causes of the re-checked areas replace those of the last scan (the rest is kept).
pub fn merge_recheck(id: &str, fresh: &Report) {
    let family = id.split(':').next().unwrap_or("");
    let mut last = LAST.lock().unwrap();
    let Some(r) = last.as_mut() else { return };
    r.causes.retain(|c| c.id.split(':').next() != Some(family));
    r.causes.extend(fresh.causes.iter().filter(|c| c.id.split(':').next() == Some(family)).cloned());
    r.causes.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(b.count.cmp(&a.count)).then(a.id.cmp(&b.id)));
}

/// The report as a file (the weekly check keeps its scan across a restart, health.md 9.3). Written whole.
pub fn save_report(path: &std::path::Path, r: &Report) -> std::io::Result<()> {
    crate::atomic::write_with(path, &serde_json::to_vec(r).map_err(std::io::Error::other)?, crate::atomic::Options::PRIVATE)
}

/// The report of a file; a missing or unreadable file is `None` (never an error at start).
pub fn load_report(path: &std::path::Path) -> Option<Report> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// At the start of the daemon: the saved report is the last one, unless a scan of this run is already there.
pub fn restore_report(path: &std::path::Path) -> bool {
    let mut last = LAST.lock().unwrap();
    if last.is_some() {
        return false;
    }
    *last = load_report(path);
    last.is_some()
}

pub fn remember(r: &Report) {
    *LAST.lock().unwrap() = Some(r.clone());
}

/// A full scan on this machine; remembered as the last one.
pub async fn scan(ctx: &ToolContext) -> Report {
    let env = real_env(ctx);
    let (report, _) = scan_with(&collect::ExecRunner::new(ctx), &env, collect::ALL_AREAS).await;
    remember(&report);
    report
}
