//! Downloads of a file at an address on GitHub's release hosts (ocr.md section 10.3): the OCR helper and the language data. They
//! use the machinery of `download.rs` and `download_run.rs` (resume, the free-space check, the SHA-256 before the file is put in
//! place, pause and cancel, the list on the Local models page); only where the bytes come from differs.

use std::path::PathBuf;
use std::sync::Arc;

use super::download::{download_id, need_bytes, DlState, DownloadRow, MB};
use super::pull::{Outcome, Refusal};
use super::{library, Disk, LocalModels};

/// Called with the row of a download that finished (its checksum matched and the file is in place).
pub type DoneHook = Arc<dyn Fn(DownloadRow) + Send + Sync>;

impl LocalModels {
    /// `group` is the name the rows are listed under (`ocr`).
    pub fn set_done_hook(&self, hook: DoneHook) {
        *self.done_hook.lock().unwrap() = Some(hook);
    }

    /// The row of a download of `group`/`file`, if one is in the list.
    pub fn url_row(&self, group: &str, file: &str) -> Option<DownloadRow> {
        let id = download_id(group, file);
        self.download_rows().into_iter().find(|r| r.id == id)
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
            sha256: sha256.into(),
            done_bytes: have,
            state: DlState::Queued,
            error: None,
            url: Some(url.into()),
        };
        self.downloads.lock().unwrap().rows.push(row.clone());
        self.persist_downloads();
        self.emit_downloads();
        self.pump();
        Ok(row)
    }
}
