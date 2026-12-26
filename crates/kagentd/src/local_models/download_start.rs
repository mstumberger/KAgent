//! The start of a Hub download (local-models.md section 11, models-folder.md section 7): the owner's click, every check before anything is
//! written, the link of a file that is already in the folder. Split from `download.rs` (fix round S15); the rows, the queue and the pump
//! stay there.

use std::sync::Arc;

use super::download::{download_id, need_bytes, part_path, refusal, DlState, DownloadRow, Started, MB};
use super::hub::repo::{valid_repo_id, Gated, Kind};
use super::hub::HubError;
use super::move_root::waiting::Waiting;
use super::pull::{Outcome, Refusal};
use super::{library, LocalModels};

impl LocalModels {
    /// The row a start queued (tests: a start that linked an existing file is a conflict there).
    #[cfg(test)]
    pub async fn start_download(self: &Arc<Self>, repo: &str, file: &str) -> Outcome<DownloadRow> {
        match self.start_one(repo, file).await? {
            Started::Queued(row) => Ok(*row),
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
        let row = DownloadRow { id: id.clone(), repo: repo.into(), file: file.into(), dest: dest.to_string_lossy().into_owned(), size_bytes: hub_file.size_bytes, sha256: sha, done_bytes: have, state: DlState::Queued, error: None, url: None, capped: false, transfer: String::new(), blob: None };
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
        Ok(Started::Queued(Box::new(row)))
    }
}
