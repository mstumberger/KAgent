//! Running a helper program of the OCR engines: never through a shell, an empty environment but what the caller
//! sets, a timeout, a cap on what it prints, and the process is killed when the call is dropped (ocr.md section 10.2).

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;

/// A read takes at most this long.
pub const TIMEOUT: Duration = Duration::from_secs(20);
/// A helper's output is read up to this many bytes.
pub const CAP: usize = 4 * 1024 * 1024;

/// One program with its arguments and the whole environment it gets.
pub struct Program {
    pub path: PathBuf,
    pub args: Vec<OsString>,
    pub env: Vec<(String, OsString)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunError {
    Spawn(String),
    Timeout,
    TooLarge,
    /// The exit code and the first line of what it said on stderr.
    Exit(Option<i32>, String),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Spawn(why) => write!(f, "the program could not be started ({why})"),
            Self::Timeout => write!(f, "the program took longer than {} seconds and was stopped", TIMEOUT.as_secs()),
            Self::TooLarge => write!(f, "the program printed more than {} MB and was stopped", CAP / (1024 * 1024)),
            Self::Exit(code, said) => write!(f, "the program failed (exit {}){}", code.map_or("?".into(), |c| c.to_string()), if said.is_empty() { String::new() } else { format!(": {said}") }),
        }
    }
}

impl Program {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into(), args: Vec::new(), env: Vec::new() }
    }

    pub fn arg(mut self, a: impl Into<OsString>) -> Self {
        self.args.push(a.into());
        self
    }

    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    pub fn env(mut self, k: &str, v: impl Into<OsString>) -> Self {
        self.env.push((k.to_string(), v.into()));
        self
    }

    /// Run it with the default limits: what it printed on stdout.
    pub async fn run(&self) -> Result<Vec<u8>, RunError> {
        self.run_with(TIMEOUT, CAP).await
    }

    pub async fn run_with(&self, timeout: Duration, cap: usize) -> Result<Vec<u8>, RunError> {
        self.run_fed(None, timeout, cap).await
    }

    /// `run_with`, with `input` written to the program's standard input and the pipe closed after it (a password of ocr.md section
    /// 12.10: never on the command line or in the environment).
    pub async fn run_with_input(&self, input: &[u8], timeout: Duration, cap: usize) -> Result<Vec<u8>, RunError> {
        self.run_fed(Some(input), timeout, cap).await
    }

    async fn run_fed(&self, input: Option<&[u8]>, timeout: Duration, cap: usize) -> Result<Vec<u8>, RunError> {
        let mut cmd = Command::new(&self.path);
        let stdin = if input.is_some() { Stdio::piped() } else { Stdio::null() };
        cmd.args(&self.args).env_clear().envs(self.env.iter().map(|(k, v)| (k, v))).stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        // A program written a moment ago can be "busy" while another thread's fork still holds its write handle (ETXTBSY): try again shortly.
        let mut tries = 0;
        let mut child = loop {
            match cmd.spawn() {
                Ok(c) => break c,
                Err(e) if e.raw_os_error() == Some(26) && tries < 20 => {
                    tries += 1;
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                Err(e) => return Err(RunError::Spawn(e.kind().to_string())),
            }
        };
        if let (Some(input), Some(mut pipe)) = (input, child.stdin.take()) {
            use tokio::io::AsyncWriteExt;
            // A program that does not read it is not waited for here; its exit is what counts.
            let _ = tokio::time::timeout(timeout, pipe.write_all(input)).await;
            drop(pipe);
        }
        let mut out = child.stdout.take().expect("piped");
        let mut err = child.stderr.take().expect("piped");
        let said = tokio::spawn(async move { drain(&mut err).await });
        let work = async {
            let o = read_capped(&mut out, cap).await.map_err(|e| RunError::Spawn(e.to_string()))?;
            if o.len() > cap {
                // Dropping the child (kill_on_drop) stops it.
                return Err(RunError::TooLarge);
            }
            let e = said.await.unwrap_or_default();
            let status = child.wait().await.map_err(|e| RunError::Spawn(e.to_string()))?;
            if status.success() {
                Ok(o)
            } else {
                Err(RunError::Exit(status.code(), String::from_utf8_lossy(&e).lines().find(|l| !l.trim().is_empty()).unwrap_or("").chars().take(200).collect()))
            }
        };
        tokio::time::timeout(timeout, work).await.map_err(|_| RunError::Timeout)?
    }
}

/// Up to `cap + 1` bytes: one more than the cap says it was too much.
async fn read_capped(r: &mut (impl AsyncRead + Unpin), cap: usize) -> std::io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    r.take(cap as u64 + 1).read_to_end(&mut buf).await?;
    Ok(buf)
}

/// Everything the program says on stderr is read (so it never blocks), the first 4 KB are kept.
async fn drain(r: &mut (impl AsyncRead + Unpin)) -> Vec<u8> {
    let (mut kept, mut scratch) = (Vec::new(), [0u8; 4096]);
    loop {
        match r.read(&mut scratch).await {
            Ok(0) | Err(_) => return kept,
            Ok(n) => {
                if kept.len() < 4096 {
                    kept.extend_from_slice(&scratch[..n.min(4096 - kept.len())]);
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A shell script `name` with `body` in `dir`, as a stand-in for a helper program.
    pub fn script(dir: &std::path::Path, name: &str, body: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    #[tokio::test]
    async fn the_environment_is_empty_but_what_is_set() {
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("KAGENT_OCR_RUN_TEST", "secret-token");
        let p = script(dir.path(), "env.sh", "/usr/bin/env");
        let out = String::from_utf8(Program::new(&p).env("ONLY_THIS", "1").run().await.unwrap()).unwrap();
        std::env::remove_var("KAGENT_OCR_RUN_TEST");
        assert!(out.contains("ONLY_THIS=1"), "{out}");
        for leaked in ["KAGENT", "HOME=", "secret-token", "TOKEN"] {
            assert!(!out.contains(leaked), "{leaked} leaked: {out}");
        }
    }

    #[tokio::test]
    async fn a_program_that_takes_too_long_is_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let p = script(dir.path(), "slow.sh", "exec /bin/sleep 30");
        let t = std::time::Instant::now();
        assert_eq!(Program::new(&p).run_with(Duration::from_millis(300), CAP).await, Err(RunError::Timeout));
        assert!(t.elapsed() < Duration::from_secs(5));
    }

    #[tokio::test]
    async fn output_over_the_cap_is_an_error_and_a_failure_says_its_first_line() {
        let dir = tempfile::tempdir().unwrap();
        let big = script(dir.path(), "big.sh", "exec /usr/bin/yes");
        assert_eq!(Program::new(&big).run_with(Duration::from_secs(10), 10_000).await, Err(RunError::TooLarge));
        let bad = script(dir.path(), "bad.sh", "echo 'Error: Io(NotFound)' >&2; exit 1");
        assert_eq!(Program::new(&bad).run().await, Err(RunError::Exit(Some(1), "Error: Io(NotFound)".into())));
        assert!(matches!(Program::new(dir.path().join("none")).run().await, Err(RunError::Spawn(_))));
    }
}
