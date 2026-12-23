//! What the page asks of the Hub (local-models.md section 10): search, the dialog of one repository,
//! and the token. Every answer is data for the page; the card text goes to the page only, never to a
//! tool or a prompt.

use serde_json::{json, Value};

use super::hub::repo::{is_full_precision, repo_from_input, Kind, Repo};
use super::hub::search::{cursor_of, license_warnings, parse_hits, search_path, Sort};
use super::hub::HubError;
use super::pull::{Outcome, Refusal};
use super::{library, placement, LocalModels};

/// The card is read up to this many bytes (local-models.md section 10).
pub const CARD_CAP: usize = 256 * 1024;
const MB: u64 = 1024 * 1024;

fn refusal(e: HubError) -> Refusal {
    match e {
        HubError::Unauthorized { .. } => Refusal::Conflict(e.to_string()),
        HubError::NotFound => Refusal::Missing(e.to_string()),
        other => Refusal::Upstream(other.to_string()),
    }
}

/// The card as text: the front matter (`---` ... `---`) dropped, control characters other than line breaks
/// and tabs dropped. Nothing is interpreted.
pub fn clean_card(raw: &str) -> String {
    let text = raw.replace("\r\n", "\n");
    let body = match text.strip_prefix("---\n") {
        Some(rest) => rest.split_once("\n---\n").map(|(_, b)| b).unwrap_or(&text),
        None => &text,
    };
    body.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect::<String>().trim().to_string()
}

impl LocalModels {
    /// `GET /api/local-models/hub/search`: by name or author, or a pasted link or `author/repo`.
    pub async fn hub_search(&self, q: &str, sort: Sort, cursor: Option<&str>) -> Outcome<Value> {
        let q = q.trim();
        if q.is_empty() {
            return Err(Refusal::Invalid("type a name, an author or a repository link".into()));
        }
        if q.len() > 200 {
            return Err(Refusal::Invalid("the search text is too long".into()));
        }
        if !q.contains(' ') && (q.contains('/') || q.contains("huggingface.co")) {
            if let Some(id) = repo_from_input(q) {
                let repo = self.hub.repo(&id).await.map_err(refusal)?;
                let hit = json!({"id": repo.id, "author": repo.author, "downloads": repo.downloads, "likes": repo.likes, "createdAt": null, "license": repo.license});
                return Ok(json!({"items": [hit], "next": null, "direct": true}));
            }
        }
        let answer = self.hub.get_json(&search_path(q, sort, cursor)).await.map_err(refusal)?;
        Ok(json!({"items": parse_hits(&answer.value), "next": answer.next.as_deref().and_then(cursor_of), "direct": false}))
    }

    /// The facts and files of one repository for the dialog.
    pub async fn hub_repo_view(&self, id: &str, offload: bool) -> Outcome<Value> {
        let repo = self.hub.repo(id).await.map_err(refusal)?;
        let machine = self.machine().await;
        let token_set = self.hub.token().await.is_some();
        let card = match self.hub.get_text(&format!("/{id}/resolve/main/README.md"), CARD_CAP).await {
            Ok(Some((raw, cut))) => Some((clean_card(&raw), cut)),
            // A card that cannot be read does not stop the dialog.
            Ok(None) | Err(_) => None,
        };
        let dir = self.models_dir();
        let sparse = repo_is_sparse(&repo);
        let (mut files, companions) = self.file_rows(&repo, &machine, offload || sparse);
        if let Some(i) = recommend_file(&files) {
            files[i]["recommended"] = json!(true);
        }
        Ok(json!({
            "id": repo.id, "author": repo.author, "license": {"id": repo.license, "warnings": license_warnings(repo.license.as_deref(), repo.gated)},
            "gated": repo.gated, "tokenSet": token_set, "baseModels": repo.base_models, "tags": repo.tags.iter().take(30).collect::<Vec<_>>(),
            "downloads": repo.downloads, "likes": repo.likes, "lastModified": repo.last_modified, "architecture": repo.architecture,
            "contextLength": repo.context_length, "parameters": repo.parameters, "sparse": sparse,
            "card": card.as_ref().map(|c| c.0.clone()), "cardCut": card.map(|c| c.1).unwrap_or(false),
            "files": files, "companions": companions,
            "storedIn": dir.join(kagent_core::models_folder::scan::OWN).join("hf").join(safe(&repo.author)).join(safe(repo_name(&repo))),
            "link": format!("https://huggingface.co/{}", repo.id),
        }))
    }
}

/// A mixture of experts by the repository's name or architecture.
pub fn repo_is_sparse(repo: &Repo) -> bool {
    placement::is_sparse(&repo.id, None) || repo.architecture.as_deref().is_some_and(|a| a.to_ascii_lowercase().contains("moe"))
}

impl LocalModels {
    /// The model files of a repository as rows, with where each fits; and the companion files apart.
    pub(super) fn file_rows(&self, repo: &Repo, machine: &super::Machine, offload_ok: bool) -> (Vec<Value>, Vec<Value>) {
        let dir = self.models_dir();
        let mut files = Vec::new();
        let mut companions = Vec::new();
        for f in &repo.files {
            let size_mb = f.size_bytes.div_ceil(MB);
            if f.kind != Kind::Model {
                companions.push(json!({"file": f.file, "sizeMb": size_mb, "kind": f.kind}));
                continue;
            }
            let place = placement::place(placement::need_for_file(size_mb), &machine.gpus, machine.ram_free_mb, machine.ram_total_mb, offload_ok);
            let dest = self.placed_dest(&dir, &repo.id, &f.file);
            // A split set downloads as all of its shards (section 13B.3): each needs its own hash and size.
            let hashed = if f.parts.is_some() { !f.shards.is_empty() && f.shards.iter().all(|s| s.sha256.is_some()) } else { f.sha256.is_some() };
            let sized = if f.parts.is_some() { f.shards.iter().all(|s| s.size_bytes > 0) } else { f.size_bytes > 0 };
            let reason = match (hashed, sized, &dest) {
                (false, ..) => Some("The Hub publishes no checksum for this file, so it could not be verified".to_string()),
                (_, false, _) => Some("The Hub gives no size for this file".to_string()),
                (.., Err(e)) => Some(e.clone()),
                _ => None,
            };
            let exists = match f.parts {
                Some(_) => super::catalog::files(&f.file).iter().all(|n| self.placed_dest(&dir, &repo.id, n).is_ok_and(|d| d.exists())),
                None => dest.as_ref().is_ok_and(|d| d.exists()),
            };
            files.push(json!({
                "file": f.file, "sizeMb": size_mb, "quantisation": f.quantisation, "sha256": f.sha256, "parts": f.parts,
                "placement": place, "downloadable": reason.is_none() && !exists, "reason": reason, "exists": exists,
                "dest": dest.as_ref().ok(), "fullPrecision": is_full_precision(f.quantisation.as_deref()),
            }));
        }
        (files, companions)
    }
}

fn repo_name(r: &Repo) -> &str {
    r.id.split_once('/').map(|(_, n)| n).unwrap_or("")
}

fn safe(s: &str) -> &str {
    library::safe_part(s).unwrap_or("_")
}

/// The file recommended for this machine: the largest that fits one card, else the largest that fits all
/// cards; never a full-precision file, never one that cannot be downloaded.
pub fn recommend_file(files: &[Value]) -> Option<usize> {
    let pick = |class: &str| {
        files
            .iter()
            .enumerate()
            .filter(|(_, f)| f["downloadable"] == true && f["fullPrecision"] == false && f["placement"]["class"] == class)
            .max_by_key(|(_, f)| f["sizeMb"].as_u64().unwrap_or(0))
            .map(|(i, _)| i)
    };
    pick("oneCard").or_else(|| pick("allCards"))
}
