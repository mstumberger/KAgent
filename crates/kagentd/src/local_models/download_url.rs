//! Downloads of a file at an address on GitHub's release hosts (ocr.md section 10.3): the OCR helper and the language data. They
//! use the machinery of `download.rs` and `download_run.rs` (resume, the free-space check, the SHA-256 before the file is put in
//! place, pause and cancel, the list on the Local models page); only where the bytes come from differs.

use std::path::PathBuf;
use std::sync::Arc;

use super::download::{download_id, need_bytes, DlState, DownloadRow, MB};
#[cfg(test)]
use super::download::NO_CHECKSUM;
use super::pull::{Outcome, Refusal};
use super::{library, Disk, LocalModels};

/// Called with the row of a download that finished (its checksum matched and the file is in place).
pub type DoneHook = Arc<dyn Fn(DownloadRow) + Send + Sync>;

/// The group of the downloads of a dataset's files (datasets.md section 9): their rows show in the downloads list under this name.
pub const DATASET_GROUP: &str = "training-dataset";
/// A small dataset file whose git blob id is not the listing's (datasets.md section 5).
pub const BLOB_MISMATCH: &str = "the file did not match the Hub's git id and was deleted";
/// A dataset file whose SHA-256 is not the listing's: the listing is the pin, so the file changed on the Hub (datasets.md section 5).
pub const DATASET_CHANGED: &str = "the file changed on the Hub since you looked at it: look at it again";

/// The owner's click on Download of a dataset (datasets.md section 11): only the route's handler makes one (a source walk checks it), and
/// `start_dataset_download` takes one, so no tool, agent token or model can start a dataset download.
#[cfg(test)]
pub struct DatasetClick(pub(crate) ());

/// One file of a dataset, pinned by the listing the owner looked at.
#[cfg(test)]
pub struct PinnedFile<'a> {
    /// Unique among the downloads: `<repo>@<rev12>/<path>`.
    pub file: &'a str,
    /// The resolver address on `huggingface.co`, with the pinned revision in it.
    pub url: &'a str,
    pub dest: PathBuf,
    pub size: u64,
    /// The SHA-256 of an LFS file (64 hex), or
    pub sha256: Option<&'a str>,
    /// the git blob id of a small file (40 or 64 hex): exactly one of the two.
    pub blob: Option<&'a str>,
}

/// A pinned file as the queue takes it.
struct Pinned<'a> {
    group: &'a str,
    file: &'a str,
    url: &'a str,
    dest: PathBuf,
    size: u64,
    sha256: String,
    blob: Option<String>,
}

/// What a capped download (a local speech file) is.
pub struct CappedFile<'a> {
    pub url: &'a str,
    pub dest: PathBuf,
    /// The most bytes it may have.
    pub cap: u64,
    /// The pinned or recorded hash, or `None` (what comes is recorded).
    pub sha256: Option<&'a str>,
    /// A plain file already at `dest` (that the caller checked) is replaced by the finished download, by the rename; else one there is
    /// refused.
    pub over: bool,
}

impl LocalModels {
    /// Add a hook called with every finished row; each hook looks at the row's group (`ocr`, `speech`) and ignores the others.
    pub fn set_done_hook(&self, hook: DoneHook) {
        self.done_hook.lock().unwrap().push(hook);
    }

    /// The row of a download of `group`/`file`, if one is in the list.
    pub fn url_row(&self, group: &str, file: &str) -> Option<DownloadRow> {
        let id = download_id(group, file);
        self.download_rows().into_iter().find(|r| r.id == id)
    }

    /// Start the download of a local speech file (local-speech.md section 5). A capped row of the same file that failed is replaced. Only
    /// the owner's click.
    pub async fn start_capped_download(self: &Arc<Self>, group: &str, file: &str, c: CappedFile<'_>) -> Outcome<DownloadRow> {
        let CappedFile { url, dest, cap, sha256, over } = c;
        if let Some(row) = self.url_row(group, file) {
            if !matches!(row.state, DlState::Failed | DlState::Paused) {
                return Err(Refusal::Conflict(format!("{file} is already downloading")));
            }
            self.drop_download(&row.id);
        }
        match std::fs::symlink_metadata(&dest) {
            Ok(m) if !(over && m.file_type().is_file()) => return Err(Refusal::Conflict(format!("{} is already there", dest.display()))),
            _ => {}
        }
        let dir = dest.parent().map(PathBuf::from).unwrap_or_default();
        let free = match &self.disk {
            Disk::Fixed(v) => *v,
            Disk::Probe => library::free_mb_at(&dir).await,
        };
        if let Some(free) = free {
            if free * MB < need_bytes(cap) {
                return Err(Refusal::Conflict(format!("not enough disk space for {file}: {free} MB are free in {} and up to {} MB are needed (the file and 10 % more)", dir.display(), need_bytes(cap).div_ceil(MB))));
            }
        }
        let row = DownloadRow { id: download_id(group, file), repo: group.into(), file: file.into(), dest: dest.to_string_lossy().into_owned(), size_bytes: cap, sha256: sha256.unwrap_or_default().into(), done_bytes: 0, state: DlState::Queued, error: None, url: Some(url.into()), capped: true, transfer: uuid::Uuid::new_v4().simple().to_string(), blob: None };
        self.downloads.lock().unwrap().rows.push(row.clone());
        self.persist_downloads();
        self.emit_downloads();
        self.pump();
        Ok(row)
    }

    /// Start (or resume) the download of `url` into `dest`: the size and the SHA-256 are the caller's pins. Only the owner's click calls this.
    pub async fn start_url_download(self: &Arc<Self>, group: &str, file: &str, url: &str, dest: PathBuf, size: u64, sha256: &str) -> Outcome<DownloadRow> {
        if let Some(row) = self.url_row(group, file) {
            return match row.state {
                DlState::Paused | DlState::Failed => {
                    self.resume_download(&row.id)?;
                    Ok(self.url_row(group, file).unwrap_or(row))
                }
                _ => Err(Refusal::Conflict(format!("{file} is already downloading"))),
            };
        }
        self.queue_pinned(Pinned { group, file, url, dest, size, sha256: sha256.into(), blob: None }).await
    }

    /// Start the download of one file of a dataset (datasets.md sections 3 and 5): the owner's click only (`DatasetClick`, made by the
    /// route's handler alone), always the group `training-dataset`, a file pinned by its size and exactly one checksum (the SHA-256 of an LFS
    /// file, or the git blob id of a small one). A file without a checksum is refused here, before anything is queued: no file is ever accepted
    /// unverified. A row of the same file already in the list is a conflict (a dataset's folder is new at every start). (`cfg(test)` until
    /// the routes of the datasets feature call it.)
    #[cfg(test)]
    pub async fn start_dataset_download(self: &Arc<Self>, _click: &DatasetClick, p: PinnedFile<'_>) -> Outcome<DownloadRow> {
        let PinnedFile { file, url, dest, size, sha256, blob } = p;
        let sha_ok = sha256.is_some_and(|s| super::blob::is_hex(s, 64));
        let blob_ok = blob.is_some_and(|b| super::blob::is_hex(b, 40) || super::blob::is_hex(b, 64));
        if sha_ok == blob_ok || sha256.is_some() != sha_ok || blob.is_some() != blob_ok {
            return Err(Refusal::Invalid(NO_CHECKSUM.into()));
        }
        if let Some(row) = self.url_row(DATASET_GROUP, file) {
            return Err(Refusal::Conflict(format!("{file} is already in the downloads ({:?})", row.state).to_lowercase()));
        }
        if std::fs::symlink_metadata(&dest).is_ok() {
            return Err(Refusal::Conflict(format!("{} is already there", dest.display())));
        }
        let (sha256, blob) = (sha256.unwrap_or_default().to_string(), blob.map(String::from));
        self.queue_pinned(Pinned { group: DATASET_GROUP, file, url, dest, size, sha256, blob }).await
    }

    /// The common body of the pinned downloads: the free space for the rest of the file and 10 %, the row persisted and queued.
    async fn queue_pinned(self: &Arc<Self>, p: Pinned<'_>) -> Outcome<DownloadRow> {
        let Pinned { group, file, url, dest, size, sha256, blob } = p;
        if dest.exists() {
            return Err(Refusal::Conflict(format!("{} is already there", dest.display())));
        }
        let dir = dest.parent().map(PathBuf::from).unwrap_or_default();
        let have = std::fs::metadata(super::download::part_path(&dest.to_string_lossy())).map(|m| m.len()).unwrap_or(0).min(size);
        let need = need_bytes(size - have);
        let free = match &self.disk {
            Disk::Fixed(v) => *v,
            Disk::Probe => library::free_mb_at(&dir).await,
        };
        if let Some(free) = free {
            if free * MB < need {
                return Err(Refusal::Conflict(format!("not enough disk space for {file}: {free} MB are free in {} and {} MB are needed (the file and 10 % more)", dir.display(), need.div_ceil(MB))));
            }
        }
        let row = DownloadRow {
            id: download_id(group, file),
            repo: group.into(),
            file: file.into(),
            dest: dest.to_string_lossy().into_owned(),
            size_bytes: size,
            sha256,
            done_bytes: have,
            state: DlState::Queued,
            error: None,
            url: Some(url.into()),
            capped: false,
            transfer: String::new(),
            blob,
        };
        {
            // Looked at again under the lock: two quick starts of the same file never queue it twice.
            let mut d = self.downloads.lock().unwrap();
            if d.rows.iter().any(|r| r.id == row.id) {
                return Err(Refusal::Conflict(format!("{file} is already in the downloads")));
            }
            d.rows.push(row.clone());
        }
        self.persist_downloads();
        self.emit_downloads();
        self.pump();
        Ok(row)
    }
}
