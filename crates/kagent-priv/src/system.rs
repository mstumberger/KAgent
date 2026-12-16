//! The only side-effect boundary of the helper. Validation and planning in `ops.rs` go
//! through this trait, so they are unit-tested with `FakeSystem` and never need root.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Default, Clone)]
pub struct RunOutput {
    pub exit: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
}

impl RunOutput {
    pub fn ok(&self) -> bool {
        self.exit == Some(0) && !self.timed_out
    }
}

/// The whole environment of every child (priv-ops.md section 1): nothing of the daemon's
/// environment reaches a command the helper runs.
pub const CHILD_ENV: &[(&str, &str)] = &[
    ("PATH", "/usr/sbin:/usr/bin:/sbin:/bin"),
    ("LC_ALL", "C.UTF-8"),
    ("DEBIAN_FRONTEND", "noninteractive"),
    ("APT_LISTCHANGES_FRONTEND", "none"),
    ("NEEDRESTART_MODE", "l"),
    ("UCF_FORCE_CONFOLD", "1"),
];

/// Asked to stop by `package_stop` (priv-ops.md section 6.6); the running helper looks for it.
pub const STOP_FLAG: &str = "/run/kagent-priv/stop";

/// What a watcher of a running child wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Go,
    /// Stop the child's process group (`TERM`): only while that is safe.
    Stop,
}

/// Watches the lines of a child as they come (`System::run_lines`).
pub trait Watch {
    fn line(&mut self, line: &str) -> Flow;
    /// The owner asked to stop: `Stop` when it is safe now, `Go` to go on.
    fn stop_requested(&mut self) -> Flow;
    /// Progress lines to write to stdout now.
    fn drain(&mut self) -> Vec<String>;
}

pub trait System {
    fn read(&self, path: &Path) -> Option<String>;
    fn exists(&self, path: &Path) -> bool;
    /// Canonical path; `None` when it does not exist.
    fn canonicalize(&self, path: &Path) -> Option<PathBuf>;
    fn is_symlink(&self, path: &Path) -> bool;
    fn write(&mut self, path: &Path, content: &str, mode: u32) -> std::io::Result<()>;
    fn remove(&mut self, path: &Path) -> std::io::Result<()>;
    fn run(&mut self, argv: &[String], timeout: Duration) -> RunOutput;
    fn kill(&mut self, pid: i32, signal: &str) -> Result<(), String>;
    /// Home directory of the user who invoked sudo/pkexec.
    fn caller_home(&self) -> Option<PathBuf>;
    fn now_stamp(&self) -> String;
    /// Run `argv` in its own process group with stdin closed, giving each line of its
    /// output to `w` as it comes. The default (fakes) runs it to the end first.
    fn run_lines(&mut self, argv: &[String], timeout: Duration, w: &mut dyn Watch) -> RunOutput {
        let mut out = self.run(argv, timeout);
        for l in out.stdout.clone().lines().chain(out.stderr.clone().lines()) {
            let flow = w.line(l);
            for p in w.drain() {
                self.emit(&p);
            }
            if flow == Flow::Stop {
                out.exit = None;
                break;
            }
        }
        out
    }
    /// One progress line to the daemon (stdout), before the response line.
    fn emit(&mut self, _line: &str) {}
    /// This helper's own process id.
    fn pid(&self) -> u32 {
        std::process::id()
    }
    /// The interface names `/sys/class/net` lists (`net_capture`, priv-ops.md section 9). `None`: they cannot be read.
    fn net_ifaces(&self) -> Option<Vec<String>> {
        None
    }
    /// A packet socket on `iface`, root already dropped (section 9.1). Only the real system has one.
    fn open_capture(&mut self, _iface: &str) -> Result<Box<dyn crate::capture::Frames>, String> {
        Err("packet capture is not available here".into())
    }
    /// End the whole process after `seconds` if it is still running (`alarm(2)`).
    fn alarm(&mut self, _seconds: u64) {}
}

pub(crate) const OUTPUT_CAP: usize = 64 * 1024;

pub(crate) fn cap_tail(bytes: Vec<u8>) -> String {
    let start = bytes.len().saturating_sub(OUTPUT_CAP);
    String::from_utf8_lossy(&bytes[start..]).into_owned()
}

/// The real system. Children get a cleared environment and absolute argv[0].
pub struct RealSystem;

impl System for RealSystem {
    fn read(&self, path: &Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }
    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }
    fn canonicalize(&self, path: &Path) -> Option<PathBuf> {
        std::fs::canonicalize(path).ok()
    }
    fn is_symlink(&self, path: &Path) -> bool {
        std::fs::symlink_metadata(path).map(|m| m.file_type().is_symlink()).unwrap_or(false)
    }
    fn write(&mut self, path: &Path, content: &str, mode: u32) -> std::io::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // The helper has no dependency on the daemon's crates (it runs as root), so the same steps are here: a temporary file
        // of its own (two helpers at once never share one), created with its rights, never opened over a leftover.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let tmp = path.with_file_name(format!(".{name}.{}.{}.kagent-tmp", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        let written = (|| {
            let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&tmp)?;
            f.set_permissions(std::fs::Permissions::from_mode(mode))?;
            f.write_all(content.as_bytes())?;
            drop(f);
            std::fs::rename(&tmp, path)
        })();
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        written
    }
    fn remove(&mut self, path: &Path) -> std::io::Result<()> {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            r => r,
        }
    }
    fn run(&mut self, argv: &[String], timeout: Duration) -> RunOutput {
        let mut cmd = Command::new(&argv[0]);
        cmd.args(&argv[1..]).env_clear().envs(CHILD_ENV.iter().copied()).stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => return RunOutput { exit: None, stderr: format!("spawn {}: {e}", argv[0]), ..Default::default() },
        };
        let mut out = child.stdout.take().expect("piped");
        let mut err = child.stderr.take().expect("piped");
        let t_out = std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = out.read_to_end(&mut b);
            b
        });
        let t_err = std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = err.read_to_end(&mut b);
            b
        });
        let deadline = Instant::now() + timeout;
        let mut timed_out = false;
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break Some(s),
                Ok(None) if Instant::now() >= deadline => {
                    let _ = child.kill();
                    timed_out = true;
                    break child.wait().ok();
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                Err(_) => break None,
            }
        };
        RunOutput {
            exit: status.and_then(|s| s.code()),
            stdout: cap_tail(t_out.join().unwrap_or_default()),
            stderr: cap_tail(t_err.join().unwrap_or_default()),
            timed_out,
        }
    }
    fn kill(&mut self, pid: i32, signal: &str) -> Result<(), String> {
        let out = self.run(&["/bin/kill".into(), format!("-{signal}"), pid.to_string()], Duration::from_secs(2));
        if out.ok() { Ok(()) } else { Err(out.stderr.trim().to_string()) }
    }
    fn caller_home(&self) -> Option<PathBuf> {
        let uid = std::env::var("SUDO_UID").or_else(|_| std::env::var("PKEXEC_UID")).ok()?;
        // /etc/passwd: name:x:uid:gid:gecos:home:shell. Never trust $HOME under sudo.
        std::fs::read_to_string("/etc/passwd").ok()?.lines().find_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            (f.len() >= 7 && f[2] == uid).then(|| PathBuf::from(f[5]))
        })
    }
    fn run_lines(&mut self, argv: &[String], timeout: Duration, w: &mut dyn Watch) -> RunOutput {
        crate::stream::run_lines(argv, timeout, w, Path::new(STOP_FLAG))
    }
    fn emit(&mut self, line: &str) {
        use std::io::Write;
        // The daemon may be gone: a lost line never stops the run.
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }
    fn net_ifaces(&self) -> Option<Vec<String>> {
        crate::capture::list_ifaces(Path::new("/sys/class/net"))
    }
    fn open_capture(&mut self, iface: &str) -> Result<Box<dyn crate::capture::Frames>, String> {
        crate::packet::open(iface).map(|s| Box::new(s) as Box<dyn crate::capture::Frames>)
    }
    fn alarm(&mut self, seconds: u64) {
        // An ignored or blocked SIGALRM is inherited across exec (sudo, pkexec, the daemon): set it back to its default action, which
        // ends the process, and unblock it before the alarm is set.
        // SAFETY: `signal` with SIG_DFL, a sigset initialised by `sigemptyset`, and `alarm` have no other preconditions.
        unsafe {
            libc::signal(libc::SIGALRM, libc::SIG_DFL);
            let mut set: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            libc::sigaddset(&mut set, libc::SIGALRM);
            libc::pthread_sigmask(libc::SIG_UNBLOCK, &set, std::ptr::null_mut());
            libc::alarm(seconds.min(3600) as libc::c_uint);
        }
    }
    fn now_stamp(&self) -> String {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        secs.to_string()
    }
}
