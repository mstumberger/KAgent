//! The transfer of one download (local-models.md section 11): range requests into `<file>.part`, the
//! stall rule, the SHA-256 at the end, and what each way out does to the row and the file.

use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use kagent_core::protocol::AgentEvent;

use super::download::{part_path, DlState, DownloadRow, Stop, MB};
use super::LocalModels;

/// A stream that sends nothing for this long is an interruption.
const STALL: Duration = Duration::from_secs(60);

enum End {
    Done,
    /// Stopped by the owner (pause or cancel): the row says which.
    Stopped,
    Failed(String),
}

/// The SHA-256 of a file as lower-case hex, read in 1 MB steps.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// The start of `Content-Range: bytes <start>-<end>/<total>`.
fn range_start(header: &str) -> Option<u64> {
    header.trim().strip_prefix("bytes ")?.split('-').next()?.parse().ok()
}

impl LocalModels {
    pub(super) async fn run_download(self: &Arc<Self>, id: &str) {
        let token = CancellationToken::new();
        self.downloads.lock().unwrap().tokens.insert(id.to_string(), token.clone());
        let Some(row) = self.download_rows().into_iter().find(|r| r.id == id) else { return };
        let end = self.transfer(&row, &token).await;
        let stop = {
            let mut d = self.downloads.lock().unwrap();
            d.tokens.remove(id);
            d.stops.remove(id)
        };
        match (end, stop) {
            (End::Done, _) => {
                self.drop_download(id);
                let text = format!("{} is downloaded and its checksum matches", row.file);
                let _ = self.events.send(AgentEvent::keyed_notice("info", text, format!("model-download:{id}")));
                let hook = self.done_hook.lock().unwrap().clone();
                if let Some(hook) = hook {
                    hook(row.clone());
                }
            }
            (_, Some(Stop::Cancel)) => {
                let _ = std::fs::remove_file(part_path(&row.dest));
                self.drop_download(id);
            }
            (End::Stopped, _) | (_, Some(Stop::Pause)) => self.set_download(id, DlState::Paused, None),
            (End::Failed(why), None) => {
                tracing::warn!("download {id} failed: {why}");
                let _ = self.events.send(AgentEvent::keyed_notice("warn", format!("{} did not download: {why}", row.file), format!("model-download:{id}")));
                self.set_download(id, DlState::Failed, Some(why));
            }
        }
        self.pump();
    }

    async fn transfer(self: &Arc<Self>, row: &DownloadRow, token: &CancellationToken) -> End {
        let part = part_path(&row.dest);
        if let Some(dir) = part.parent() {
            if let Err(e) = tokio::fs::create_dir_all(dir).await {
                return End::Failed(format!("the folder {} could not be made ({e})", dir.display()));
            }
        }
        let mut have = tokio::fs::metadata(&part).await.map(|m| m.len()).unwrap_or(0);
        if have > row.size_bytes {
            let _ = tokio::fs::remove_file(&part).await;
            have = 0;
        }
        if have < row.size_bytes {
            let opened = tokio::select! {
                _ = token.cancelled() => return End::Stopped,
                r = async {
                    match &row.url {
                        Some(url) => self.external.open_url(url, have).await,
                        None => self.hub.open_file(&row.repo, &row.file, have).await,
                    }
                } => r,
            };
            let answer = match opened {
                Ok(a) => a,
                Err(super::hub::HubError::Status(416)) => {
                    let _ = tokio::fs::remove_file(&part).await;
                    return End::Failed("the server did not accept the resume point: the partial file was deleted, press Resume to start again".into());
                }
                Err(e) => return End::Failed(e.to_string()),
            };
            let resumed = answer.status == 206;
            if resumed && answer.header("content-range").and_then(range_start) != Some(have) {
                return End::Failed("the server answered a different range than the one asked for".into());
            }
            // A server that ignored the range sends everything: start the file again.
            if !resumed {
                have = 0;
            }
            let mut out = match tokio::fs::OpenOptions::new().create(true).write(true).append(resumed).truncate(!resumed).open(&part).await {
                Ok(f) => f,
                Err(e) => return End::Failed(format!("{} could not be written ({e})", part.display())),
            };
            let mut stream = Box::pin(answer.into_stream());
            self.note_progress(&row.id, have);
            loop {
                let next = tokio::select! {
                    _ = token.cancelled() => {
                        let _ = out.flush().await;
                        return End::Stopped;
                    }
                    n = tokio::time::timeout(STALL, stream.next()) => n,
                };
                let chunk = match next {
                    Err(_) => return self.interrupted(&row.id, have).await,
                    Ok(None) => break,
                    Ok(Some(Err(_))) => {
                        let _ = out.flush().await;
                        return self.interrupted(&row.id, have).await;
                    }
                    Ok(Some(Ok(c))) => c,
                };
                if have + chunk.len() as u64 > row.size_bytes {
                    return End::Failed("the server sent more bytes than the file has; the partial file was kept, press Resume to try again".into());
                }
                if let Err(e) = out.write_all(&chunk).await {
                    return End::Failed(format!("{} could not be written ({e})", part.display()));
                }
                have += chunk.len() as u64;
                self.note_progress(&row.id, have);
            }
            if let Err(e) = out.flush().await {
                return End::Failed(format!("{} could not be written ({e})", part.display()));
            }
            drop(out);
            if have != row.size_bytes {
                return self.interrupted(&row.id, have).await;
            }
        }
        self.set_download(&row.id, DlState::Verifying, None);
        let p = part.clone();
        let hash = match tokio::task::spawn_blocking(move || sha256_file(&p)).await {
            Ok(Ok(h)) => h,
            _ => return End::Failed("the downloaded file could not be read back for its checksum".into()),
        };
        if hash != row.sha256 {
            let _ = tokio::fs::remove_file(&part).await;
            return End::Failed(format!("the file did not match its checksum and was deleted ({} MB were downloaded); press Resume to download it again", row.size_bytes / MB));
        }
        if let Err(e) = tokio::fs::rename(&part, &row.dest).await {
            return End::Failed(format!("the file could not be moved into place ({e})"));
        }
        End::Done
    }

    async fn interrupted(&self, id: &str, have: u64) -> End {
        self.note_progress(id, have);
        End::Failed(format!("the connection broke off after {} MB; Resume continues from there", have / MB))
    }
}
