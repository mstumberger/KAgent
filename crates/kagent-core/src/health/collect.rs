//! The collectors: each runs one read-only command (through a `Runner`, so a test answers from a
//! recorded sample) or reads files, and hands the text to a pure parser. A program that is missing,
//! or a command that failed, is "not available here" - never an error and never an empty success.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use async_trait::async_trait;

use super::guard;
use super::model::*;
use super::parse;
use super::procfs::{self, within};
use super::session;
use super::walk;
use crate::platform::PackageManager;
use crate::tool::ToolContext;

/// What a command did.
#[derive(Debug, Clone)]
pub enum Ran {
    /// The program is not installed.
    Missing(String),
    Failed { code: Option<i32>, text: String },
    Out(String),
}

#[async_trait]
pub trait Runner: Send + Sync {
    async fn run(&self, argv: &[&str]) -> Ran;
    /// Whether the program can be found (the cleanup groups choose a tool's own command only when the tool is there).
    fn has(&self, program: &str) -> bool {
        in_path(program)
    }
}

/// Runs through the exec helper: niced, with a timeout and an output cap.
pub struct ExecRunner {
    ctx: ToolContext,
    /// Where programs are looked up instead of `PATH` (tests put fake programs in a temporary folder).
    search: Option<Vec<PathBuf>>,
}

impl ExecRunner {
    pub fn new(ctx: &ToolContext) -> Self {
        let mut c = ctx.clone();
        c.timeout = std::time::Duration::from_secs(20);
        c.max_output_bytes = 512_000;
        Self { ctx: c, search: None }
    }

    /// A longer timeout, for a command that may take minutes (`cargo clean`).
    pub fn timeout(mut self, secs: u64) -> Self {
        self.ctx.timeout = std::time::Duration::from_secs(secs);
        self
    }

    /// Look programs up in these folders only (the real `PATH` is not read).
    pub fn search_path(mut self, dirs: Vec<PathBuf>) -> Self {
        self.search = Some(dirs);
        self
    }

    fn find(&self, program: &str) -> Option<String> {
        match &self.search {
            Some(dirs) if !program.contains('/') => dirs.iter().map(|d| d.join(program)).find(|p| p.is_file()).map(|p| p.display().to_string()),
            _ => in_path(program).then(|| program.to_string()),
        }
    }
}

/// The program is in `PATH` (or is a path that exists).
pub fn in_path(program: &str) -> bool {
    if program.contains('/') {
        return Path::new(program).exists();
    }
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(program).is_file()))
}

#[async_trait]
impl Runner for ExecRunner {
    fn has(&self, program: &str) -> bool {
        self.find(program).is_some()
    }

    async fn run(&self, argv: &[&str]) -> Ran {
        let Some(program) = argv.first() else { return Ran::Failed { code: None, text: "empty command".into() } };
        // The one command runner of this module: it never runs root, whether or not the program exists.
        if guard::is_root_program(&argv.iter().map(|s| s.to_string()).collect::<Vec<_>>()) {
            return Ran::Failed { code: None, text: "a root command is never run by the health check".into() };
        }
        let Some(found) = self.find(program) else { return Ran::Missing(program.to_string()) };
        let mut full: Vec<String> = vec!["nice".into(), "-n".into(), "19".into(), found];
        full.extend(argv.iter().skip(1).map(|s| s.to_string()));
        match super::super::tools::exec::exec(&self.ctx, &full).run().await {
            Err(e) => Ran::Failed { code: None, text: format!("{e:#}") },
            Ok(r) if r.timed_out => Ran::Failed { code: None, text: "timed out".into() },
            Ok(r) if r.success() => Ran::Out(r.stdout),
            Ok(r) => Ran::Failed { code: r.code, text: format!("{}{}", r.stderr, r.stdout) },
        }
    }
}

fn first_line(t: &str) -> String {
    t.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("no output").chars().take(160).collect()
}

/// Turn a command's result into a probe: `parse` on the output, "not available here" otherwise.
fn probe<T>(command: &str, ran: Ran, parse: impl FnOnce(&str) -> Result<T, String>) -> Probe<T> {
    match ran {
        Ran::Missing(p) => Probe::na(command, format!("{p} is not installed")),
        Ran::Failed { text, .. } => Probe::na(command, format!("the command failed: {}", first_line(&text))),
        Ran::Out(out) => match parse(&out) {
            Ok(v) => Probe::ok(command, v),
            Err(e) => Probe::na(command, format!("its output could not be read: {e}")),
        },
    }
}

pub async fn collect_crashes(r: &dyn Runner) -> Probe<Vec<CoreEntry>> {
    let cmd = "coredumpctl list --json=short --since=-30d";
    match r.run(&["coredumpctl", "list", "--json=short", "--since=-30d", "--no-pager"]).await {
        // coredumpctl exits 1 with this text when the journal has none: a real, empty answer.
        Ran::Failed { text, .. } if text.contains("No coredumps found") => Probe::ok(cmd, vec![]),
        ran => probe(cmd, ran, parse::parse_coredumps),
    }
}

async fn failed_units(r: &dyn Runner, user: bool) -> Probe<Vec<FailedUnit>> {
    let scope: &[&str] = if user { &["--user"] } else { &[] };
    let mut argv = vec!["systemctl"];
    argv.extend(scope);
    argv.extend(["--failed", "--no-legend", "--plain", "--no-pager"]);
    let cmd = format!("systemctl{} --failed", if user { " --user" } else { "" });
    let mut p = probe(&cmd, r.run(&argv).await, |o| Ok(parse::parse_failed_units(o)));
    if let Some(units) = p.value.as_mut() {
        for u in units.iter_mut().take(10) {
            let mut a = vec!["systemctl"];
            a.extend(scope);
            a.extend(["show", "-p", "StateChangeTimestamp", "--value", u.name.as_str()]);
            if let Ran::Out(o) = r.run(&a).await {
                u.since = parse::parse_state_change(&o);
            }
        }
    }
    p
}

pub async fn collect_failed(r: &dyn Runner) -> (Probe<Vec<FailedUnit>>, Probe<Vec<FailedUnit>>) {
    (failed_units(r, false).await, failed_units(r, true).await)
}

pub async fn collect_journal(r: &dyn Runner) -> Probe<u64> {
    probe("journalctl --disk-usage", r.run(&["journalctl", "--disk-usage"]).await, |o| parse::parse_journal_usage(o).ok_or_else(|| first_line(o)))
}

pub async fn collect_containers(r: &dyn Runner) -> Probe<Vec<ContainerUsage>> {
    let mut last: Option<Probe<Vec<ContainerUsage>>> = None;
    for (tool, argv) in [("docker", vec!["docker", "system", "df", "--format", "{{json .}}"]), ("podman", vec!["podman", "system", "df", "--format", "json"])] {
        let cmd = format!("{tool} system df");
        let p = probe(&cmd, r.run(&argv).await, |o| parse::parse_container_df(tool, o));
        if p.value.is_some() {
            return p;
        }
        // A tool that is installed but failed is a better reason than "not installed".
        if last.as_ref().is_none_or(|l| l.unavailable.as_deref().is_some_and(|u| u.ends_with("is not installed"))) {
            last = Some(p);
        }
    }
    match last {
        Some(p) if !p.unavailable.as_deref().unwrap_or("").ends_with("is not installed") => p,
        _ => Probe::na("docker system df", "no container tool (docker, podman) is installed"),
    }
}

pub fn pkg_cache_path(pm: PackageManager) -> Option<PathBuf> {
    match pm {
        PackageManager::Apt => Some("/var/cache/apt/archives".into()),
        PackageManager::Dnf => ["/var/cache/libdnf5", "/var/cache/dnf"].iter().map(PathBuf::from).find(|p| p.exists()).or(Some("/var/cache/libdnf5".into())),
        PackageManager::Pacman => Some("/var/cache/pacman/pkg".into()),
        PackageManager::Unknown => None,
    }
}

pub fn collect_pkg_cache(env: &Env, path: Option<PathBuf>) -> Probe<PkgCache> {
    let Some(path) = path else { return Probe::na("package cache", "no known package manager") };
    let cmd = format!("size of {}", path.display());
    if let Err(e) = std::fs::read_dir(&path) {
        return Probe::na(cmd, format!("cannot read {}: {e}", path.display()));
    }
    Probe::ok(cmd, PkgCache { manager: env.pm, bytes: walk::size_of(&path, Some(within(10))).bytes, path })
}

pub fn collect_trash(env: &Env) -> Probe<u64> {
    let cmd = format!("size of {}", env.trash.display());
    if !env.trash.exists() {
        return Probe::ok(cmd, 0);
    }
    Probe::ok(cmd, walk::size_of(&env.trash.join("files"), Some(within(10))).bytes)
}

/// The known caches that exist, with their sizes.
pub fn collect_caches(env: &Env) -> Probe<Vec<SizedPath>> {
    let mut paths: Vec<PathBuf> = guard::KNOWN_CACHES.iter().map(|c| env.home.join(c)).collect();
    if let Ok(rd) = std::fs::read_dir(env.home.join(".cache")) {
        paths.extend(rd.flatten().map(|e| e.path()).filter(|p| guard::is_known_cache(&env.home, p)));
    }
    let deadline = within(10);
    let rows: Vec<SizedPath> = paths
        .into_iter()
        .filter(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()))
        .map(|p| SizedPath { bytes: walk::size_of(&p, Some(deadline)).bytes, path: p })
        .collect();
    Probe::ok("size of the known caches under the home", rows)
}

pub fn collect_home_big(env: &Env) -> Probe<(Vec<SizedPath>, bool)> {
    Probe::ok("largest folders under the home (depth 2, 12 s)", walk::largest(&env.home, 2, 15, within(12)))
}

/// Crash reports of `/var/crash` (`*.crash` and cores).
pub fn collect_crash_reports(env: &Env) -> Probe<Vec<DumpFile>> {
    let cmd = format!("files in {}", env.crash_dir.display());
    let rd = match std::fs::read_dir(&env.crash_dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Probe::ok(cmd, vec![]),
        Err(e) => return Probe::na(cmd, format!("cannot read {}: {e}", env.crash_dir.display())),
    };
    let rows = rd
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok().filter(|m| m.is_file())?;
            let name = e.file_name().to_string_lossy().to_string();
            guard::is_dump_name(&name).then(|| DumpFile { path: e.path(), bytes: m.blocks() * 512, mtime: m.mtime(), uid: m.uid(), program: parse::parse_crash_name(&name) })
        })
        .collect();
    Probe::ok(cmd, rows)
}

pub fn collect_ram(env: &Env, holders: &procfs::Holders) -> Probe<Vec<RamEntry>> {
    let roots: Vec<String> = env.ram_roots.iter().map(|r| r.display().to_string()).collect();
    Probe::ok(format!("entries of {} and the processes that hold them", roots.join(", ")), procfs::read_ram_entries(&env.ram_roots, holders, within(10)))
}

pub fn collect_mem(env: &Env) -> Probe<MemInfo> {
    let path = env.proc_root.join("meminfo");
    match std::fs::read_to_string(&path) {
        Ok(t) if parse::parse_meminfo(&t).total_kb > 0 => Probe::ok("/proc/meminfo", parse::parse_meminfo(&t)),
        _ => Probe::na("/proc/meminfo", "cannot be read"),
    }
}

/// Entries of KAgent's old change journals (older than 180 days).
pub fn collect_own_journals(env: &Env) -> Probe<OldJournals> {
    let Some(dir) = &env.own_journal_dir else { return Probe::na("the change journal", "no change journal in this context") };
    let limit = env.now - 180 * 86_400;
    let mut old = OldJournals::default();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if let Ok(m) = std::fs::symlink_metadata(e.path()) {
                if m.mtime() < limit && e.file_name().to_string_lossy().starts_with("chg_") {
                    old.count += e.path().extension().is_some_and(|x| x == "json") as u64;
                    old.bytes += walk::size_of(&e.path(), None).bytes;
                }
            }
        }
    }
    Probe::ok(format!("change journal in {}", dir.display()), old)
}

/// The parts of the machine a run looks at; a fix re-checks only its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    Crashes,
    Units,
    Disk,
    Memory,
    Own,
}

pub const ALL_AREAS: &[Area] = &[Area::Crashes, Area::Units, Area::Disk, Area::Memory, Area::Own];

/// A probe of an area that was not asked for: it has no reason, so the report does not list it.
fn skipped<T>() -> Probe<T> {
    Probe { command: String::new(), value: None, unavailable: None }
}

pub async fn collect(r: &dyn Runner, env: &Env, areas: &[Area]) -> Facts {
    let has = |a: Area| areas.contains(&a);
    let (failed_system, failed_user) = if has(Area::Units) { collect_failed(r).await } else { (skipped(), skipped()) };
    let holders = if has(Area::Memory) || has(Area::Own) { procfs::Holders::read(&env.proc_root) } else { Default::default() };
    Facts {
        crashes: if has(Area::Crashes) { collect_crashes(r).await } else { skipped() },
        crash_reports: if has(Area::Crashes) { collect_crash_reports(env) } else { skipped() },
        failed_system,
        failed_user,
        journal_bytes: if has(Area::Disk) { collect_journal(r).await } else { skipped() },
        pkg_cache: if has(Area::Disk) { collect_pkg_cache(env, pkg_cache_path(env.pm)) } else { skipped() },
        containers: if has(Area::Disk) { collect_containers(r).await } else { skipped() },
        flatpak: if has(Area::Disk) { super::leftovers::collect_flatpak(r).await } else { skipped() },
        snap: if has(Area::Disk) { super::leftovers::collect_snap(r, Path::new(super::leftovers::SNAP_DIR)).await } else { skipped() },
        kernels: if has(Area::Disk) { super::kernels::collect_kernels(r, env.pm, std::fs::read_to_string(env.proc_root.join("sys/kernel/osrelease")).unwrap_or_default().trim(), Path::new(super::kernels::MODULES_DIR)).await } else { skipped() },
        trash: if has(Area::Disk) { collect_trash(env) } else { skipped() },
        caches: if has(Area::Disk) { collect_caches(env) } else { skipped() },
        home_big: if has(Area::Disk) { collect_home_big(env) } else { skipped() },
        ram: if has(Area::Memory) || has(Area::Own) { collect_ram(env, &holders) } else { skipped() },
        mem: if has(Area::Memory) { collect_mem(env) } else { skipped() },
        procs: if has(Area::Memory) { Probe::ok("largest processes by resident memory", procfs::read_procs(&env.proc_root, 5)) } else { skipped() },
        swap: if has(Area::Memory) { Probe::ok("VmSwap of /proc/<pid>/status", crate::platform::procmem::read_swap(&env.proc_root)) } else { skipped() },
        session: if has(Area::Crashes) { Probe::ok("autostart and saved-session entries", session::read_session(&env.home)) } else { skipped() },
        own_journals: if has(Area::Own) { collect_own_journals(env) } else { skipped() },
    }
}
