//! The sandbox (training.md section 6, workflows.md section 23): code KAgent did not write and does not trust runs here. One module for
//! the training validator (model-written samples: `Job`, `run`, `probe_mechanisms`) and the workflow engine's checks (`checks.rs`: the
//! task's folder at its own path, the owner's read-only grants of `grants.rs`, the network as his tick). No network, a private folder,
//! the system and the toolchain read-only, an allow-listed environment, limits, its own scope; the process group is killed at the end.
//! The mechanism is probed, and PROVEN (a connection to a listener of the host fails, the real home folder is not visible); if none
//! passes there is no sandbox, and nothing runs.

pub mod checks;
pub mod coder;
pub mod confine;
pub mod gitread;
pub mod grants;
pub mod speech;
pub mod sysrun;
pub mod worker;
pub mod worker_tools;

#[cfg(test)]
mod tests_strict;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Mechanism {
    Bwrap,
    Unshare,
}

impl Mechanism {
    pub fn name(self) -> &'static str {
        match self {
            Self::Bwrap => "bwrap",
            Self::Unshare => "unshare",
        }
    }

    /// Where the toolchain, the work folder and the target folder are inside.
    pub fn points(self) -> Points {
        match self {
            Self::Bwrap => Points { toolchain: "/toolchain", work: "/work", target: "/target" },
            Self::Unshare => Points { toolchain: "/mnt", work: "/srv", target: "/media" },
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Points {
    pub toolchain: &'static str,
    pub work: &'static str,
    pub target: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tried {
    pub name: String,
    pub ok: bool,
    pub why: String,
}

/// What the probe found.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Probe {
    pub mechanism: Option<Mechanism>,
    /// A systemd user scope for the memory and process limits works.
    pub scope: bool,
    pub tried: Vec<Tried>,
    /// What is missing, in words for the page, when no mechanism works.
    pub missing: Option<String>,
}

/// A short random name for a scope unit.
pub(crate) fn short_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..8].to_string()
}

pub const MISSING: &str = "No way to cut the network was found. Install `bubblewrap` (`bwrap`) or allow unprivileged user namespaces; KAgent will not run model-written code without it.";

/// The refusal of the strict sandbox (datasets.md section 8): data from the Hub runs only under bubblewrap.
pub const NEEDS_BWRAP: &str = "data from the Hugging Face Hub runs only inside bubblewrap: install `bubblewrap` (`bwrap`) and make it work here; the weaker unshare sandbox does not contain a hostile file, so it is not used for this";

/// The strict sandbox, for Hub data (datasets.md section 8, security work): the bwrap mechanism the probe proved, or the sentence. Under the
/// unshare fallback `/` stays writable for the owner's uid and `/run/user` is visible, so a hostile file is not contained there; every caller
/// that hands Hub data to a program asks here first, and `run_strict` asks again.
pub fn strict(probe: &Probe) -> Result<Mechanism, String> {
    match probe.mechanism {
        Some(Mechanism::Bwrap) => Ok(Mechanism::Bwrap),
        Some(Mechanism::Unshare) => Err(NEEDS_BWRAP.into()),
        None => Err(probe.missing.clone().unwrap_or_else(|| MISSING.into())),
    }
}

/// What one command may use and see.
#[derive(Debug, Clone)]
pub struct Job {
    pub argv: Vec<String>,
    pub work: PathBuf,
    pub target: Option<PathBuf>,
    pub toolchain: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    pub timeout: Duration,
    pub memory_mb: u32,
    pub tasks_max: u32,
}

#[derive(Debug, Clone, Default)]
pub struct Output {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    /// The sandbox itself could not start (its words, not the command's).
    pub broken: Option<String>,
}

const SYSTEM_DIRS: [&str; 5] = ["/usr", "/bin", "/sbin", "/lib", "/lib64"];
const ETC: [&str; 4] = ["/etc/alternatives", "/etc/ld.so.cache", "/etc/ld.so.conf", "/etc/ld.so.conf.d"];

/// The arguments that make the system visible, read-only: a directory is bound, a symlink of the host (`/bin` -> `usr/bin`) is made again.
pub(crate) fn system_args() -> Vec<String> {
    let mut a = Vec::new();
    for d in SYSTEM_DIRS {
        match std::fs::symlink_metadata(d) {
            Ok(m) if m.file_type().is_symlink() => {
                if let Ok(to) = std::fs::read_link(d) {
                    a.extend(["--symlink".into(), to.display().to_string(), d.to_string()]);
                }
            }
            Ok(_) => a.extend(["--ro-bind".into(), d.to_string(), d.to_string()]),
            Err(_) => {}
        }
    }
    for e in ETC {
        if Path::new(e).exists() {
            a.extend(["--ro-bind".into(), e.to_string(), e.to_string()]);
        }
    }
    a
}

/// The limits inside the sandbox: processes (per user namespace), cpu time, file size, no core files.
fn prlimit_args(job: &Job) -> Vec<String> {
    let have = std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("prlimit").is_file()));
    if !have {
        return Vec::new();
    }
    vec!["prlimit".into(), format!("--nproc={}", job.tasks_max), format!("--cpu={}", job.timeout.as_secs() + 5), "--fsize=1073741824".into(), "--core=0".into(), "--nofile=4096".into(), "--".into()]
}

/// The command line of `job` under `mechanism` (pure: what is run, nothing is started).
pub fn command_line(mechanism: Mechanism, job: &Job, home: &str) -> Vec<String> {
    let p = mechanism.points();
    let mut inner = prlimit_args(job);
    inner.extend(job.argv.iter().cloned());
    match mechanism {
        Mechanism::Bwrap => {
            let mut a: Vec<String> = ["bwrap", "--unshare-user", "--unshare-ipc", "--unshare-pid", "--unshare-net", "--unshare-uts", "--unshare-cgroup-try", "--die-with-parent", "--new-session", "--clearenv"].iter().map(|s| s.to_string()).collect();
            a.extend(system_args());
            a.extend(["--proc".into(), "/proc".into(), "--dev".into(), "/dev".into(), "--tmpfs".into(), "/tmp".into()]);
            if let Some(t) = &job.toolchain {
                a.extend(["--ro-bind".into(), t.display().to_string(), p.toolchain.into()]);
            }
            a.extend(["--bind".into(), job.work.display().to_string(), p.work.into()]);
            if let Some(t) = &job.target {
                a.extend(["--bind".into(), t.display().to_string(), p.target.into()]);
            }
            a.extend(["--remount-ro".into(), "/".into(), "--chdir".into(), p.work.into()]);
            for (k, v) in &job.env {
                a.extend(["--setenv".into(), k.clone(), v.clone()]);
            }
            a.push("--".into());
            a.extend(inner);
            a
        }
        Mechanism::Unshare => {
            // Mount points that exist on a plain system stand for the three folders; the home folder and /tmp are hidden by empty tmpfs.
            let script = "set -e\n[ -n \"$1\" ] && mount --rbind \"$1\" /mnt && mount -o remount,ro,bind /mnt 2>/dev/null || true\nmount --rbind \"$2\" /srv\n[ -n \"$3\" ] && mount --rbind \"$3\" /media || true\nmount -t tmpfs tmpfs \"$4\"\nmount -t tmpfs tmpfs /tmp\nmount -t tmpfs tmpfs /var/tmp 2>/dev/null || true\nmount -t tmpfs tmpfs /dev/shm 2>/dev/null || true\ncd /srv\nshift 4\nexec env -i \"$@\"";
            let mut a: Vec<String> = ["unshare", "--user", "--map-root-user", "--net", "--pid", "--fork", "--kill-child", "--mount", "--mount-proc", "--", "sh", "-c"].iter().map(|s| s.to_string()).collect();
            a.push(script.into());
            a.extend(["sh".into(), job.toolchain.as_ref().map(|t| t.display().to_string()).unwrap_or_default(), job.work.display().to_string(), job.target.as_ref().map(|t| t.display().to_string()).unwrap_or_default(), home.to_string()]);
            a.extend(job.env.iter().map(|(k, v)| format!("{k}={v}")));
            a.extend(inner);
            a
        }
    }
}

/// `systemd-run --user --scope` around `argv` with the memory and process limits.
pub(crate) fn scoped(argv: Vec<String>, unit: &str, memory_mb: u32, tasks_max: u32) -> Vec<String> {
    scoped_as(argv, unit, "KAgent training check", memory_mb, tasks_max)
}

/// The same scope with its own description. `argv` reaches the scope unchanged (`sysrun`).
pub(crate) fn scoped_as(argv: Vec<String>, unit: &str, description: &str, memory_mb: u32, tasks_max: u32) -> Vec<String> {
    scoped_with(argv, unit, description, memory_mb, tasks_max, sysrun::installed())
}

/// `scoped_as` with how the installed `systemd-run` is kept from expanding `argv` (pure, tested).
pub(crate) fn scoped_with(argv: Vec<String>, unit: &str, description: &str, memory_mb: u32, tasks_max: u32, how: sysrun::Expand) -> Vec<String> {
    let mut a: Vec<String> = ["systemd-run", "--user", "--scope", "--collect", "--quiet"].iter().map(|s| s.to_string()).collect();
    a.extend([format!("--unit={unit}"), format!("--description={description}"), format!("--property=MemoryMax={memory_mb}M"), "--property=MemorySwapMax=0".into(), format!("--property=TasksMax={tasks_max}")]);
    sysrun::line(a, argv, how)
}

/// The few variables the outer processes (systemd-run, bwrap) need; nothing of the daemon's own environment.
pub(crate) fn outer_env() -> Vec<(String, String)> {
    ["PATH", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS", "LANG"].iter().filter_map(|k| std::env::var(k).ok().map(|v| (k.to_string(), v))).collect()
}

pub(crate) async fn read_capped<R: tokio::io::AsyncRead + Unpin>(mut r: R) -> String {
    let mut kept = Vec::new();
    let mut buf = [0u8; 8192];
    while let Ok(n) = r.read(&mut buf).await {
        if n == 0 {
            break;
        }
        kept.extend_from_slice(&buf[..n]);
        if kept.len() > 200_000 {
            kept.drain(..kept.len() - 100_000);
        }
    }
    String::from_utf8_lossy(&kept).into_owned()
}

/// Run `job` in the sandbox: the process group ends with the call, whatever happens.
pub async fn run(probe: &Probe, job: &Job) -> Output {
    let Some(mechanism) = probe.mechanism else { return Output { broken: Some(MISSING.into()), ..Default::default() } };
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".into());
    let mut argv = command_line(mechanism, job, &home);
    let unit = format!("kagent-training-{}", short_id());
    if probe.scope {
        argv = scoped(argv, &unit, job.memory_mb, job.tasks_max);
    }
    run_argv(&argv, job.timeout, probe.scope.then_some(unit.as_str())).await
}

/// The bwrap line of `job` with each file of `ro` bound read-only at its fixed place inside (pure: nothing is started). The binds come after
/// the work folder's, so a place under it is covered, and before `/` is made read-only.
pub fn strict_line(job: &Job, home: &str, ro: &[(PathBuf, String)]) -> Vec<String> {
    let mut a = command_line(Mechanism::Bwrap, job, home);
    let at = a.iter().position(|x| x == "--remount-ro").unwrap_or(a.len());
    let binds: Vec<String> = ro.iter().flat_map(|(src, dst)| ["--ro-bind".to_string(), src.display().to_string(), dst.clone()]).collect();
    a.splice(at..at, binds);
    a
}

/// `run` for a program that reads Hub data: only in the strict sandbox (`strict`), the input files bound read-only (`strict_line`: no link and
/// no copy of them in a writable place); otherwise nothing is started and the output says why.
pub async fn run_strict(probe: &Probe, job: &Job, ro: &[(PathBuf, String)]) -> Output {
    if let Err(why) = strict(probe) {
        return Output { broken: Some(why), ..Default::default() };
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".into());
    let mut argv = strict_line(job, &home, ro);
    let unit = format!("kagent-training-{}", short_id());
    if probe.scope {
        argv = scoped(argv, &unit, job.memory_mb, job.tasks_max);
    }
    run_argv(&argv, job.timeout, probe.scope.then_some(unit.as_str())).await
}

pub(crate) async fn run_argv(argv: &[String], timeout: Duration, unit: Option<&str>) -> Output {
    run_argv_until(argv, timeout, unit, None).await
}

/// `run_argv` that also ends when `cancel` fires (a worker's call whose run was stopped): the group is killed, the scope stopped.
pub(crate) async fn run_argv_until(argv: &[String], timeout: Duration, unit: Option<&str>, cancel: Option<&tokio_util::sync::CancellationToken>) -> Output {
    crate::footprint::note_spawn(&argv[0]);
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..]).env_clear().envs(outer_env()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0).kill_on_drop(true);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return Output { broken: Some(format!("{} could not be started: {e}", argv[0])), ..Default::default() },
    };
    let pid = child.id().unwrap_or(0);
    let out = tokio::spawn(read_capped(child.stdout.take().expect("piped")));
    let err = tokio::spawn(read_capped(child.stderr.take().expect("piped")));
    let never = tokio_util::sync::CancellationToken::new();
    let cancel = cancel.unwrap_or(&never);
    let (code, timed_out, cancelled) = tokio::select! {
        r = tokio::time::timeout(timeout, child.wait()) => match r {
            Ok(Ok(status)) => (status.code(), false, false),
            Ok(Err(_)) => (None, false, false),
            Err(_) => (None, true, false),
        },
        _ = cancel.cancelled() => (None, false, true),
    };
    // Whatever is left of the group goes: the pid namespace dies with its first process, the group and the scope are ended too.
    if pid != 0 && (timed_out || cancelled || crate::tools::exec::group_alive(pid)) {
        crate::tools::exec::kill_group(pid, "KILL");
    }
    if let Some(u) = unit {
        let _ = Command::new("systemctl").args(["--user", "stop", &format!("{u}.scope")]).env_clear().envs(outer_env()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().await;
    }
    let _ = child.wait().await;
    let (stdout, stderr) = (tokio::time::timeout(Duration::from_secs(3), out).await.ok().and_then(Result::ok).unwrap_or_default(), tokio::time::timeout(Duration::from_secs(3), err).await.ok().and_then(Result::ok).unwrap_or_default());
    let broken = ["bwrap:", "unshare:", "systemd-run:", "Failed to"].iter().any(|p| stderr.starts_with(p)).then(|| stderr.lines().next().unwrap_or("the sandbox did not start").to_string());
    Output { code, stdout, stderr, timed_out, broken }
}

pub(crate) fn have(program: &str) -> bool {
    crate::tools::xdg::which(program).is_some()
}

/// The script the probe runs inside: can it reach the host's listener, and can it see the real home folder?
pub(crate) fn probe_script(port: u16, real_home: &str) -> String {
    format!("if (exec 3<>/dev/tcp/127.0.0.1/{port}) 2>/dev/null; then echo NET_OPEN; else echo NET_CUT; fi\nif [ -n \"$(ls -A '{real_home}' 2>/dev/null)\" ]; then echo HOME_VISIBLE; else echo HOME_HIDDEN; fi\n")
}

/// Which mechanism cuts the network and hides the home folder, shown rather than assumed.
pub async fn probe_mechanisms() -> Probe {
    let home = std::env::var("HOME").unwrap_or_default();
    let mut tried = Vec::new();
    let listener = match tokio::net::TcpListener::bind("127.0.0.1:0").await {
        Ok(l) => l,
        Err(e) => return Probe { mechanism: None, scope: false, tried, missing: Some(format!("the probe could not open a port on this machine ({e})")) },
    };
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
    let script = probe_script(port, &home);
    // The same script outside any sandbox must say that the net is open: else the probe proves nothing.
    let base = run_argv(&["bash".into(), "-c".into(), script.clone()], Duration::from_secs(10), None).await;
    if !base.stdout.contains("NET_OPEN") || home.is_empty() || !base.stdout.contains("HOME_VISIBLE") {
        return Probe { mechanism: None, scope: false, tried, missing: Some("the probe needs `bash` with /dev/tcp and a home folder to compare with".into()) };
    }
    let scope = have("systemd-run") && run_argv(&scoped(vec!["true".into()], &format!("kagent-training-probe-{}", short_id()), 256, 64), Duration::from_secs(10), None).await.code == Some(0);
    let mut found = None;
    for (mechanism, tool) in [(Mechanism::Bwrap, "bwrap"), (Mechanism::Unshare, "unshare")] {
        if !have(tool) {
            tried.push(Tried { name: mechanism.name().into(), ok: false, why: format!("{tool} is not installed") });
            continue;
        }
        let job = Job { argv: vec!["bash".into(), "-c".into(), script.clone()], work: std::env::temp_dir(), target: None, toolchain: None, env: vec![("PATH".into(), "/usr/bin:/bin".into())], timeout: Duration::from_secs(10), memory_mb: 256, tasks_max: 64 };
        let out = run_argv(&command_line(mechanism, &job, &home), job.timeout, None).await;
        let proven = out.stdout.contains("NET_CUT") && out.stdout.contains("HOME_HIDDEN");
        let why = if proven { "the network is cut and the home folder is hidden".to_string() } else if out.stdout.contains("NET_OPEN") || out.stdout.contains("HOME_VISIBLE") { format!("not enough: {}", out.stdout.trim().replace('\n', ", ")) } else { out.stderr.lines().next().unwrap_or("it did not run").to_string() };
        tried.push(Tried { name: mechanism.name().into(), ok: proven, why });
        if proven && found.is_none() {
            found = Some(mechanism);
        }
    }
    drop(listener);
    Probe { mechanism: found, scope, tried, missing: found.is_none().then(|| MISSING.to_string()) }
}

/// The cache of the probe: it runs at start and again at most once a minute.
pub struct Cached {
    at: std::sync::Mutex<Option<(Instant, Probe)>>,
}

impl Cached {
    pub fn new() -> Self {
        Self { at: std::sync::Mutex::new(None) }
    }

    pub async fn get(&self) -> Probe {
        if let Some((t, p)) = self.at.lock().unwrap().as_ref() {
            if t.elapsed() < Duration::from_secs(60) {
                return p.clone();
            }
        }
        let p = probe_mechanisms().await;
        *self.at.lock().unwrap() = Some((Instant::now(), p.clone()));
        p
    }
}

impl Default for Cached {
    fn default() -> Self {
        Self::new()
    }
}
