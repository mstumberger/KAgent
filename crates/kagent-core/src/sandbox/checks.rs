//! The sandbox of a workflow check (workflows.md section 23.3, security work): `bwrap` only, the task's folder read-write at its own
//! path, the repository's git folder read-only with a stripped config, the owner's grants read-only with credential files masked, the
//! rest of the home folder, `/run` and the main checkout absent, the network only with the owner's tick, a new PID namespace, no new
//! privileges, no nested user namespace, a new session, the limits of the training sandbox. The state is probed and proven, never assumed.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;

use super::grants::{masks, Forbidden};
use super::{outer_env, probe_script, run_argv, scoped_as, short_id, system_args};

/// The limits of a check (23.3).
pub const MEMORY_MB: u32 = 8192;
pub const TASKS_MAX: u32 = 4096;
pub const TMP_MB: u64 = 1024;

/// Files of `/etc` a check may read (each when it exists).
const ETC_MORE: [&str; 10] = ["/etc/passwd", "/etc/group", "/etc/nsswitch.conf", "/etc/hosts", "/etc/resolv.conf", "/etc/localtime", "/etc/ssl", "/etc/ca-certificates", "/etc/pki", "/etc/gitconfig"];

/// Variables that point outside the sandbox or at the owner's session: never passed to a sandboxed check, whatever a check lists.
pub const DENIED_ENV: [&str; 10] = ["SSH_AUTH_SOCK", "SSH_AGENT_PID", "GPG_AGENT_INFO", "DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR", "DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY", "PULSE_SERVER", "TMPDIR"];

/// Is the sandbox there for checks on this machine?
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub available: bool,
    /// `bubblewrap`
    pub tool: String,
    /// `0.11.1`
    pub version: String,
    /// A systemd user scope gives the memory and process limits.
    pub scope: bool,
    /// Why not, in words for the page.
    pub reason: String,
    #[serde(skip)]
    pub program: PathBuf,
}

impl State {
    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self { reason: reason.into(), ..Default::default() }
    }

    /// `bubblewrap 0.11.1`
    pub fn label(&self) -> String {
        format!("{} {}", self.tool, self.version).trim().to_string()
    }
}

/// One check to run in the sandbox.
#[derive(Debug, Clone)]
pub struct CheckJob {
    pub argv: Vec<String>,
    /// Canonical, inside `root`.
    pub cwd: PathBuf,
    /// The task's folder (the worktree, or the project): read-write at its own path.
    pub root: PathBuf,
    /// Canonical and validated (grants.rs): read-only at their own paths.
    pub grants: Vec<PathBuf>,
    /// Real paths inside `root` that are read-only: the protected paths of a worker's run (workflows.md section 31.4).
    pub read_only: Vec<PathBuf>,
    pub network: bool,
    /// The allowed environment (the caller's list; `DENIED_ENV` is dropped here again).
    pub env: Vec<(String, String)>,
    /// The deny list and the home folder (kept as `HOME`, holding only the grants).
    pub forbidden: Forbidden,
    pub timeout: Duration,
    pub memory_mb: u32,
    pub tasks_max: u32,
    /// A private folder of the host for the stripped git config; the caller removes it.
    pub scratch: PathBuf,
}

/// Where a folder's git data is: the `.git` entry of `root` and the repository's common git folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitLayout {
    pub dotgit: PathBuf,
    pub common: PathBuf,
}

/// `root/.git` as a folder (a repository) or a file `gitdir: ...` (a linked worktree, whose `commondir` names the common folder).
pub fn git_layout(root: &Path) -> Option<GitLayout> {
    let dotgit = root.join(".git");
    let meta = std::fs::symlink_metadata(&dotgit).ok()?;
    if meta.is_dir() {
        return Some(GitLayout { common: std::fs::canonicalize(&dotgit).ok()?, dotgit });
    }
    if !meta.is_file() {
        return None;
    }
    let text = std::fs::read_to_string(&dotgit).ok()?;
    let gitdir = text.lines().find_map(|l| l.strip_prefix("gitdir:")).map(str::trim)?;
    let gitdir = std::fs::canonicalize(root.join(gitdir)).ok()?;
    let common = match std::fs::read_to_string(gitdir.join("commondir")) {
        Ok(c) => std::fs::canonicalize(gitdir.join(c.trim())).ok()?,
        Err(_) => gitdir,
    };
    Some(GitLayout { dotgit, common })
}

/// The repository's config with only what git needs to read it: `core.repositoryformatversion`, `core.bare` and `[extensions]`. A
/// remote URL with a token, `http.extraHeader`, includes, hooks and filters are not in it.
pub fn stripped_config(text: &str) -> String {
    let mut out = String::new();
    let mut section = String::new();
    let mut core: Vec<String> = Vec::new();
    let mut ext: Vec<String> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') {
            section = line.trim_start_matches('[').split([']', ' ', '"']).next().unwrap_or_default().to_ascii_lowercase();
            continue;
        }
        let key = line.split('=').next().unwrap_or_default().trim().to_ascii_lowercase();
        let value = line.split_once('=').map(|(_, v)| v.trim()).unwrap_or("true");
        let plain = !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') && !value.contains(['\\', '"']);
        if !plain {
            continue;
        }
        match section.as_str() {
            "core" if key == "repositoryformatversion" || key == "bare" => core.push(format!("\t{key} = {value}")),
            "extensions" => ext.push(format!("\t{key} = {value}")),
            _ => {}
        }
    }
    if !core.is_empty() {
        out.push_str(&format!("[core]\n{}\n", core.join("\n")));
    }
    if !ext.is_empty() {
        out.push_str(&format!("[extensions]\n{}\n", ext.join("\n")));
    }
    out
}

fn s(p: &Path) -> String {
    p.display().to_string()
}

/// The environment inside: the caller's list without `DENIED_ENV`, `TMPDIR=/tmp`, `XDG_CACHE_HOME=/tmp/.cache`, `HOME` the home folder.
pub fn inner_env(env: &[(String, String)], home: &Path) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = env.iter().filter(|(k, _)| !DENIED_ENV.contains(&k.as_str()) && k != "HOME" && k != "XDG_CACHE_HOME").cloned().collect();
    out.push(("HOME".into(), s(home)));
    out.push(("TMPDIR".into(), "/tmp".into()));
    out.push(("XDG_CACHE_HOME".into(), "/tmp/.cache".into()));
    out
}

/// The `bwrap` command line of `job` (no wrapper): `program` is the proven `bwrap`. Writes the stripped git config into `job.scratch`.
pub fn bwrap_line(program: &Path, job: &CheckJob) -> Result<Vec<String>, String> {
    let mut a: Vec<String> = vec![s(program)];
    a.extend(["--unshare-user", "--unshare-ipc", "--unshare-pid", "--unshare-uts", "--unshare-cgroup-try"].map(String::from));
    if !job.network {
        a.push("--unshare-net".into());
    }
    a.extend(["--disable-userns", "--die-with-parent", "--new-session", "--clearenv"].map(String::from));
    a.extend(system_args());
    for e in ETC_MORE.iter().chain(["/etc/os-release"].iter()) {
        if Path::new(e).exists() && !super::ETC.contains(e) {
            a.extend(["--ro-bind".into(), e.to_string(), e.to_string()]);
        }
    }
    a.extend(["--proc".into(), "/proc".into(), "--dev".into(), "/dev".into()]);
    a.extend(["--size".into(), (TMP_MB * 1024 * 1024).to_string(), "--tmpfs".into(), "/tmp".into()]);
    let home = job.forbidden.home().to_path_buf();
    a.extend(["--dir".into(), s(&home)]);
    for g in &job.grants {
        a.extend(["--ro-bind".into(), s(g), s(g)]);
        for (m, dir) in masks(g, &job.forbidden) {
            if dir {
                a.extend(["--tmpfs".into(), s(&m), "--remount-ro".into(), s(&m)]);
            } else {
                a.extend(["--ro-bind".into(), "/dev/null".into(), s(&m)]);
            }
        }
    }
    a.extend(["--bind".into(), s(&job.root), s(&job.root)]);
    for p in &job.read_only {
        a.extend(["--ro-bind".into(), s(p), s(p)]);
    }
    // KAgent's own folder in the task's folder (the worktrees of other runs, when the task works in the project itself) is read-only:
    // nothing in the box can point another worktree at a git folder of its own (workflows.md section 29.4).
    let own = job.root.join(".kagent");
    if own.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(format!("{} is a symlink: KAgent's own folder in a project is never one", own.display()));
    }
    std::fs::create_dir_all(&own).map_err(|e| format!("{}: {e}", own.display()))?;
    a.extend(["--ro-bind".into(), s(&own), s(&own)]);
    if let Some(git) = git_layout(&job.root) {
        // The worktree's `.git` file (or the project's `.git`) and the common git folder are read-only; the config is a stripped copy.
        a.extend(["--ro-bind".into(), s(&git.dotgit), s(&git.dotgit)]);
        if git.common != git.dotgit {
            a.extend(["--ro-bind".into(), s(&git.common), s(&git.common)]);
        }
        let config = git.common.join("config");
        if config.is_file() {
            let text = std::fs::read_to_string(&config).unwrap_or_default();
            std::fs::create_dir_all(&job.scratch).map_err(|e| format!("the sandbox's private folder: {e}"))?;
            let copy = job.scratch.join("gitconfig");
            std::fs::write(&copy, stripped_config(&text)).map_err(|e| format!("the sandbox's git config: {e}"))?;
            a.extend(["--ro-bind".into(), s(&copy), s(&config)]);
        }
    }
    a.extend(["--remount-ro".into(), "/".into(), "--chdir".into(), s(&job.cwd)]);
    for (k, v) in inner_env(&job.env, &home) {
        a.extend(["--setenv".into(), k, v]);
    }
    a.push("--".into());
    if super::have("prlimit") {
        a.extend(["prlimit".into(), format!("--nproc={}", job.tasks_max), format!("--cpu={}", job.timeout.as_secs() + 5), "--fsize=4294967296".into(), "--core=0".into(), "--nofile=4096".into(), "--".into()]);
    }
    a.extend(job.argv.iter().cloned());
    Ok(a)
}

/// The whole command to start: `bwrap_line` inside a systemd user scope when the state has one (its unit name is `unit`).
pub fn outer_line(state: &State, job: &CheckJob, unit: &str) -> Result<Vec<String>, String> {
    outer_line_as(state, job, unit, "KAgent workflow check")
}

/// The same with the scope's own description (a worker's command, workflows.md section 29.4).
pub fn outer_line_as(state: &State, job: &CheckJob, unit: &str, description: &str) -> Result<Vec<String>, String> {
    if !state.available {
        return Err(state.reason.clone());
    }
    let line = bwrap_line(&state.program, job)?;
    Ok(if state.scope { scoped_as(line, unit, description, job.memory_mb, job.tasks_max) } else { line })
}

/// A unit name for one check's scope.
pub fn unit_name() -> String {
    format!("kagent-check-{}", short_id())
}

/// The environment of the outer process (`systemd-run`, `bwrap`): the few it needs, nothing of the daemon's own.
pub fn outer_environment() -> Vec<(String, String)> {
    outer_env()
}

/// Stop the scope of a check that ended (whatever is left in it goes).
pub async fn stop_scope(unit: &str) {
    let _ = tokio::process::Command::new("systemctl").args(["--user", "stop", &format!("{unit}.scope")]).env_clear().envs(outer_env()).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().await;
}

/// `bwrap` on `search` (a `PATH`-like list; `None`: the daemon's `PATH`).
fn find(search: Option<&OsString>) -> Option<PathBuf> {
    let path = search.cloned().or_else(|| std::env::var_os("PATH"))?;
    std::env::split_paths(&path).map(|d| d.join("bwrap")).find(|p| p.is_file())
}

/// Probe the sandbox of checks: `bwrap` is found, says its version, and through the checks' own command line cuts the network and
/// hides the home folder (the probe of training, section 23.2).
pub async fn probe(search: Option<OsString>) -> State {
    let Some(program) = find(search.as_ref()) else { return State::unavailable("bubblewrap (bwrap) is not installed: install the distribution's bubblewrap package") };
    let version = run_argv(&[s(&program), "--version".into()], Duration::from_secs(10), None).await;
    let words = format!("{}{}", version.stdout, version.stderr);
    let Some(number) = words.trim().strip_prefix("bubblewrap ").map(|v| v.trim().to_string()).filter(|_| version.code == Some(0)) else {
        return State::unavailable(format!("{} does not answer as bubblewrap: {}", program.display(), first_line(&words)));
    };
    let home = std::env::var("HOME").unwrap_or_default();
    let listener = match tokio::net::TcpListener::bind("127.0.0.1:0").await {
        Ok(l) => l,
        Err(e) => return State::unavailable(format!("the probe could not open a port on this machine ({e})")),
    };
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("kagent-check-probe-{}", short_id()));
    if std::fs::create_dir_all(&dir).is_err() || home.is_empty() {
        return State::unavailable("the probe needs a temporary folder and a home folder to compare with");
    }
    let root = std::fs::canonicalize(&dir).unwrap_or(dir.clone());
    let job = CheckJob { argv: vec!["bash".into(), "-c".into(), probe_script(port, &home)], cwd: root.clone(), root: root.clone(), grants: Vec::new(), read_only: Vec::new(), network: false, env: vec![("PATH".into(), "/usr/bin:/bin".into())], forbidden: Forbidden::of_this_user(&[]), timeout: Duration::from_secs(10), memory_mb: 256, tasks_max: 64, scratch: root.join(".scratch") };
    let out = match bwrap_line(&program, &job) {
        Ok(line) => run_argv(&line, job.timeout, None).await,
        Err(e) => return State::unavailable(e),
    };
    drop(listener);
    let _ = std::fs::remove_dir_all(&dir);
    if !(out.stdout.contains("NET_CUT") && out.stdout.contains("HOME_HIDDEN")) {
        let why = if out.stdout.contains("NET_OPEN") || out.stdout.contains("HOME_VISIBLE") { format!("not enough: {}", out.stdout.trim().replace('\n', ", ")) } else { first_line(&format!("{}{}", out.stderr, out.stdout)) };
        return State::unavailable(format!("bubblewrap {number} did not pass the probe: {why}"));
    }
    let scope = super::have("systemd-run") && run_argv(&scoped_as(vec!["true".into()], &format!("kagent-check-probe-{}", short_id()), "KAgent probe", 256, 64), Duration::from_secs(10), None).await.code == Some(0);
    State { available: true, tool: "bubblewrap".into(), version: number, scope, reason: String::new(), program }
}

fn first_line(text: &str) -> String {
    let l = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("it did not run");
    l.chars().take(300).collect()
}

/// The state of the sandbox of checks, probed at most once a minute.
pub struct StateCache {
    search: Option<OsString>,
    at: std::sync::Mutex<Option<(Instant, State)>>,
}

impl StateCache {
    /// `search`: where `bwrap` is looked for (`None`: the daemon's `PATH`; tests give a folder of their own).
    pub fn new(search: Option<OsString>) -> Self {
        Self { search, at: std::sync::Mutex::new(None) }
    }

    pub async fn get(&self) -> State {
        if let Some((t, st)) = self.at.lock().unwrap().as_ref() {
            if t.elapsed() < Duration::from_secs(60) {
                return st.clone();
            }
        }
        let st = probe(self.search.clone()).await;
        *self.at.lock().unwrap() = Some((Instant::now(), st.clone()));
        st
    }
}

#[cfg(test)]
mod tests;
