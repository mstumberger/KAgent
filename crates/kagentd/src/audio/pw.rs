//! The programs: `pw-record` (or `parec`) records, `pw-play` (or `pacat`) plays (voice-audio.md section 2). Each is a child of the daemon
//! started through `footprint::tokio_command`, in its own process group, killed when dropped. No file is named in an argument list and
//! nothing the programs print on standard output is kept anywhere but in memory; their standard error is kept to its last 2 KB for the
//! sentence of the error.

use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kagent_core::platform::audio::{self, Programs, FRAME_SAMPLES};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

use super::{AudioIo, Sink, Source, Targets};

/// A debug build runs no program but the ones in the folder of this seam (`seams.rs`), so a test never reaches the real microphone.
pub(super) const SEAM: &str = "KAGENT_AUDIO_BIN_DIR";
const DEBUG_REFUSAL: &str = "this is a debug build: audio programs run only from the folder named by KAGENT_AUDIO_BIN_DIR (tests), never the real ones";
const STDERR_KEEP: usize = 2048;

/// The programs of this machine: on `PATH` in a release build; in a debug build only in the seam's folder, and refused without it.
pub(super) fn locate() -> Result<Programs, String> {
    if cfg!(debug_assertions) {
        let dir = crate::seams::seam(SEAM).ok_or(DEBUG_REFUSAL)?;
        let p = audio::find(Some(Path::new(&dir)))?;
        // A link in the seam folder to a real system program would open the real microphone: refused.
        for prog in [Some(&p.record), Some(&p.play), p.pactl.as_ref()].into_iter().flatten() {
            if std::fs::canonicalize(prog).and_then(std::fs::metadata).is_ok_and(|m| std::os::unix::fs::MetadataExt::uid(&m) == 0) {
                return Err(format!("{} is a system program: the seam folder holds fake programs only", prog.display()));
            }
        }
        Ok(p)
    } else {
        audio::find(None)
    }
}

pub(super) struct PwIo {
    pub(super) programs: Programs,
}

#[async_trait]
impl AudioIo for PwIo {
    async fn open(&self, t: &Targets) -> Result<(Box<dyn Source>, Box<dyn Sink>), String> {
        let source = PwSource::start(&self.programs, &t.mic)?;
        Ok((Box::new(source), Box::new(PwSink::new(self.programs.clone(), &t.speaker))))
    }
}

fn command(program: &Path, args: &[String]) -> Command {
    let mut c = kagent_core::footprint::tokio_command(program);
    c.args(args).process_group(0).kill_on_drop(true);
    c
}

/// Keep the last `STDERR_KEEP` bytes the child prints on standard error.
fn keep_stderr(child: &mut Child) -> Arc<Mutex<Vec<u8>>> {
    let tail = Arc::new(Mutex::new(Vec::new()));
    if let Some(mut err) = child.stderr.take() {
        let tail = tail.clone();
        tokio::spawn(async move {
            let mut buf = [0u8; 512];
            while let Ok(n) = err.read(&mut buf).await {
                if n == 0 {
                    break;
                }
                let mut t = tail.lock().unwrap();
                t.extend_from_slice(&buf[..n]);
                let over = t.len().saturating_sub(STDERR_KEEP);
                t.drain(..over);
            }
        });
    }
    tail
}

/// What a program said before it ended, for a sentence: one line of printable text.
fn said(tail: &Mutex<Vec<u8>>) -> String {
    let text = String::from_utf8_lossy(&tail.lock().unwrap()).to_string();
    let text: String = text.chars().filter(|c| !c.is_control() || *c == '\n').collect();
    let line = text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
    kagent_core::util::truncate_str(&line, 200).to_string()
}

pub(super) struct PwSource {
    child: Child,
    out: ChildStdout,
    buf: Vec<u8>,
    err: Arc<Mutex<Vec<u8>>>,
    name: String,
}

impl PwSource {
    pub(super) fn start(p: &Programs, target: &str) -> Result<Self, String> {
        let args = audio::capture_args(p.backend, target)?;
        let mut child = command(&p.record, &args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("could not start {}: {e}", p.record.display()))?;
        let out = child.stdout.take().ok_or("the microphone program has no output")?;
        let err = keep_stderr(&mut child);
        let name = p.record.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Ok(Self { child, out, buf: Vec::new(), err, name })
    }
    #[cfg(test)]
    pub(super) fn id(&self) -> Option<u32> {
        self.child.id()
    }
}

#[async_trait]
impl Source for PwSource {
    async fn next(&mut self) -> Result<Vec<i16>, String> {
        let need = FRAME_SAMPLES * 2;
        while self.buf.len() < need {
            let mut chunk = [0u8; 4096];
            match self.out.read(&mut chunk).await {
                Ok(0) | Err(_) => {
                    let status = match tokio::time::timeout(std::time::Duration::from_secs(1), self.child.wait()).await {
                        Ok(Ok(s)) => s.to_string(),
                        _ => {
                            let _ = self.child.kill().await;
                            "closed its output".to_string()
                        }
                    };
                    // Give the stderr reader a moment to take what the program said last.
                    tokio::task::yield_now().await;
                    let why = said(&self.err);
                    return Err(if why.is_empty() { format!("{} ended ({status})", self.name) } else { format!("{} ended ({status}): {why}", self.name) });
                }
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
            }
        }
        let frame: Vec<i16> = self.buf[..need].as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
        self.buf.drain(..need);
        Ok(frame)
    }
    async fn close(&mut self) {
        let _ = self.child.kill().await;
    }
}

struct Player {
    child: Child,
    stdin: ChildStdin,
    rate: u32,
    err: Arc<Mutex<Vec<u8>>>,
}

pub(super) struct PwSink {
    programs: Programs,
    target: String,
    running: Option<Player>,
}

impl PwSink {
    pub(super) fn new(programs: Programs, target: &str) -> Self {
        Self { programs, target: target.to_string(), running: None }
    }
    /// The player's process id, while one runs (tests).
    #[cfg(test)]
    pub(super) fn id(&self) -> Option<u32> {
        self.running.as_ref().and_then(|p| p.child.id())
    }
    async fn stop(&mut self) {
        if let Some(mut p) = self.running.take() {
            drop(p.stdin);
            let _ = p.child.kill().await;
        }
    }
}

#[async_trait]
impl Sink for PwSink {
    async fn write(&mut self, pcm: &[i16], rate: u32) -> Result<(), String> {
        if self.running.as_ref().is_some_and(|p| p.rate != rate) {
            self.stop().await;
        }
        if self.running.is_none() {
            let args = audio::play_args(self.programs.backend, rate, &self.target)?;
            let mut child = command(&self.programs.play, &args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| format!("could not start {}: {e}", self.programs.play.display()))?;
            let stdin = child.stdin.take().ok_or("the playback program has no input")?;
            let err = keep_stderr(&mut child);
            self.running = Some(Player { child, stdin, rate, err });
        }
        let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
        let p = self.running.as_mut().expect("started above");
        if p.stdin.write_all(&bytes).await.is_err() {
            let why = said(&p.err);
            self.stop().await;
            return Err(if why.is_empty() { "the playback program ended".into() } else { format!("the playback program ended: {why}") });
        }
        Ok(())
    }
    async fn flush(&mut self) {
        self.stop().await;
    }
    async fn close(&mut self) {
        self.stop().await;
    }
}
