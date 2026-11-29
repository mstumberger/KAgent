//! The owner's own list of models (local-models.md section 12): `<config>/models/picks.json`, edited on
//! the page (add from a search hit or the dialog, a note, remove). It is the owner's file; the shipped list
//! (`config/local-models.json`) stays neutral and unchanged. An empty list can be filled with the suggestions
//! the verification step of 2026-11-29 found on the Hub (`config/model-picks.seed.json`), by a button.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::hub::repo::valid_repo_id;
use super::hub_api::{recommend_file, repo_is_sparse};
use super::hub::search::license_warnings;
use super::pull::{Outcome, Refusal};
use super::{library, placement, LocalModels};

const MAX_PICKS: usize = 200;
const MAX_NOTE: usize = 500;

/// A file of a pick with the size the Hub gave when it was found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PickFile {
    pub file: String,
    pub size_mb: u64,
    /// `12 GB` or `24 GB` (what the suggestion was sized for), or empty.
    #[serde(default)]
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Pick {
    pub repo: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub files: Vec<PickFile>,
    /// The day it was added or found (`YYYY-MM-DD`).
    #[serde(default)]
    pub added: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PicksFile {
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    picks: Vec<Pick>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SeedFile {
    #[allow(dead_code)]
    schema_version: u32,
    #[allow(dead_code)]
    note: String,
    picks: Vec<Pick>,
}

/// The suggestions of `config/model-picks.seed.json`.
pub fn seed() -> Vec<Pick> {
    serde_json::from_str::<SeedFile>(include_str!("../../../../config/model-picks.seed.json")).expect("config/model-picks.seed.json is well formed").picks
}

impl LocalModels {
    fn picks_file(&self) -> PathBuf {
        self.dirs.config.join("models").join("picks.json")
    }

    pub fn picks(&self) -> Vec<Pick> {
        std::fs::read_to_string(self.picks_file()).ok().and_then(|t| serde_json::from_str::<PicksFile>(&t).ok()).map(|f| f.picks).unwrap_or_default()
    }

    fn save_picks(&self, picks: Vec<Pick>) -> Outcome<()> {
        let file = self.picks_file();
        let io = |e: std::io::Error| Refusal::Upstream(format!("the list could not be saved ({e})"));
        std::fs::create_dir_all(file.parent().unwrap_or(&self.dirs.config)).map_err(io)?;
        let tmp = file.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(&PicksFile { schema_version: 1, picks }).unwrap_or_default()).map_err(io)?;
        std::fs::rename(tmp, file).map_err(io)
    }

    /// `GET /api/local-models/picks`: each file with where it fits now, and the speed not yet measured.
    pub async fn picks_view(&self, offload: bool) -> Value {
        let machine = self.machine().await;
        let dir = self.models_dir();
        let rows: Vec<Value> = self
            .picks()
            .into_iter()
            .map(|p| {
                let sparse = placement::is_sparse(&p.repo, None);
                let files: Vec<Value> = p
                    .files
                    .iter()
                    .map(|f| {
                        let place = placement::place(placement::need_for_file(f.size_mb), &machine.gpus, machine.ram_free_mb, machine.ram_total_mb, offload || sparse);
                        let have = library::dest_path(&dir, &p.repo, &f.file).is_ok_and(|d| d.exists());
                        json!({"file": f.file, "sizeMb": f.size_mb, "label": f.label, "placement": place, "downloaded": have, "measured": self.measured_for(&p.repo, &f.file)})
                    })
                    .collect();
                json!({"repo": p.repo, "note": p.note, "license": p.license, "licenseWarnings": license_warnings(p.license.as_deref(), super::hub::repo::Gated::No), "added": p.added, "sparse": sparse, "files": files})
            })
            .collect();
        json!({"picks": rows})
    }

    /// What was measured for a file (section 14): nothing is, until a model has answered once.
    fn measured_for(&self, _repo: &str, _file: &str) -> Value {
        Value::Null
    }

    /// `POST /api/local-models/picks {repo, file?, note?}`: the repository is looked up on the Hub (nothing
    /// is added that is not there); `file` is kept with its size, else the one recommended for this machine.
    pub async fn pick_add(&self, repo: &str, file: Option<&str>, note: &str) -> Outcome<()> {
        if !valid_repo_id(repo) {
            return Err(Refusal::Invalid(format!("\"{repo}\" is not a repository (author/name)")));
        }
        if note.chars().count() > MAX_NOTE {
            return Err(Refusal::Invalid(format!("a note is at most {MAX_NOTE} characters")));
        }
        let mut picks = self.picks();
        if picks.iter().any(|p| p.repo == repo) {
            return Err(Refusal::Conflict(format!("{repo} is already in your list")));
        }
        if picks.len() >= MAX_PICKS {
            return Err(Refusal::Conflict(format!("the list holds {MAX_PICKS} models: remove some first")));
        }
        let info = self.hub.repo(repo).await.map_err(|e| match e {
            super::hub::HubError::NotFound => Refusal::Missing(e.to_string()),
            super::hub::HubError::Unauthorized { .. } => Refusal::Conflict(e.to_string()),
            other => Refusal::Upstream(other.to_string()),
        })?;
        let machine = self.machine().await;
        let (rows, _) = self.file_rows(&info, &machine, repo_is_sparse(&info));
        let chosen = match file {
            Some(f) => Some(rows.iter().position(|r| r["file"] == f).ok_or_else(|| Refusal::Missing(format!("{repo} has no file {f}")))?),
            None => recommend_file(&rows),
        };
        let files = chosen.map(|i| PickFile { file: rows[i]["file"].as_str().unwrap_or_default().to_string(), size_mb: rows[i]["sizeMb"].as_u64().unwrap_or(0), label: String::new() }).into_iter().collect();
        picks.push(Pick { repo: repo.to_string(), note: note.trim().to_string(), license: info.license, files, added: Some(chrono::Local::now().format("%Y-%m-%d").to_string()) });
        self.save_picks(picks)
    }

    /// `PATCH /api/local-models/picks {repo, note}`.
    pub fn pick_note(&self, repo: &str, note: &str) -> Outcome<()> {
        if note.chars().count() > MAX_NOTE {
            return Err(Refusal::Invalid(format!("a note is at most {MAX_NOTE} characters")));
        }
        let mut picks = self.picks();
        let p = picks.iter_mut().find(|p| p.repo == repo).ok_or_else(|| Refusal::Missing(format!("{repo} is not in your list")))?;
        p.note = note.trim().to_string();
        self.save_picks(picks)
    }

    /// `DELETE /api/local-models/picks {repo}`.
    pub fn pick_remove(&self, repo: &str) -> Outcome<()> {
        let mut picks = self.picks();
        let before = picks.len();
        picks.retain(|p| p.repo != repo);
        if picks.len() == before {
            return Err(Refusal::Missing(format!("{repo} is not in your list")));
        }
        self.save_picks(picks)
    }

    /// `POST /api/local-models/picks/seed`: the suggestions that are not in the list yet; how many came.
    pub fn pick_seed(&self) -> Outcome<usize> {
        let mut picks = self.picks();
        let mut added = 0;
        for s in seed() {
            if picks.len() < MAX_PICKS && !picks.iter().any(|p| p.repo == s.repo) {
                picks.push(s);
                added += 1;
            }
        }
        if added > 0 {
            self.save_picks(picks)?;
        }
        Ok(added)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seed_parses_and_holds_only_what_the_hub_was_asked_about() {
        let s = seed();
        assert_eq!(s.len(), 11, "eleven of the thirteen were found; two were not");
        let mut repos: Vec<&str> = s.iter().map(|p| p.repo.as_str()).collect();
        repos.sort();
        repos.dedup();
        assert_eq!(repos.len(), 11, "no repository twice");
        for p in &s {
            assert!(valid_repo_id(&p.repo), "{}", p.repo);
            assert!(!p.files.is_empty() && p.files.iter().all(|f| f.file.ends_with(".gguf") && f.size_mb > 0 && ["12 GB", "24 GB"].contains(&f.label.as_str())), "{}", p.repo);
            assert_eq!(p.added.as_deref(), Some("2026-11-29"));
            assert!(p.license.is_some(), "{}", p.repo);
        }
        // Nothing of the plan's speed or score claims is in it.
        let raw = include_str!("../../../../config/model-picks.seed.json");
        for claim in ["tok/s", "tokens/s", "tokens per second", "t/s"] {
            assert!(!raw.contains(claim), "{claim}");
        }
    }
}
