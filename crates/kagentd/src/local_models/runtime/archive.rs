//! One archive, opened ONCE (local-models.md section 13F.7 step 1): the digest is computed from the open file and `tar` is never given
//! the path again. Every pass of `tar` (the listing, the extraction) is fed from that same open file through a pipe, and every byte that
//! goes through the pipe is hashed again, so the bytes `tar` parsed are exactly the bytes whose digest was checked: a file swapped at the
//! path after the check (or changed in place) is never read, and a change in place makes the pass fail.

use std::ffi::OsString;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const CHUNK: usize = 1 << 20;

fn hex(h: Sha256) -> String {
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// An open archive and the SHA-256 of the bytes it held when it was opened.
pub struct Archive {
    file: Arc<std::fs::File>,
    pub sha256: String,
    pub size: u64,
}

impl Archive {
    /// Open `path` (never through a link, a plain file only) and hash what is open. Blocking.
    pub fn open(path: &Path) -> std::io::Result<Archive> {
        let file = std::fs::OpenOptions::new().read(true).custom_flags(O_NOFOLLOW).open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(std::io::Error::other("not a plain file"));
        }
        let (mut h, mut off, mut buf) = (Sha256::new(), 0u64, vec![0u8; CHUNK]);
        loop {
            let n = file.read_at(&mut buf, off)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
            off += n as u64;
        }
        Ok(Archive { file: Arc::new(file), sha256: hex(h), size: off })
    }

    /// `tar <args> -f -` fed from the open file; what it prints on stdout (up to `cap`). Fails when `tar` fails, is too slow or prints too
    /// much, and when the bytes that went through the pipe are not the bytes of `self.sha256` (a change in place).
    pub async fn run_tar(&self, tar: &Path, args: &[OsString], timeout: Duration, cap: usize) -> Result<Vec<u8>, String> {
        let mut cmd = kagent_core::footprint::tokio_command(tar);
        cmd.args(args).arg("-f").arg("-").env_clear().stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        let mut child = cmd.spawn().map_err(|e| format!("tar could not be started ({})", e.kind()))?;
        let (mut stdin, mut out, mut err) = (child.stdin.take(), child.stdout.take().ok_or("no output")?, child.stderr.take().ok_or("no output")?);
        let file = self.file.clone();
        let feed = async move {
            let (mut h, mut off) = (Sha256::new(), 0u64);
            loop {
                let (f, o) = (file.clone(), off);
                let chunk = tokio::task::spawn_blocking(move || {
                    let mut b = vec![0u8; CHUNK];
                    f.read_at(&mut b, o).map(|n| {
                        b.truncate(n);
                        b
                    })
                })
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())?;
                if chunk.is_empty() {
                    break;
                }
                h.update(&chunk);
                off += chunk.len() as u64;
                // `tar` may stop reading at the end of its archive: the rest is still read and hashed, never sent.
                if let Some(pipe) = stdin.as_mut() {
                    if pipe.write_all(&chunk).await.is_err() {
                        stdin = None;
                    }
                }
            }
            drop(stdin);
            Ok::<_, String>((hex(h), off))
        };
        let read_out = async {
            let mut buf = Vec::new();
            (&mut out).take(cap as u64 + 1).read_to_end(&mut buf).await.map(|_| buf)
        };
        let read_err = async {
            let mut buf = Vec::new();
            (&mut err).take(4096).read_to_end(&mut buf).await.ok();
            // The rest is read and dropped so `tar` never blocks on a full pipe.
            let _ = tokio::io::copy(&mut err, &mut tokio::io::sink()).await;
            buf
        };
        let work = async {
            let (fed, printed, said) = tokio::join!(feed, read_out, read_err);
            let printed = printed.map_err(|e| e.to_string())?;
            let status = child.wait().await.map_err(|e| e.to_string())?;
            let (digest, bytes) = fed?;
            if digest != self.sha256 || bytes != self.size {
                return Err("the archive changed while it was read: it is refused".to_string());
            }
            if printed.len() > cap {
                return Err(format!("tar printed more than {} KB and was stopped", cap / 1024));
            }
            if !status.success() {
                let first = String::from_utf8_lossy(&said).lines().find(|l| !l.trim().is_empty()).unwrap_or("").chars().take(200).collect::<String>();
                return Err(format!("tar failed (exit {}){}", status.code().map_or("?".into(), |c| c.to_string()), if first.is_empty() { String::new() } else { format!(": {first}") }));
            }
            Ok(printed)
        };
        tokio::time::timeout(timeout, work).await.map_err(|_| format!("tar took longer than {} seconds and was stopped", timeout.as_secs()))?
    }
}

/// Linux `O_NOFOLLOW` (x86_64 and aarch64 alike, as `sandbox/confine.rs` has it).
const O_NOFOLLOW: i32 = 0o400000;
