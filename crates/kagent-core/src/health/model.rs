//! The data of the health check (docs/specs/health.md): what the collectors found (`Facts`) and
//! what the report says about it (`Cause`, `Action`).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::platform::{Desktop, PackageManager};

/// What one collector found: the command it ran (or the file it read) and either a value or the
/// reason it is "not available here". Never an empty success for a command that did not run.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Probe<T> {
    pub command: String,
    pub value: Option<T>,
    pub unavailable: Option<String>,
}

impl<T> Probe<T> {
    pub fn ok(command: impl Into<String>, value: T) -> Self {
        Self { command: command.into(), value: Some(value), unavailable: None }
    }
    pub fn na(command: impl Into<String>, reason: impl Into<String>) -> Self {
        Self { command: command.into(), value: None, unavailable: Some(reason.into()) }
    }
    pub fn get(&self) -> Option<&T> {
        self.value.as_ref()
    }
}

/// One row of `coredumpctl list --json=short`.
#[derive(Debug, Clone, PartialEq)]
pub struct CoreEntry {
    /// Unix seconds.
    pub time: i64,
    pub pid: u32,
    pub uid: u32,
    pub sig: i32,
    pub corefile: String,
    pub exe: String,
    pub size: u64,
}

impl CoreEntry {
    pub fn program(&self) -> String {
        base_name(&self.exe)
    }
}

pub fn base_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}

#[derive(Debug, Clone, PartialEq)]
pub struct FailedUnit {
    pub name: String,
    pub description: String,
    /// `systemctl show -p StateChangeTimestamp`, as printed; empty when unknown.
    pub since: String,
}

/// A file of a dump folder (`/var/crash`, `/var/lib/systemd/coredump`).
#[derive(Debug, Clone, PartialEq)]
pub struct DumpFile {
    pub path: PathBuf,
    pub bytes: u64,
    pub mtime: i64,
    pub uid: u32,
    pub program: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContainerUsage {
    pub tool: String,
    /// `Images`, `Containers`, `Local Volumes`, `Build Cache`.
    pub kind: String,
    pub size: u64,
    pub reclaimable: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SizedPath {
    pub path: PathBuf,
    pub bytes: u64,
}

/// An entry of a RAM-backed folder (`/tmp`, `/dev/shm`).
#[derive(Debug, Clone, PartialEq)]
pub struct RamEntry {
    pub path: PathBuf,
    pub uid: u32,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub bytes: u64,
    /// The known leftover pattern it matches (`guard::LEFTOVER_PATTERNS`), if any.
    pub pattern: Option<String>,
    /// The name prefix it is grouped by.
    pub prefix: String,
    /// Pids of the live processes that hold it.
    pub held_by: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct MemInfo {
    pub total_kb: u64,
    pub available_kb: u64,
    pub swap_total_kb: u64,
    pub swap_free_kb: u64,
    pub ram_backed_kb: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProcMem {
    pub pid: u32,
    pub name: String,
    pub rss_kb: u64,
}

/// A saved-session group or an autostart entry that restores a program at login.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionEntry {
    pub kind: SessionKind,
    /// The file that holds it.
    pub file: PathBuf,
    /// The group name inside a session file (`1`), empty for an autostart file.
    pub group: String,
    pub name: String,
    pub command: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    Autostart,
    SavedSession,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PkgCache {
    pub manager: PackageManager,
    pub path: PathBuf,
    pub bytes: u64,
}

/// A flatpak runtime nobody uses or a disabled (old) snap revision: what it is, where it lives and its size.
#[derive(Debug, Clone, PartialEq)]
pub struct Leftover {
    /// `org.gnome.Platform//45` or `core22`.
    pub name: String,
    /// `system` or `user` (flatpak), the revision number (snap).
    pub detail: String,
    pub bytes: u64,
}

/// KAgent's own old change journals: how many and how big.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OldJournals {
    pub count: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone)]
pub struct Facts {
    pub crashes: Probe<Vec<CoreEntry>>,
    pub crash_reports: Probe<Vec<DumpFile>>,
    pub failed_system: Probe<Vec<FailedUnit>>,
    pub failed_user: Probe<Vec<FailedUnit>>,
    pub journal_bytes: Probe<u64>,
    pub pkg_cache: Probe<PkgCache>,
    pub containers: Probe<Vec<ContainerUsage>>,
    /// Unused flatpak runtimes (candidates: `flatpak uninstall --unused` decides).
    pub flatpak: Probe<Vec<Leftover>>,
    /// Disabled (old) snap revisions.
    pub snap: Probe<Vec<Leftover>>,
    /// Old kernels: neither the running one nor the newest installed (docs/specs/health.md section 2).
    pub kernels: Probe<Vec<Leftover>>,
    pub trash: Probe<u64>,
    pub caches: Probe<Vec<SizedPath>>,
    /// The largest folders under the home; the second value says the time limit cut the walk.
    pub home_big: Probe<(Vec<SizedPath>, bool)>,
    pub ram: Probe<Vec<RamEntry>>,
    pub mem: Probe<MemInfo>,
    pub procs: Probe<Vec<ProcMem>>,
    /// Swap held per program, from `VmSwap` of every process.
    pub swap: Probe<crate::platform::procmem::SwapUse>,
    pub session: Probe<Vec<SessionEntry>>,
    pub own_journals: Probe<OldJournals>,
}

/// What the grouping and the fixes need to know about this machine (all of it is injected, so tests
/// run on temporary folders).
#[derive(Debug, Clone)]
pub struct Env {
    pub home: PathBuf,
    pub uid: u32,
    /// Unix seconds.
    pub now: i64,
    pub pm: PackageManager,
    pub desktop: Desktop,
    pub proc_root: PathBuf,
    pub ram_roots: Vec<PathBuf>,
    pub trash: PathBuf,
    pub crash_dir: PathBuf,
    pub own_journal_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    pub command: String,
    pub count: Option<u64>,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnerCmd {
    pub text: String,
    pub root: bool,
    pub why: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    /// KAgent does it after approval (`health {action: "fix"}`).
    NoRoot { what: String, reversible: bool },
    /// Commands shown for the owner to copy; never run by KAgent.
    OwnerCommand { commands: Vec<OwnerCmd> },
    NotFixable { reason: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cause {
    pub id: String,
    pub title: String,
    pub area: String,
    pub count: u64,
    pub bytes: u64,
    pub confidence: Confidence,
    pub summary: String,
    pub evidence: Vec<Evidence>,
    pub items: Vec<String>,
    pub actions: Vec<Action>,
}

impl Cause {
    pub fn has_no_root(&self) -> bool {
        self.actions.iter().any(|a| matches!(a, Action::NoRoot { .. }))
    }
}

/// An area that could not be read: "not available here".
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Unavailable {
    pub area: String,
    pub command: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// RFC 3339.
    pub scanned_at: String,
    pub took_ms: u64,
    pub causes: Vec<Cause>,
    pub unavailable: Vec<Unavailable>,
}
