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

use super::hub::repo::{valid_repo_id, Gated, Kind};
use super::hub::HubError;
use super::move_root::waiting::Waiting;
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
    Queued(DownloadRow),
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

fn refusal(e: HubError) -> Refusal {
    match e {
        HubError::Unauthorized { .. } => Refusal::Conflict(e.to_string()),
        HubError::NotFound => Refusal::Missing(e.to_string()),
        other => Refusal::Upstream(other.to_string()),
    }
}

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
    pub(super) async fn models_free_mb(&self) -> Option<u64> {
        match &self.disk {
            Disk::Fixed(v) => *v,
            Disk::Probe => library::free_mb_at(&self.models_dir()).await,
        }
    }

    /// The row a start queued (tests: a start that linked an existing file is a conflict there).
    #[cfg(test)]
    pub async fn start_download(self: &Arc<Self>, repo: &str, file: &str) -> Outcome<DownloadRow> {
        match self.start_one(repo, file).await? {
            Started::Queued(row) => Ok(row),
            Started::Linked(dest) => Err(Refusal::Conflict(format!("{} was linked to a file already in the folder", dest.display()))),
        }
    }

    /// `POST /api/local-models/downloads {repo, file}`: the owner's click. Nothing is written until every
    /// check has passed. A file with the Hub's size and SHA-256 that is already in the models folder is HARD linked to the destination
    /// and nothing is downloaded (models-folder.md section 7).
    pub async fn start_one(self: &Arc<Self>, repo: &str, file: &str) -> Outcome<Started> {
        if let Some(why) = self.models_busy() {
            return Err(Refusal::Conflict(why));
        }
        if !valid_repo_id(repo) {
            return Err(Refusal::Invalid(format!("\"{repo}\" is not a repository (author/name)")));
        }
        if !file.to_ascii_lowercase().ends_with(".gguf") {
            return Err(Refusal::Invalid("only .gguf files are downloaded".into()));
        }
        // Nothing is downloaded when the models folder is not ready (models-folder.md section 2); the default folder is made by the transfer.
        let root = self.models_root_to_queue().map_err(|u| Refusal::Conflict(u.to_string()))?;
        let dest = library::dest_path(&root, repo, file).map_err(Refusal::Invalid)?;
        let id = download_id(repo, file);
        if let Some(r) = self.download_rows().iter().find(|r| r.id == id) {
            return Err(Refusal::Conflict(format!("{file} is already in the downloads ({:?})", r.state).to_lowercase()));
        }
        if dest.exists() {
            return Err(Refusal::Conflict(format!("{} is already in the library", dest.display())));
        }
        // The Move would bring it from the old folder: a download would be a second copy (models-folder.md section 13).
        if let Some(from) = self.waiting_now(false).await.at(&dest) {
            return Err(Refusal::Conflict(Waiting::refusal(file, from)));
        }
        let info = self.hub.repo(repo).await.map_err(refusal)?;
        let Some(hub_file) = info.file(file) else {
            return Err(Refusal::Missing(format!("{repo} has no file {file}")));
        };
        if hub_file.kind == Kind::Imatrix {
            return Err(Refusal::Invalid("an imatrix file is not a model".into()));
        }
        if let Some(n) = hub_file.parts {
            return Err(Refusal::Invalid(format!("{file} is split into {n} parts: download them with another tool and use Add from disk")));
        }
        let Some(sha) = hub_file.sha256.clone() else {
            return Err(Refusal::Conflict(format!("the Hub publishes no checksum for {file}, so it could not be verified: it is not downloaded")));
        };
        if hub_file.size_bytes == 0 {
            return Err(Refusal::Conflict(format!("the Hub gives no size for {file}")));
        }
        if info.gated != Gated::No && self.hub.token().await.is_none() {
            return Err(refusal(HubError::Unauthorized { token_set: false }));
        }
        // The same file already in the folder (same size and SHA-256, read from its bytes): linked, nothing is fetched. Whole files are read
        // off the request's thread. A link that cannot be made (another file system) falls through to the download.
        let (lm, hash, size, to) = (self.clone(), sha.clone(), hub_file.size_bytes, dest.clone());
        if super::move_root::run::polite(move || lm.link_existing(&hash, size, &to)).await.ok().flatten().is_some() {
            self.presets_changed();
            self.emit_downloads();
            return Ok(Started::Linked(dest));
        }
        let have = std::fs::metadata(part_path(&dest.to_string_lossy())).map(|m| m.len()).unwrap_or(0).min(hub_file.size_bytes);
        let need = need_bytes(hub_file.size_bytes - have);
        if let Some(free) = self.models_free_mb().await {
            if free * MB < need {
                return Err(Refusal::Conflict(format!(
                    "not enough disk space for {file}: {free} MB are free where models are kept ({}) and {} MB are needed (the file and 10 % more). Free some space or choose another folder.",
                    self.models_dir().display(),
                    need.div_ceil(MB)
                )));
            }
        }
        let row = DownloadRow { id: id.clone(), repo: repo.into(), file: file.into(), dest: dest.to_string_lossy().into_owned(), size_bytes: hub_file.size_bytes, sha256: sha, done_bytes: have, state: DlState::Queued, error: None, url: None, capped: false, transfer: String::new() };
        {
            // Looked at again under the lock: two quick starts of the same file never queue it twice.
            let mut d = self.downloads.lock().unwrap();
            if d.rows.iter().any(|r| r.id == id) {
                return Err(Refusal::Conflict(format!("{file} is already in the downloads")));
            }
            d.rows.push(row.clone());
        }
        self.persist_downloads();
        self.emit_downloads();
        self.pump();
        Ok(Started::Queued(row))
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
