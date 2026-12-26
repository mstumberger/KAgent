//! The start of a download that is a split model (local-models.md section 13B.3): every shard of the set is one row of the downloads
//! (its own size, hash, resume and check), a shard already checked at its place is skipped, and a shard that another set has in common
//! is hard linked from the lookup of checked files (`shards.rs`) instead of downloaded. Nothing is written until every check passed.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{json, Value};

use super::download::{Started, download_id, need_bytes, part_path, DlState, DownloadRow, MB};
use super::hub::repo::{valid_repo_id, Gated};
use super::hub::HubError;
use super::move_root::waiting::Waiting;
use super::pull::{Outcome, Refusal};
use super::{catalog, LocalModels};

fn refusal(e: HubError) -> Refusal {
    match e {
        HubError::Unauthorized { .. } => Refusal::Conflict(e.to_string()),
        HubError::NotFound => Refusal::Missing(e.to_string()),
        other => Refusal::Upstream(other.to_string()),
    }
}

/// One shard as the start sees it.
struct Part {
    file: String,
    dest: PathBuf,
    size: u64,
    sha: String,
}

impl LocalModels {
    /// `POST /api/local-models/downloads {repo, file}`: one file (`start_download`, section 11), or every shard of a split set named by
    /// its first. The answer: the rows that were queued and the shards that were linked.
    pub async fn start_install(self: &Arc<Self>, repo: &str, file: &str) -> Outcome<Value> {
        if catalog::files(file).len() < 2 {
            return Ok(match self.start_one(repo, file).await? {
                Started::Queued(row) => json!({"rows": [row], "linked": []}),
                Started::Linked(dest) => json!({"rows": [], "linked": [dest]}),
            });
        }
        self.start_split(repo, file).await
    }

    async fn start_split(self: &Arc<Self>, repo: &str, file: &str) -> Outcome<Value> {
        if let Some(why) = self.models_busy() {
            return Err(Refusal::Conflict(why));
        }
        if !valid_repo_id(repo) {
            return Err(Refusal::Invalid(format!("\"{repo}\" is not a repository (author/name)")));
        }
        if !file.to_ascii_lowercase().ends_with(".gguf") {
            return Err(Refusal::Invalid("only .gguf files are downloaded".into()));
        }
        let names = catalog::files(file);
        // Nothing is downloaded when the models folder is not ready (models-folder.md section 2).
        let root = self.models_root_to_queue().map_err(|u| Refusal::Conflict(u.to_string()))?;
        let dests = catalog::dests(&root, repo, file).map_err(Refusal::Invalid)?;
        let rows = self.download_rows();
        if let Some(name) = names.iter().find(|n| rows.iter().any(|r| r.id == download_id(repo, n))) {
            return Err(Refusal::Conflict(format!("{name} is already in the downloads")));
        }
        let waiting = self.waiting_now(false).await;
        if let Some((name, from)) = names.iter().zip(&dests).find_map(|(n, d)| waiting.at(d).map(|f| (n, f))) {
            return Err(Refusal::Conflict(Waiting::refusal(name, from)));
        }
        let info = self.hub.repo(repo).await.map_err(refusal)?;
        let Some(set) = info.file(file) else {
            return Err(Refusal::Missing(format!("{repo} has no file {file}")));
        };
        let listed: Vec<_> = names.iter().filter_map(|n| set.shards.iter().find(|s| s.file == *n)).collect();
        if listed.len() != names.len() || set.parts != Some(names.len() as u32) {
            return Err(Refusal::Conflict(format!("{file} is a set of {} parts and the Hub lists {}", names.len(), listed.len())));
        }
        let mut parts = Vec::new();
        for (s, dest) in listed.into_iter().zip(dests) {
            let Some(sha) = s.sha256.clone() else {
                return Err(Refusal::Conflict(format!("the Hub publishes no checksum for {}, so it could not be verified: nothing is downloaded", s.file)));
            };
            if s.size_bytes == 0 {
                return Err(Refusal::Conflict(format!("the Hub gives no size for {}", s.file)));
            }
            parts.push(Part { file: s.file.clone(), dest, size: s.size_bytes, sha });
        }
        if info.gated != Gated::No && self.hub.token().await.is_none() {
            return Err(refusal(HubError::Unauthorized { token_set: false }));
        }
        // A shard at its place: kept when KAgent checked it, else the start is refused (it is nobody's to overwrite).
        let mut todo = Vec::new();
        for p in parts {
            if std::fs::symlink_metadata(&p.dest).is_err() {
                todo.push(p);
            } else if !self.is_checked(&p.dest, &p.sha, p.size) {
                return Err(Refusal::Conflict(format!("{} is already there and KAgent did not download it: delete it or use Add from disk", p.dest.display())));
            }
        }
        if todo.is_empty() {
            return Err(Refusal::Conflict(format!("{file} is already in the library")));
        }
        let have = |p: &Part| std::fs::metadata(part_path(&p.dest.to_string_lossy())).map(|m| m.len()).unwrap_or(0).min(p.size);
        let need: u64 = todo.iter().filter(|p| !self.already_here(&p.sha, p.size)).map(|p| need_bytes(p.size - have(p))).sum();
        if let Some(free) = self.models_free_mb().await {
            if free * MB < need {
                return Err(Refusal::Conflict(format!(
                    "not enough disk space for {file}: {free} MB are free where models are kept ({}) and {} MB are needed (the parts that must come down and 10 % more). Free some space or choose another folder.",
                    self.models_dir().display(),
                    need.div_ceil(MB)
                )));
            }
        }
        let mut queued = Vec::new();
        let mut linked = Vec::new();
        for p in todo {
            // The candidate is read whole before the link: off the request's thread.
            let (lm, sha, size, dest) = (self.clone(), p.sha.clone(), p.size, p.dest.clone());
            if super::move_root::run::polite(move || lm.link_existing(&sha, size, &dest)).await.ok().flatten().is_some() {
                linked.push(p.dest.clone());
                continue;
            }
            let done_bytes = have(&p);
            queued.push(DownloadRow { id: download_id(repo, &p.file), repo: repo.into(), file: p.file, dest: p.dest.to_string_lossy().into_owned(), size_bytes: p.size, sha256: p.sha, done_bytes, state: DlState::Queued, error: None, url: None, capped: false, transfer: String::new(), blob: None });
        }
        if queued.is_empty() {
            // Every missing shard was linked: the model is complete now.
            self.presets_changed();
            self.emit_downloads();
        } else {
            {
                // Looked at again under the lock: a second start of the same shard while this one read the Hub is refused, never queued twice.
                let mut d = self.downloads.lock().unwrap();
                if let Some(q) = queued.iter().find(|q| d.rows.iter().any(|r| r.id == q.id)) {
                    return Err(Refusal::Conflict(format!("{} is already in the downloads", q.file)));
                }
                d.rows.extend(queued.iter().cloned());
            }
            self.persist_downloads();
            self.emit_downloads();
            self.pump();
        }
        Ok(json!({"rows": queued, "linked": linked}))
    }
}
