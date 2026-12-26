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

use super::blob::git_blob_id;
use super::download::{check_of, row_part, Check, DlState, DownloadRow, Stop, MB};
use super::download_url::{BLOB_MISMATCH, DATASET_CHANGED, DATASET_GROUP};
use super::LocalModels;

/// What a failed capped row (local speech) says it does next: it never resumes (local-speech.md section 5).
const CAPPED_AGAIN: &str = "nothing of it was kept, and Install starts it again from zero";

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
    /// A download of a program or its pieces into the data folder: the llama.cpp builds (`runtime::GROUP`) and the OCR helper's archive
    /// (`ocr::install::GROUP` into `<data>/ocr/lit/`).
    fn program_row(&self, row: &DownloadRow) -> bool {
        let dest = Path::new(&row.dest);
        (row.repo == super::runtime::GROUP && dest.starts_with(&self.dirs.data)) || (row.repo == crate::ocr::install::GROUP && dest.starts_with(self.dirs.data.join("ocr").join("lit")))
    }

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
        // A transfer whose row is gone or is another start's changes no row (the newer start owns it) and keeps no part file.
        let mine = self.downloads.lock().unwrap().rows.iter().any(|r| r.id == id && r.transfer == row.transfer);
        if !mine && !matches!(end, End::Done) && stop != Some(Stop::Cancel) {
            let _ = std::fs::remove_file(row_part(&row));
            self.pump();
            return;
        }
        match (end, stop) {
            // Cancelled, also while the file was checked or just moved into place: nothing of this start stays.
            (end, Some(Stop::Cancel)) => {
                let _ = std::fs::remove_file(row_part(&row));
                if matches!(end, End::Done) && row.capped {
                    let _ = std::fs::remove_file(&row.dest);
                }
                self.drop_if_mine(id, &row.transfer);
            }
            (End::Done, _) => {
                // The row as it is now: a capped row of a first download carries the hash that was computed. A transfer whose row is
                // gone or is another start's finishes nothing (its file is deleted, no hook runs).
                let Some(row) = self.download_rows().into_iter().find(|r| r.id == id && r.transfer == row.transfer) else {
                    if row.capped {
                        let _ = std::fs::remove_file(&row.dest);
                    }
                    self.pump();
                    return;
                };
                // A model file of the Hub that passed its check: the lookup of checked files knows it (local-models.md section 13B.3).
                if row.url.is_none() && !row.capped {
                    self.record_checked(std::path::Path::new(&row.dest), &row.sha256);
                }
                self.drop_download(id);
                let text = format!("{} is downloaded and its checksum matches", row.file);
                let _ = self.events.send(AgentEvent::keyed_notice("info", text, format!("model-download:{id}")));
                let hooks = self.done_hook.lock().unwrap().clone();
                for hook in hooks {
                    hook(row.clone());
                }
                // A new model file: the router's presets change (local-models.md section 13.4).
                self.presets_changed();
            }
            (End::Stopped, _) | (_, Some(Stop::Pause)) => {
                // A capped row (local speech) has no resume: a pause keeps nothing, the next try starts from zero.
                if row.capped {
                    let _ = std::fs::remove_file(row_part(&row));
                    self.note_progress(id, 0);
                }
                self.set_download(id, DlState::Paused, None)
            }
            (End::Failed(why), None) => {
                // A capped row (local speech) leaves nothing behind: no resume, the next try starts from zero.
                if row.capped {
                    let _ = std::fs::remove_file(row_part(&row));
                    self.note_progress(id, 0);
                }
                tracing::warn!("download {id} failed: {why}");
                let _ = self.events.send(AgentEvent::keyed_notice("warn", format!("{} did not download: {why}", row.file), format!("model-download:{id}")));
                self.set_download(id, DlState::Failed, Some(why));
            }
        }
        self.pump();
    }

    async fn transfer(self: &Arc<Self>, row: &DownloadRow, token: &CancellationToken) -> End {
        let part = row_part(row);
        // The rows that write into KAgent's data folder are programs and their pieces: the llama.cpp builds and the OCR helper, by their
        // groups and places. Any other row whose destination is in the data folder (a speech or OCR model row saved before the models
        // folder) is a model row and meets the guard below, which refuses it (fix round S10).
        let in_data = row.url.is_some() && self.program_row(row);
        if !in_data {
            if let Some(why) = self.models_busy() {
                return End::Failed(why);
            }
            // A model file (the Hub's, a speech model, the OCR language data): only where the models folder allows, its folders made only
            // below the root, never through a link (models-folder.md section 3). An unmounted disk fails here, and nothing is made on
            // another disk.
            let checked = self.models_root_to_write().map_err(|u| u.to_string()).and_then(|root| {
                root.destination(Path::new(&row.dest)).and_then(|_| root.destination(&part)).map_err(|r| r.to_string())
            });
            if let Err(why) = checked {
                return End::Failed(why);
            }
        } else if let Some(dir) = part.parent() {
            if let Err(e) = tokio::fs::create_dir_all(dir).await {
                return End::Failed(format!("the folder {} could not be made ({e})", dir.display()));
            }
        }
        let mut have = tokio::fs::metadata(&part).await.map(|m| m.len()).unwrap_or(0);
        if row.capped {
            let _ = tokio::fs::remove_file(&part).await;
            have = 0;
        }
        let mut size = row.size_bytes;
        if have > row.size_bytes {
            let _ = tokio::fs::remove_file(&part).await;
            have = 0;
        }
        if have < row.size_bytes {
            let opened = tokio::select! {
                _ = token.cancelled() => return End::Stopped,
                r = async {
                    match &row.url {
                        Some(url) if row.repo == crate::speech::local::install::GROUP => self.speech_files.open_url(url, have).await,
                        Some(url) if row.repo == super::runtime::GROUP => self.llama_files.open_url(url, have).await,
                        // A file of a dataset (datasets.md section 3): the Hub's own client, so the Hub's hosts only, https only, every
                        // redirect admitted again, and the owner's token to the Hub's own authority only (`Hub::fetch`).
                        Some(url) if row.repo == DATASET_GROUP => self.hub.open_url(url, have).await,
                        Some(url) => self.external.open_url(url, have).await,
                        None => self.hub.open_file(&row.repo, &row.file, have).await,
                    }
                } => r,
            };
            let answer = match opened {
                Ok(a) => a,
                Err(super::hub::HubError::Status(416)) => {
                    let _ = tokio::fs::remove_file(&part).await;
                    if row.capped {
                        return End::Failed(format!("the server did not accept the request (416); {CAPPED_AGAIN}"));
                    }
                    return End::Failed("the server did not accept the resume point: the partial file was deleted, press Resume to start again".into());
                }
                Err(e) => return End::Failed(e.to_string()),
            };
            if row.capped {
                // The size the server announces must be there and within the cap; from now on it is the exact size.
                match answer.header("content-length").and_then(|v| v.trim().parse::<u64>().ok()) {
                    None => return End::Failed("the server gave no size for the file, so it is not downloaded".into()),
                    Some(n) if n > row.size_bytes => return End::Failed(format!("the file is larger than its limit of {} MB, so it is not downloaded", row.size_bytes.div_ceil(MB))),
                    Some(n) => {
                        size = n;
                        self.set_size(&row.id, n);
                    }
                }
            }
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
                    Err(_) => return self.interrupted(row, have).await,
                    Ok(None) => break,
                    Ok(Some(Err(_))) => {
                        let _ = out.flush().await;
                        return self.interrupted(row, have).await;
                    }
                    Ok(Some(Ok(c))) => c,
                };
                if have + chunk.len() as u64 > size {
                    if row.capped {
                        return End::Failed(format!("the server sent more bytes than it announced; {CAPPED_AGAIN}"));
                    }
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
            if have != size {
                return self.interrupted(row, have).await;
            }
        }
        self.set_download(&row.id, DlState::Verifying, None);
        let gate = self.verify_gate.lock().unwrap().clone();
        if let Some(g) = gate {
            if let Ok(p) = g.acquire().await {
                p.forget();
            }
        }
        // Every row is checked against something before its file is put in place: its SHA-256, the git blob id of a small dataset file
        // (datasets.md section 5), or, for a capped row without a hash, the hash it records. A row with none is never accepted.
        let check = match check_of(row) {
            Ok(c) => c,
            Err(why) => {
                let _ = tokio::fs::remove_file(&part).await;
                return End::Failed(why.into());
            }
        };
        if let Check::Blob(want) = &check {
            let (p, len) = (part.clone(), want.len());
            let got = match tokio::task::spawn_blocking(move || git_blob_id(&p, len)).await {
                Ok(Ok(h)) => h,
                _ => return End::Failed("the downloaded file could not be read back for its checksum".into()),
            };
            if got != *want {
                let _ = tokio::fs::remove_file(&part).await;
                return End::Failed(BLOB_MISMATCH.into());
            }
            return self.put_in_place(row, token, &part).await;
        }
        let p = part.clone();
        let hash = match tokio::task::spawn_blocking(move || sha256_file(&p)).await {
            Ok(Ok(h)) => h,
            _ => return End::Failed("the downloaded file could not be read back for its checksum".into()),
        };
        if check == Check::FirstUse {
            // No hash is known: this one is kept in the row, and the owner of the group records it (trust on first use).
            self.set_hash(&row.id, &hash);
        } else if hash != row.sha256 {
            let _ = tokio::fs::remove_file(&part).await;
            if row.capped {
                return End::Failed("the file differs from its checksum (the published one, or the one of the first download) and was deleted".into());
            }
            if row.repo == DATASET_GROUP {
                return End::Failed(DATASET_CHANGED.into());
            }
            return End::Failed(format!("the file did not match its checksum and was deleted ({} MB were downloaded); press Resume to download it again", row.size_bytes / MB));
        }
        self.put_in_place(row, token, &part).await
    }

    /// Only the transfer of the row in the list, not cancelled, puts its checked file in place.
    async fn put_in_place(&self, row: &DownloadRow, token: &CancellationToken, part: &Path) -> End {
        let current = self.downloads.lock().unwrap().rows.iter().any(|r| r.id == row.id && r.transfer == row.transfer);
        if token.is_cancelled() || !current {
            let _ = tokio::fs::remove_file(part).await;
            return End::Stopped;
        }
        if let Err(e) = tokio::fs::rename(part, &row.dest).await {
            return End::Failed(format!("the file could not be moved into place ({e})"));
        }
        End::Done
    }

    fn set_size(&self, id: &str, size: u64) {
        if let Some(r) = self.downloads.lock().unwrap().rows.iter_mut().find(|r| r.id == id) {
            r.size_bytes = size;
        }
    }

    fn set_hash(&self, id: &str, hash: &str) {
        if let Some(r) = self.downloads.lock().unwrap().rows.iter_mut().find(|r| r.id == id) {
            r.sha256 = hash.to_string();
        }
    }

    async fn interrupted(&self, row: &DownloadRow, have: u64) -> End {
        self.note_progress(&row.id, have);
        if row.capped {
            return End::Failed(format!("the connection broke off after {} KB; {CAPPED_AGAIN}", have / 1024));
        }
        End::Failed(format!("the connection broke off after {} MB; Resume continues from there", have / MB))
    }
}
