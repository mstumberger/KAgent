//! How a check command starts (workflows.md section 16.4). `CheckRunner` is THE seam: every check goes through it. `DirectRunner`, the
//! only runner now, starts the argv with no shell, stdin closed, in its own process group, with a cleared environment that holds only
//! what the caller allowed, a time limit and a cancel that kill the whole group, and output kept as head and tail with a byte count.
//! It runs unsandboxed as the owner's user. `SandboxRunner` (`sandboxed.rs`, H9) is the engine's runner: a check of a project set to
//! "not sandboxed" goes the direct way, a sandboxed one through `kagent_core::sandbox` (workflows.md section 23).

use std::collections::VecDeque;
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

use super::facts::{CheckOutcome, SandboxFacts};
use crate::sandbox::grants::Forbidden;

pub const HEAD_BYTES: usize = 2000;
pub const TAIL_BYTES: usize = 6000;

/// What to start: everything the runner needs, decided by the engine.
#[derive(Debug, Clone)]
pub struct RunSpec {
    pub argv: Vec<String>,
    /// Canonical, inside the task's folder (the engine checked).
    pub dir: PathBuf,
    /// The whole environment of the process.
    pub env: Vec<(String, String)>,
    pub timeout: Duration,
    /// Run it in the sandbox with these grants (section 23.3); none: unsandboxed, as the owner.
    pub sandbox: Option<SandboxSpec>,
}

/// What a sandboxed check may see, decided by the engine from the owner's policy.
#[derive(Debug, Clone)]
pub struct SandboxSpec {
    /// The task's folder, canonical: read-write.
    pub root: PathBuf,
    /// Canonical and checked again just now: read-only.
    pub grants: Vec<PathBuf>,
    /// The protected paths of the run in `root` that exist, bound read-only over it (section 31.4).
    pub read_only: Vec<PathBuf>,
    pub network: bool,
    pub forbidden: Forbidden,
}

/// What happened.
#[derive(Debug, Clone, Default)]
pub struct RunOutput {
    pub outcome: Option<CheckOutcome>,
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    pub seconds: f64,
    pub head: String,
    pub tail: String,
    pub bytes: u64,
    pub truncated: bool,
    /// Why it could not start.
    pub error: String,
    /// How it ran in the sandbox; none: unsandboxed.
    pub sandbox: Option<SandboxFacts>,
}

#[async_trait]
pub trait CheckRunner: Send + Sync {
    async fn run(&self, spec: RunSpec, cancel: CancellationToken) -> RunOutput;

    /// The sandbox on this machine, when this runner has one (section 23.6); none: it has no sandbox.
    async fn sandbox_state(&self) -> Option<crate::sandbox::checks::State> {
        None
    }
}

/// The direct runner: as the owner's user, no sandbox (H9 replaces it).
pub struct DirectRunner;

/// The checks running now, each with its own token: Stop all (the kill switch) of the agent that holds this list cancels them all
/// (section 16.4). It belongs to that agent, not to the process: another agent's Stop all never reaches these checks.
#[derive(Default)]
pub struct LiveChecks {
    next: std::sync::atomic::AtomicU64,
    live: Mutex<Vec<(u64, CancellationToken)>>,
}

impl LiveChecks {
    /// The check with this token counts as running until the returned guard is dropped.
    pub fn add(self: &Arc<Self>, token: CancellationToken) -> Live {
        let n = self.next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.live.lock().unwrap().push((n, token));
        Live(self.clone(), n)
    }

    /// Stop all: every running check is cancelled (its group killed); how many.
    pub fn stop_all(&self) -> usize {
        let live = self.live.lock().unwrap();
        live.iter().for_each(|(_, t)| t.cancel());
        live.len()
    }
}

/// A check counted as running until this is dropped.
pub struct Live(Arc<LiveChecks>, u64);

impl Drop for Live {
    fn drop(&mut self) {
        self.0.live.lock().unwrap().retain(|(n, _)| *n != self.1);
    }
}

/// The first `HEAD_BYTES` and the last `TAIL_BYTES` of what was printed, and how much it was.
#[derive(Default)]
struct Capture {
    head: Vec<u8>,
    tail: VecDeque<u8>,
    bytes: u64,
    dropped: bool,
}

impl Capture {
    fn push(&mut self, mut chunk: &[u8]) {
        self.bytes += chunk.len() as u64;
        if self.head.len() < HEAD_BYTES {
            let take = (HEAD_BYTES - self.head.len()).min(chunk.len());
            self.head.extend_from_slice(&chunk[..take]);
            chunk = &chunk[take..];
        }
        self.tail.extend(chunk.iter().copied());
        while self.tail.len() > TAIL_BYTES {
            let over = self.tail.len() - TAIL_BYTES;
            self.tail.drain(..over);
            self.dropped = true;
        }
    }
}

/// Text of output bytes: invalid UTF-8 replaced, control characters other than a line feed and a tab removed.
pub fn clean_output(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).chars().filter(|c| !c.is_control() || *c == '\n' || *c == '\t').collect()
}

fn kill_group(pgid: u32) {
    crate::tools::exec::kill_group(pgid, "KILL");
}

async fn read_into<R: tokio::io::AsyncRead + Unpin>(mut r: R, cap: Arc<Mutex<Capture>>) {
    let mut buf = vec![0u8; 8192];
    loop {
        match r.read(&mut buf).await {
            Ok(0) | Err(_) => return,
            Ok(n) => cap.lock().unwrap().push(&buf[..n]),
        }
    }
}

/// Start `argv` with stdin closed and stdout and stderr on one pipe; the read end of it, and the child.
fn spawn_with_one_pipe(argv: &[String], env: &[(String, String)], dir: &std::path::Path) -> std::io::Result<(tokio::net::unix::pipe::Receiver, tokio::process::Child)> {
    let (read, write) = std::io::pipe()?;
    let mut cmd = tokio::process::Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::from(write.try_clone()?))
        .stderr(Stdio::from(write))
        .kill_on_drop(true)
        .process_group(0);
    let child = cmd.spawn()?;
    // The command holds the daemon's copies of the write end: they close here, so the pipe ends when the command's group does.
    drop(cmd);
    let pipe = tokio::net::unix::pipe::Receiver::from_owned_fd(std::os::fd::OwnedFd::from(read))?;
    Ok((pipe, child))
}

#[async_trait]
impl CheckRunner for DirectRunner {
    async fn run(&self, spec: RunSpec, cancel: CancellationToken) -> RunOutput {
        if spec.sandbox.is_some() {
            // This runner has no sandbox: a sandboxed check never runs here (section 23.6).
            return RunOutput { outcome: Some(CheckOutcome::NoSandbox), error: "this runner has no sandbox: the check was not run".into(), ..Default::default() };
        }
        run_captured(&spec.argv, &spec.env, &spec.dir, spec.timeout, cancel).await
    }
}

/// Run `argv` (no shell, stdin closed, its own process group, exactly `env`) in `dir`, with the time limit and the cancel that kill the
/// whole group, the output kept as head and tail. The direct runner, and the sandbox runner around `bwrap`.
pub(super) async fn run_captured(argv: &[String], env: &[(String, String)], dir: &std::path::Path, timeout: Duration, cancel: CancellationToken) -> RunOutput {
    let started = Instant::now();
    let mut out = RunOutput::default();
    if argv.is_empty() {
        out.outcome = Some(CheckOutcome::Error);
        out.error = "empty command".into();
        return out;
    }
    crate::footprint::note_argv(argv);
    // stdout and stderr share ONE pipe, as on a terminal: the output is kept in the order the command wrote it. Two pipes read
    // by two readers lost that order: the last lines on stderr (a test runner's "test failed") could land before a pipe's worth
    // of earlier stdout and fall out of the tail.
    let (pipe, mut child) = match spawn_with_one_pipe(argv, env, dir) {
        Ok(p) => p,
        Err(e) => {
            out.outcome = Some(CheckOutcome::Error);
            out.error = format!("it could not start: {e}");
            return out;
        }
    };
    let pgid = child.id().unwrap_or(0);
    let cap = Arc::new(Mutex::new(Capture::default()));
    let reader = tokio::spawn(read_into(pipe, cap.clone()));
    let status = tokio::select! {
        s = child.wait() => Some(s),
        _ = tokio::time::sleep(timeout) => { out.outcome = Some(CheckOutcome::TimedOut); None }
        _ = cancel.cancelled() => { out.outcome = Some(CheckOutcome::Cancelled); None }
    };
    // The whole group goes, whatever ended it: what the command left running dies with it (section 16.4).
    if pgid > 0 {
        kill_group(pgid);
    }
    if status.is_none() {
        let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
    }
    // The pipe closes when the group is gone; a process that left the group may hold it: it is not waited for.
    let abort = reader.abort_handle();
    if tokio::time::timeout(Duration::from_secs(2), reader).await.is_err() {
        abort.abort();
    }
    out.seconds = started.elapsed().as_secs_f64();
    if let Some(Ok(s)) = status {
        out.exit_code = s.code();
        out.signal = s.signal();
        out.outcome = Some(match (s.code(), s.signal()) {
            (Some(0), _) => CheckOutcome::Passed,
            (Some(_), _) => CheckOutcome::Failed,
            _ => CheckOutcome::Signalled,
        });
    } else if let Some(Err(e)) = status {
        out.outcome = Some(CheckOutcome::Error);
        out.error = format!("waiting for it failed: {e}");
    }
    let cap = cap.lock().unwrap();
    out.head = clean_output(&cap.head);
    out.tail = clean_output(&cap.tail.iter().copied().collect::<Vec<u8>>());
    out.bytes = cap.bytes;
    out.truncated = cap.dropped;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_capture_keeps_head_and_tail_and_counts_everything() {
        let mut c = Capture::default();
        c.push(&vec![b'a'; HEAD_BYTES + 10]);
        assert_eq!((c.head.len(), c.tail.len(), c.dropped), (HEAD_BYTES, 10, false));
        for _ in 0..100 {
            c.push(&[b'b'; 1000]);
        }
        c.push(b"END");
        assert_eq!(c.head.len(), HEAD_BYTES);
        assert_eq!(c.tail.len(), TAIL_BYTES);
        assert!(c.dropped);
        assert_eq!(c.bytes, (HEAD_BYTES + 10 + 100_000 + 3) as u64);
        assert!(c.tail.iter().rev().take(3).copied().collect::<Vec<u8>>() == b"DNE");
    }

    #[test]
    fn output_text_has_no_control_characters_but_lines_and_tabs() {
        assert_eq!(clean_output(b"a\x1b[31mred\x07\tb\nc\xff"), "a[31mred\tb\nc\u{fffd}");
    }
}
