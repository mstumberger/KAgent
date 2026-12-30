//! The git calls of the module (security-checks.md sections 5.1 and 6): KAgent's hardened git, and never above the target's own
//! folder, so an empty or broken `.git` cannot make git read a parent repository.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use kagent_core::sandbox::gitread;
use tokio::io::AsyncReadExt;

use super::checks::Outcome;
use super::code::{CodeEnv, NO_SANDBOX};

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

pub const FAILED: &str = "git could not read the repository";
const NOT_OURS: &str = "its .git is not one KAgent runs git in";

/// How a git call of a check runs: the hardened way alone (`inventory`, which reads names), or inside the sandbox too (section 16.1).
pub enum Runner {
    Plain,
    Boxed(gitread::Boxed),
}

impl Runner {
    /// The sandbox of the code checks; without one they are skipped, and no git is started.
    pub async fn boxed(env: &CodeEnv) -> Result<Self, Outcome> {
        let probe = env.sandbox.probe().await;
        match kagent_core::sandbox::strict(&probe) {
            Ok(_) => Ok(Self::Boxed(gitread::Boxed { probe, prlimit: env.prlimit.clone(), sha256: false })),
            Err(_) => Err(Outcome::Skipped(NO_SANDBOX.into())),
        }
    }

    /// For a repository whose objects are named by SHA-256.
    pub fn sha256(mut self) -> Self {
        if let Self::Boxed(boxed) = &mut self {
            boxed.sha256 = true;
        }
        self
    }

    /// How a check ends when git could not do its work: without a sandbox it is skipped, else it failed (section 16.1).
    pub fn ended(why: &str) -> Outcome {
        match why {
            NO_SANDBOX => Outcome::Skipped(why.into()),
            _ => Outcome::Failed(why.into()),
        }
    }

    /// The child, its standard output piped; it is killed when the handle is dropped.
    pub fn start(&self, dir: &Path, sub: &str, args: &[&str]) -> Result<tokio::process::Child, &'static str> {
        let mut command = match self {
            Self::Plain => {
                let mut c = tokio::process::Command::from(command(dir, sub, args).map_err(|_| NOT_OURS)?);
                c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
                c
            }
            Self::Boxed(boxed) => gitread::command(boxed, dir, sub, args).map_err(|e| match e {
                gitread::Refused::NoSandbox => NO_SANDBOX,
                gitread::Refused::Repository => NOT_OURS,
            })?,
        };
        command.spawn().map_err(|_| "git could not be started")
    }

    /// Whether git ended well, and what it wrote (at most `LIST_MAX` and one byte more).
    pub async fn output(&self, dir: &Path, sub: &str, args: &[&str]) -> Result<(bool, Vec<u8>), &'static str> {
        let mut child = self.start(dir, sub, args)?;
        let mut bytes = Vec::new();
        child.stdout.take().ok_or(FAILED)?.take(LIST_MAX + 1).read_to_end(&mut bytes).await.map_err(|_| FAILED)?;
        if bytes.len() as u64 > LIST_MAX {
            return Ok((false, bytes));
        }
        Ok((child.wait().await.map_err(|_| FAILED)?.success(), bytes))
    }

    /// The names `git ls-files -z` gives, as bytes. No file is opened.
    pub async fn tracked(&self, dir: &Path) -> Result<Vec<Vec<u8>>, &'static str> {
        let (ok, bytes) = self.output(dir, "ls-files", &["-z"]).await?;
        if bytes.len() as u64 > LIST_MAX {
            return Err("the list of tracked files is too long to judge");
        }
        if !ok {
            return Err("git could not list the tracked files");
        }
        let files: Vec<Vec<u8>> = bytes.split(|b| *b == 0).filter(|p| !p.is_empty()).map(<[u8]>::to_vec).collect();
        // An index that is gone lists nothing and ends well: nothing seen is not nothing there.
        if files.is_empty() && !self.nothing_committed(dir).await? {
            return Err("the index is missing or empty");
        }
        Ok(files)
    }

    /// Whether the repository has no commit, or its last commit holds no file.
    async fn nothing_committed(&self, dir: &Path) -> Result<bool, &'static str> {
        let (ok, files) = self.output(dir, "ls-tree", &["-r", "--name-only", "-z", "HEAD"]).await?;
        if ok || !files.is_empty() {
            return Ok(files.is_empty());
        }
        // No commit at all: HEAD names a branch, and there is no ref.
        let (named, _) = self.output(dir, "symbolic-ref", &["-q", "HEAD"]).await?;
        let (listed, refs) = self.output(dir, "for-each-ref", &["--count=1"]).await?;
        Ok(named && listed && refs.is_empty())
    }
}
