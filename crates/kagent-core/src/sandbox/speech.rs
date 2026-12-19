//! The sandbox of a local speech engine (local-speech.md section 6, security work): a program the owner installed (whisper.cpp, Piper)
//! run once per request on a file KAgent made. `bwrap` only: new user, pid, ipc, uts and network namespaces, the system read-only, the
//! program's folders and the model's folder read-only at their own paths, only the run's work folder writable, a cleared environment, a
//! time limit, a cap on what it prints and on the files it writes. Started by absolute path with the caller's fixed arguments: no shell.

use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncReadExt;

use super::{outer_env, scoped_as, short_id, system_args, Mechanism, Probe};

/// The environment inside, whatever the daemon's is.
pub const ENV: [(&str, &str); 3] = [("PATH", "/usr/bin:/bin"), ("LANG", "C.UTF-8"), ("PYTHONNOUSERSITE", "1")];
/// What standard error keeps for a message.
const STDERR_TAIL: usize = 64 * 1024;

/// One run of a speech program.
#[derive(Debug, Clone)]
pub struct SpeechJob {
    /// An absolute path.
    pub program: PathBuf,
    /// Built by KAgent; never a model's text.
    pub args: Vec<String>,
    /// Folders shown read-only at their own paths (the program's root, the model's folder).
    pub read_only: Vec<PathBuf>,
    /// The run's own folder: the only one it can write, also `HOME` and the working folder.
    pub work: PathBuf,
    pub timeout: Duration,
    /// Standard output past this kills the run.
    pub stdout_cap: usize,
    /// The largest file it may write.
    pub file_cap: u64,
    pub memory_mb: u32,
    pub tasks_max: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpeechFail {
    /// No proven bwrap, or bwrap itself did not start: in words.
    NoSandbox(String),
    TimedOut(Duration),
    /// It printed more than the cap and was stopped.
    TooMuchOutput(usize),
    /// It ended with an error: its code and the last line of what it printed on standard error (data, cut at 200 characters).
    Failed { code: Option<i32>, said: String },
}

impl SpeechFail {
    pub fn plain(&self) -> String {
        match self {
            Self::NoSandbox(why) => why.clone(),
            Self::TimedOut(d) => format!("took longer than {} s and was stopped", d.as_secs()),
            Self::TooMuchOutput(n) => format!("printed more than {} KB and was stopped", n / 1024),
            Self::Failed { code, said } => format!("ended with {}{}", code.map_or("a signal".to_string(), |c| format!("code {c}")), if said.is_empty() { String::new() } else { format!("; the program said: {said}") }),
        }
    }
}

/// Said when no proven bwrap is there.
pub const NO_BWRAP: &str = "Local speech runs in the sandbox, and none works here: install bubblewrap (bwrap).";

/// The command line of `job` (pure: nothing is started).
pub fn command_line(job: &SpeechJob) -> Vec<String> {
    let s = |x: &str| x.to_string();
    let mut a: Vec<String> = ["bwrap", "--unshare-user", "--unshare-ipc", "--unshare-pid", "--unshare-net", "--unshare-uts", "--unshare-cgroup-try", "--die-with-parent", "--new-session", "--clearenv"].iter().map(|x| s(x)).collect();
    a.extend(system_args());
    a.extend([s("--proc"), s("/proc"), s("--dev"), s("/dev"), s("--tmpfs"), s("/tmp")]);
    for p in &job.read_only {
        let p = p.display().to_string();
        a.extend([s("--ro-bind"), p.clone(), p]);
    }
    let work = job.work.display().to_string();
    a.extend([s("--bind"), work.clone(), work.clone(), s("--remount-ro"), s("/"), s("--chdir"), work.clone()]);
    for (k, v) in ENV {
        a.extend([s("--setenv"), s(k), s(v)]);
    }
    a.extend([s("--setenv"), s("HOME"), work]);
    a.push(s("--"));
    if crate::tools::xdg::which("prlimit").is_some() {
        a.extend([s("prlimit"), format!("--cpu={}", job.timeout.as_secs() + 5), format!("--fsize={}", job.file_cap), s("--core=0"), s("--nofile=4096"), s("--")]);
    }
    a.push(job.program.display().to_string());
    a.extend(job.args.iter().cloned());
    a
}

/// Whether systemd-run passes `argv` unchanged: none of it has a `$` it would expand.
pub(crate) fn scope_keeps(argv: &[String]) -> bool {
    !argv.iter().any(|a| a.contains('$'))
}

/// Run `job` under a proven bwrap and give its standard output; the process group ends with the call, whatever happens.
pub async fn run(probe: &Probe, job: &SpeechJob) -> Result<Vec<u8>, SpeechFail> {
    if probe.mechanism != Some(Mechanism::Bwrap) {
        return Err(SpeechFail::NoSandbox(NO_BWRAP.into()));
    }
    if !job.program.is_absolute() {
        return Err(SpeechFail::NoSandbox("the program is not an absolute path".into()));
    }
    let mut argv = command_line(job);
    let unit = format!("kagent-speech-{}", short_id());
    // systemd-run (v254 and later) expands `$NAME` in the command it is given, also with --scope, so an argument with a `$` would arrive
    // changed: such a run goes without the scope (bwrap and prlimit still hold it).
    let scoped = probe.scope && scope_keeps(&argv);
    if scoped {
        argv = scoped_as(argv, &unit, "KAgent local speech", job.memory_mb, job.tasks_max);
    }
    crate::footprint::note_spawn(&job.program);
    let mut cmd = tokio::process::Command::new(&argv[0]);
    cmd.args(&argv[1..]).env_clear().envs(outer_env()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0).kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|e| SpeechFail::NoSandbox(format!("{} could not be started: {e}", argv[0])))?;
    let pid = child.id().unwrap_or(0);
    let mut out = child.stdout.take().expect("piped");
    let err = tokio::spawn(read_tail(child.stderr.take().expect("piped")));
    let cap = job.stdout_cap;
    let ran = tokio::time::timeout(job.timeout, async {
        let mut kept = Vec::new();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match out.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) if kept.len() + n > cap => return Err(SpeechFail::TooMuchOutput(cap)),
                Ok(n) => kept.extend_from_slice(&buf[..n]),
            }
        }
        let status = child.wait().await.ok();
        Ok((kept, status))
    })
    .await;
    if pid != 0 && (!matches!(ran, Ok(Ok(_))) || crate::tools::exec::group_alive(pid)) {
        crate::tools::exec::kill_group(pid, "KILL");
    }
    if scoped {
        let _ = crate::footprint::tokio_command("systemctl").args(["--user", "stop", &format!("{unit}.scope")]).env_clear().envs(outer_env()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().await;
    }
    let _ = child.wait().await;
    let said = tokio::time::timeout(Duration::from_secs(3), err).await.ok().and_then(Result::ok).unwrap_or_default();
    let (kept, status) = match ran {
        Err(_) => return Err(SpeechFail::TimedOut(job.timeout)),
        Ok(Err(e)) => return Err(e),
        Ok(Ok(x)) => x,
    };
    if said.starts_with("bwrap:") {
        return Err(SpeechFail::NoSandbox(format!("the sandbox did not start: {}", last_line(&said))));
    }
    match status {
        Some(s) if s.success() => Ok(kept),
        s => Err(SpeechFail::Failed { code: s.and_then(|s| s.code()), said: last_line(&said) }),
    }
}

async fn read_tail<R: tokio::io::AsyncRead + Unpin>(mut r: R) -> String {
    let mut kept = Vec::new();
    let mut buf = [0u8; 8192];
    while let Ok(n) = r.read(&mut buf).await {
        if n == 0 {
            break;
        }
        kept.extend_from_slice(&buf[..n]);
        if kept.len() > STDERR_TAIL * 2 {
            kept.drain(..kept.len() - STDERR_TAIL);
        }
    }
    String::from_utf8_lossy(&kept).into_owned()
}

/// The last line that has text, one line, at most 200 characters.
fn last_line(text: &str) -> String {
    let line = text.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    crate::util::truncate_str(&line.replace(|c: char| c.is_control(), " "), 200).to_string()
}

/// A run's own folder: `<root>/<random>`, 0700, its files 0600 and made new; the whole folder goes when it is dropped.
pub struct WorkDir {
    pub path: PathBuf,
}

impl WorkDir {
    pub fn new(root: &Path) -> std::io::Result<Self> {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(root)?;
        let path = root.join(format!("run-{}", uuid::Uuid::new_v4().simple()));
        std::fs::DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self { path })
    }

    /// Write a new file (0600) with `bytes`; a name is one plain name.
    pub fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
        if name.is_empty() || name.contains('/') || name.starts_with('.') {
            return Err(std::io::Error::other("not a plain file name"));
        }
        let p = self.path.join(name);
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&p)?;
        std::io::Write::write_all(&mut f, bytes)?;
        Ok(p)
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
mod tests;
