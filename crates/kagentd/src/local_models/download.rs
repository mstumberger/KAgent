//! Downloads of one named file of a Hub repository (local-models.md section 11): the owner's click
//! only, a free-space check before the first byte, resume by range requests, the Hub's SHA-256 at the
//! end, pause, cancel, two at a time, and state that survives a restart (as `paused`: nothing starts
//! by itself). The transfer is in `download_run.rs`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use kagent_core::protocol::AgentEvent;

use super::hub::HubError;
use super::pull::{Outcome, Refusal};
use super::{library, Disk, LocalModels};

pub const MB: u64 = 1024 * 1024;
/// At most this many files come down at once.
pub const MAX_ACTIVE: usize = 2;
const EVENT_EVERY: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DlState {
    Queued,
    Downloading,
    Paused,
    /// All bytes are here: the checksum is being computed.
    Verifying,
    Failed,
}

/// What the start of one file did: queued a download, or linked a file that is already in the folder (a single download leaves no row
/// to show it, so the answer says so).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Started {
    /// Boxed: a row is large beside a path (clippy's large_enum_variant, since rows carry the blob id of a dataset file).
    Queued(Box<DownloadRow>),
    Linked(std::path::PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DownloadRow {
    pub id: String,
    pub repo: String,
    pub file: String,
    /// Where the finished file goes.
    pub dest: String,
    pub size_bytes: u64,
    /// The Hub's SHA-256 of the file, lower-case hex.
    pub sha256: String,
    pub done_bytes: u64,
    pub state: DlState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Set for a download that is not a file of a Hub repository (the OCR files, `download_url.rs`): the address, on GitHub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// A download of local speech (local-speech.md section 5): `size_bytes` is a cap until the answer's `Content-Length` (required, not
    /// above it) makes it exact; no resume, each try starts from zero; any failure deletes the `.part` file; an empty `sha256` means no
    /// hash is known yet and the one computed is kept in the row (trust on first use).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub capped: bool,
    /// The identity of this start of a capped row (security review 2 of local speech, S3): its part file is `<dest>.<transfer>.part`, so
    /// a transfer still running after its row was cancelled never touches the file of a newer start, and only the transfer of the row in
    /// the list finishes it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub transfer: String,
    /// The git blob id of a small file of a dataset (datasets.md section 5): 40 or 64 lower-case hex, set exactly when `sha256` is empty.
    /// The file is checked against it before it is put in place (`blob.rs`). Rows saved before the field read it as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob: Option<String>,
}

/// The answer to a pause of a download of local speech.
pub const CAPPED_NO_PAUSE: &str = "a download of local speech cannot be paused (it never resumes): Cancel it here, or Remove it on the Speech card";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stop {
    Pause,
    Cancel,
}

#[derive(Default)]
pub struct Downloads {
    pub(super) rows: Vec<DownloadRow>,
    pub(super) tokens: HashMap<String, CancellationToken>,
    pub(super) stops: HashMap<String, Stop>,
    last_event: Option<Instant>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Saved {
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    rows: Vec<DownloadRow>,
}

/// `dl-` and ten hex digits of the repository and file.
pub fn download_id(repo: &str, file: &str) -> String {
    let h = Sha256::digest(format!("{repo}\0{file}").as_bytes());
    format!("dl-{}", h[..5].iter().map(|b| format!("{b:02x}")).collect::<String>())
}

/// The note of a queued model file while the models folder is not ready.
pub const WAITING: &str = "waiting for the models folder";

/// What the free space must cover for `remaining` bytes: the bytes and 10 %.
pub fn need_bytes(remaining: u64) -> u64 {
    remaining + remaining / 10
}

/// The part file of a row: `<dest>.<transfer>.part` for a capped row with an identity, else `<dest>.part`.
pub fn row_part(row: &DownloadRow) -> PathBuf {
    if row.capped && !row.transfer.is_empty() {
        let mut p = PathBuf::from(&row.dest);
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        p.set_file_name(format!("{name}.{}.part", row.transfer));
        return p;
    }
    part_path(&row.dest)
}

pub fn part_path(dest: &str) -> PathBuf {
    let mut p = PathBuf::from(dest);
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    p.set_file_name(format!("{name}.part"));
    p
}

pub(super) fn refusal(e: HubError) -> Refusal {
    match e {
        HubError::Unauthorized { .. } => Refusal::Conflict(e.to_string()),
        HubError::NotFound => Refusal::Missing(e.to_string()),
        other => Refusal::Upstream(other.to_string()),
    }
}

/// What a row is checked against before its file is put in place: the SHA-256, or the git blob id of a small dataset file. A row with
/// neither (that is not capped: a capped row records what came, local-speech.md section 5) is never accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    Sha256(String),
    Blob(String),
    /// A capped row without a hash yet: the one computed is kept (trust on first use).
    FirstUse,
}

/// The check of `row`, or why it has none.
pub fn check_of(row: &DownloadRow) -> Result<Check, &'static str> {
    if !row.sha256.is_empty() {
        return Ok(Check::Sha256(row.sha256.clone()));
    }
    if let Some(b) = row.blob.as_deref().filter(|b| super::blob::is_hex(b, 40) || super::blob::is_hex(b, 64)) {
        return Ok(Check::Blob(b.to_string()));
    }
    if row.capped {
        return Ok(Check::FirstUse);
    }
    Err(NO_CHECKSUM)
}

/// The refusal of a file without any checksum.
pub const NO_CHECKSUM: &str = "a dataset file needs a checksum";

impl LocalModels {
    pub fn download_rows(&self) -> Vec<DownloadRow> {
        self.downloads.lock().unwrap().rows.clone()
    }

    fn downloads_file(&self) -> PathBuf {
        self.dirs.data.join("models").join("downloads.json")
    }

    pub(super) fn persist_downloads(&self) {
        let rows = self.download_rows();
        let file = self.downloads_file();
        let saved = Saved { schema_version: 1, rows };
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = kagent_core::atomic::write(&file, serde_json::to_string_pretty(&saved).unwrap_or_default().as_bytes());
    }

    pub(super) fn emit_downloads(&self) {
        let _ = self.events.send(AgentEvent::ModelDownloadsChanged { downloads: serde_json::json!(self.download_rows()) });
    }

    /// Progress of a running file, announced at most twice a second.
    pub(super) fn note_progress(&self, id: &str, done: u64) {
        let emit = {
            let mut d = self.downloads.lock().unwrap();
            if let Some(r) = d.rows.iter_mut().find(|r| r.id == id) {
                r.done_bytes = done;
            }
            let due = d.last_event.is_none_or(|t| t.elapsed() >= EVENT_EVERY);
            if due {
                d.last_event = Some(Instant::now());
            }
            due
        };
        if emit {
            self.emit_downloads();
        }
    }

    pub(super) fn set_download(&self, id: &str, state: DlState, error: Option<String>) {
        {
            let mut d = self.downloads.lock().unwrap();
            if let Some(r) = d.rows.iter_mut().find(|r| r.id == id) {
                r.state = state;
                r.error = error;
            }
        }
        self.persist_downloads();
        self.emit_downloads();
    }

    /// Drop the row `id` only when it is still the start `transfer` (a capped row's identity; empty for the others).
    pub(super) fn drop_if_mine(&self, id: &str, transfer: &str) -> bool {
        let mine = self.downloads.lock().unwrap().rows.iter().any(|r| r.id == id && r.transfer == transfer);
        if mine {
            self.drop_download(id);
        }
        mine
    }

    pub(super) fn drop_download(&self, id: &str) {
        {
            let mut d = self.downloads.lock().unwrap();
            d.rows.retain(|r| r.id != id);
            d.tokens.remove(id);
            d.stops.remove(id);
        }
        self.persist_downloads();
        self.emit_downloads();
    }

    /// At startup: the rows the last run left. Whatever was queued or running is `paused`, with what the
    /// `.part` file holds; nothing is started (local-models.md section 11).
    pub fn restore(&self) {
        let saved: Saved = std::fs::read_to_string(self.downloads_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let mut d = self.downloads.lock().unwrap();
        d.rows = saved.rows;
        for r in &mut d.rows {
            if matches!(r.state, DlState::Queued | DlState::Downloading | DlState::Verifying) {
                r.state = DlState::Paused;
            }
            r.done_bytes = std::fs::metadata(part_path(&r.dest)).map(|m| m.len()).unwrap_or(0).min(r.size_bytes);
            // A capped row never resumes: what an earlier run left is gone, and the row says it failed (the owner presses Install again).
            if r.capped {
                let _ = std::fs::remove_file(row_part(r));
                r.done_bytes = 0;
                if r.state == DlState::Paused {
                    r.state = DlState::Failed;
                    r.error = Some("the daemon stopped during the download: press Install again".into());
                }
            }
        }
    }

    /// The free space of the models folder's disk in MB; `None` when it cannot be told.
    pub(crate) async fn models_free_mb(&self) -> Option<u64> {
        match &self.disk {
            Disk::Fixed(v) => *v,
            Disk::Probe => library::free_mb_at(&self.models_dir()).await,
        }
    }

    /// Start queued rows while fewer than two are running. A model file of the Hub waits while the models folder is not ready
    /// (models-folder.md section 2): it stays queued with the note, and the next pump after the folder is back starts it.
    pub(super) fn pump(self: &Arc<Self>) {
        let ready = self.models_root_to_queue().is_ok();
        loop {
            let next = {
                let mut d = self.downloads.lock().unwrap();
                let active = d.rows.iter().filter(|r| matches!(r.state, DlState::Downloading | DlState::Verifying)).count();
                for r in d.rows.iter_mut().filter(|r| r.state == DlState::Queued && r.url.is_none()) {
                    r.error = (!ready).then(|| WAITING.to_string());
                }
                if active >= MAX_ACTIVE {
                    None
                } else {
                    d.rows.iter_mut().find(|r| r.state == DlState::Queued && (ready || r.url.is_some())).map(|r| {
                        r.state = DlState::Downloading;
                        r.id.clone()
                    })
                }
            };
            let Some(id) = next else { return };
            self.persist_downloads();
            self.emit_downloads();
            let me = self.clone();
            tokio::spawn(async move { me.run_download(&id).await });
        }
    }

    pub fn pause_download(&self, id: &str) -> Outcome<()> {
        let row = self.download_rows().into_iter().find(|r| r.id == id).ok_or_else(|| Refusal::Missing(format!("no download {id}")))?;
        // A download of local speech never resumes, so it is not paused either (security review 2, N4): Cancel or Remove stops it.
        if row.capped {
            return Err(Refusal::Conflict(CAPPED_NO_PAUSE.into()));
        }
        let state = row.state;
        match state {
            DlState::Queued => self.set_download(id, DlState::Paused, None),
            DlState::Downloading => {
                let token = {
                    let mut d = self.downloads.lock().unwrap();
                    d.stops.insert(id.to_string(), Stop::Pause);
                    d.tokens.get(id).cloned()
                };
                if let Some(t) = token { t.cancel() }
            }
            DlState::Verifying => return Err(Refusal::Conflict("the file is being checked: wait a moment".into())),
            DlState::Paused | DlState::Failed => {}
        }
        Ok(())
    }

    pub fn resume_download(self: &Arc<Self>, id: &str) -> Outcome<()> {
        let state = self.download_rows().into_iter().find(|r| r.id == id).map(|r| r.state).ok_or_else(|| Refusal::Missing(format!("no download {id}")))?;
        if !matches!(state, DlState::Paused | DlState::Failed) {
            return Err(Refusal::Conflict("only a paused or failed download is resumed".into()));
        }
        self.set_download(id, DlState::Queued, None);
        self.pump();
        Ok(())
    }

    /// Stop and forget a download, deleting what was written.
    pub fn cancel_download(&self, id: &str) -> Outcome<()> {
        let row = self.download_rows().into_iter().find(|r| r.id == id).ok_or_else(|| Refusal::Missing(format!("no download {id}")))?;
        let token = {
            let mut d = self.downloads.lock().unwrap();
            d.stops.insert(id.to_string(), Stop::Cancel);
            d.tokens.get(id).cloned()
        };
        // A running transfer (downloading or verifying) is stopped through its token and ends the row itself: the row stays until then,
        // so no second start of the same file can begin while the first one still runs.
        match token {
            Some(t) => t.cancel(),
            None => {
                let _ = std::fs::remove_file(row_part(&row));
                self.drop_download(id);
            }
        }
        Ok(())
    }
}
