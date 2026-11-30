//! What a collector may touch of the machine: a home folder, a `PATH` and programs run with a time and a size limit. The tests give it a
//! temporary home and a temporary `PATH` with fake programs; nothing else of the machine is reachable through it.

use std::ffi::OsString;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::io::AsyncReadExt;

/// Output of a program is cut here.
pub const OUTPUT_CAP: usize = 1 << 20;
/// A history file is read from its last this many bytes.
pub const FILE_TAIL: u64 = 4 << 20;

#[derive(Debug, Clone)]
pub struct Sys {
    pub home: PathBuf,
    /// The directories programs are looked for in; none: the process's `PATH`.
    pub path: Option<OsString>,
    pub timeout: Duration,
}

impl Sys {
    pub fn real() -> Self {
        Self { home: dirs::home_dir().unwrap_or_default(), path: None, timeout: Duration::from_secs(10) }
    }

    pub fn with_timeout(&self, secs: u32) -> Self {
        Self { timeout: Duration::from_secs(u64::from(secs.max(1))), ..self.clone() }
    }

    /// A path under the home folder.
    pub fn at(&self, rel: &str) -> PathBuf {
        self.home.join(rel)
    }

    /// The program's file in `PATH`, when there is one.
    pub fn which(&self, program: &str) -> Option<PathBuf> {
        let dirs = self.path.clone().or_else(|| std::env::var_os("PATH"))?;
        std::env::split_paths(&dirs).map(|d| d.join(program)).find(|p| p.is_file())
    }

    /// Runs `program args` with no input, in `cwd` when given, and returns what it printed (cut at [`OUTPUT_CAP`]). A program that is not
    /// there, that fails or that runs longer than the limit is an `Err` that says so.
    pub async fn run(&self, program: &str, args: &[&str], cwd: Option<&Path>) -> Result<String, String> {
        let Some(path) = self.which(program) else { return Err(format!("{program} is not installed")) };
        let mut cmd = kagent_core::footprint::tokio_command(&path);
        cmd.args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true);
        cmd.env("LC_ALL", "C").env("GIT_TERMINAL_PROMPT", "0").env("GH_PROMPT_DISABLED", "1").env("NO_COLOR", "1");
        if let Some(p) = &self.path {
            cmd.env("PATH", p);
        }
        if let Some(c) = cwd {
            cmd.current_dir(c);
        }
        // A program file that was written a moment ago can be "busy" for a few milliseconds while another thread forks.
        let mut tries = 0;
        let mut child = loop {
            match cmd.spawn() {
                Ok(c) => break c,
                Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 20 => {
                    tries += 1;
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                Err(e) => return Err(format!("{program} did not start: {e}")),
            }
        };
        let mut out = child.stdout.take().ok_or("no output")?;
        let work = async {
            let mut buf = Vec::new();
            let _ = (&mut out).take(OUTPUT_CAP as u64).read_to_end(&mut buf).await;
            let status = child.wait().await;
            (buf, status)
        };
        match tokio::time::timeout(self.timeout, work).await {
            Err(_) => Err(format!("{program} took longer than {} s", self.timeout.as_secs())),
            Ok((buf, Ok(status))) if status.success() => Ok(String::from_utf8_lossy(&buf).into_owned()),
            Ok((_, Ok(status))) => Err(format!("{program} failed ({status})")),
            Ok((_, Err(e))) => Err(format!("{program}: {e}")),
        }
    }
}

/// The last `max` bytes of a file as text (the first, partial line dropped when it was cut); `Err` says why it cannot be read.
pub fn tail(path: &Path, max: u64) -> Result<String, String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let len = f.metadata().map_err(|e| e.to_string())?.len();
    let cut = len > max;
    if cut {
        f.seek(SeekFrom::Start(len - max)).map_err(|e| e.to_string())?;
    }
    let mut buf = Vec::new();
    f.take(max).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&buf).into_owned();
    Ok(if cut { text.split_once('\n').map(|(_, rest)| rest.to_string()).unwrap_or_default() } else { text })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_file_is_read_from_its_end_without_a_broken_first_line() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("h");
        std::fs::write(&p, "first line\nsecond line\nthird line\n").unwrap();
        assert_eq!(tail(&p, 1000).unwrap(), "first line\nsecond line\nthird line\n");
        assert_eq!(tail(&p, 15).unwrap(), "third line\n");
        assert!(tail(&dir.path().join("none"), 10).is_err());
    }

    #[tokio::test]
    async fn a_missing_program_a_failure_and_a_slow_one_are_named() {
        let dir = tempfile::tempdir().unwrap();
        let script = |name: &str, body: &str| {
            let p = dir.path().join(name);
            std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&p, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        };
        script("fine", "echo hello");
        script("bad", "exit 3");
        script("slow", "exec /bin/sleep 5");
        let sys = Sys { home: dir.path().to_path_buf(), path: Some(dir.path().into()), timeout: Duration::from_millis(300) };
        assert_eq!(sys.run("fine", &[], None).await.unwrap().trim(), "hello");
        assert!(sys.run("bad", &[], None).await.unwrap_err().contains("failed"));
        assert!(sys.run("slow", &[], None).await.unwrap_err().contains("longer than"));
        assert_eq!(sys.run("nope", &[], None).await.unwrap_err(), "nope is not installed");
    }
}
