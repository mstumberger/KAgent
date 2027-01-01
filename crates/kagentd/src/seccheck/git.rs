//! The git calls of the module (security-checks.md sections 5.1 and 6): KAgent's hardened git, and never above the target's own
//! folder, so an empty or broken `.git` cannot make git read a parent repository.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use tokio::io::AsyncReadExt;

/// The most of one git answer that is read.
pub const LIST_MAX: u64 = 16 * 1024 * 1024;
/// The most `rev-parse` may take.
const TOPLEVEL_TIME: Duration = Duration::from_secs(10);

/// `git <sub> <args>` in `dir`, the hardened way; git does not look above `dir`.
pub fn command(dir: &Path, sub: &str, args: &[&str]) -> Result<Command, String> {
    let mut command = kagent_core::gitsafe::command(dir, sub, args)?;
    if let Some(parent) = dir.parent() {
        command.env("GIT_CEILING_DIRECTORIES", parent);
    }
    Ok(command)
}

/// Whether `dir` (a real path) is the top of its own repository.
pub fn is_toplevel(dir: &Path) -> bool {
    let top = || -> Option<PathBuf> {
        let mut command = command(dir, "rev-parse", &["--show-toplevel"]).ok()?;
        let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let end = Instant::now() + TOPLEVEL_TIME;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(2)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
        };
        let mut out = String::new();
        child.stdout.take()?.take(64 * 1024).read_to_string(&mut out).ok()?;
        status.success().then(|| PathBuf::from(out.trim_end_matches('\n')))
    };
    top().is_some_and(|t| t == dir)
}

/// Whether git ended well, and what it wrote (at most `LIST_MAX` and one byte more). The child is killed when this is dropped.
pub async fn output(dir: &Path, sub: &str, args: &[&str]) -> Result<(bool, Vec<u8>), &'static str> {
    const FAILED: &str = "git could not read the repository";
    let command = command(dir, sub, args).map_err(|_| "its .git is not one KAgent runs git in")?;
    let mut command = tokio::process::Command::from(command);
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    let mut child = command.spawn().map_err(|_| "git could not be started")?;
    let mut bytes = Vec::new();
    child.stdout.take().ok_or(FAILED)?.take(LIST_MAX + 1).read_to_end(&mut bytes).await.map_err(|_| FAILED)?;
    if bytes.len() as u64 > LIST_MAX {
        return Ok((false, bytes));
    }
    Ok((child.wait().await.map_err(|_| FAILED)?.success(), bytes))
}
