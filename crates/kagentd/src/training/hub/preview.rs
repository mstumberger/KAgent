//! The preview of a dataset (datasets.md sections 2, 3 and 7): on the owner's press only, the Hub's info, the tree at the commit, the README
//! and the viewer, put together without downloading a data file. Previews live in memory: the last 30 minutes, at most 8 (the oldest goes).

use std::sync::Arc;
use std::time::{Duration, Instant};

use rand::RngCore;

use super::cells::clean_text;
use super::formats::{self, classify, classify_converted};
use super::listing::{self, TreeEntry};
use super::types::{HubDataFile, Mapping, NotOffered, Preview, Readme, RowsView, SourceView, ViewerView};
use super::viewer::{Converted, Viewer};
use super::{dataset_id, gated_words, Error, HubDatasets, MAX_NOT_OFFERED, PARQUET_REV, README_CAP};
use crate::local_models::download::MB;

/// A preview is kept this long, and at most this many.
pub const KEEP: Duration = Duration::from_secs(30 * 60);
pub const KEPT: usize = 8;

const INSTRUCTION: [&str; 4] = ["instruction", "prompt", "question", "problem"];
const SOLUTION: [&str; 6] = ["solution", "output", "response", "completion", "answer", "code"];

/// The in-memory previews, newest last.
#[derive(Default)]
pub struct Previews {
    list: std::sync::Mutex<Vec<(Instant, Arc<Preview>)>>,
}

impl Previews {
    pub fn put(&self, p: Preview) -> Arc<Preview> {
        let p = Arc::new(p);
        let mut l = self.list.lock().unwrap();
        l.retain(|(at, _)| at.elapsed() < KEEP);
        l.push((Instant::now(), p.clone()));
        while l.len() > KEPT {
            l.remove(0);
        }
        p
    }

    /// The preview `id`, when it is still kept.
    pub fn get(&self, id: &str) -> Option<Arc<Preview>> {
        let mut l = self.list.lock().unwrap();
        l.retain(|(at, _)| at.elapsed() < KEEP);
        l.iter().find(|(_, p)| p.preview_id == id).map(|(_, p)| p.clone())
    }

    /// Tests: make the preview `id` older by `by`.
    #[cfg(test)]
    pub fn age(&self, id: &str, by: Duration) {
        for (at, p) in self.list.lock().unwrap().iter_mut() {
            if p.preview_id == id {
                *at -= by;
            }
        }
    }
}

/// 16 random hex characters.
fn new_id() -> String {
    let mut b = [0u8; 8];
    rand::rng().fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The mapping guess (datasets.md section 7.1): the registry's field names among the columns; else `instruction` and `solution`.
pub fn guess(columns: &[String]) -> Mapping {
    let find = |names: &[&str]| names.iter().find_map(|n| columns.iter().find(|c| c.as_str() == *n)).cloned();
    Mapping {
        instruction: find(&INSTRUCTION).unwrap_or_else(|| "instruction".into()),
        solution: find(&SOLUTION).unwrap_or_else(|| "solution".into()),
        tests: find(&["tests", "test"]),
        explanation: find(&["explanation", "rationale"]),
    }
}

/// Offered and not offered files of the repository's tree (the card and a licence file are fetched with the data, never listed).
fn repo_files(entries: &[TreeEntry], not: &mut Vec<NotOffered>) -> SourceView {
    let mut files = Vec::new();
    for e in entries.iter().filter(|e| !formats::card_or_licence(&e.path)) {
        match classify(e) {
            Ok(f) => files.push(f),
            Err(n) => not.push(n),
        }
    }
    let total_bytes = files.iter().map(|f| f.size).sum();
    SourceView { files, total_bytes }
}

/// The converted files the viewer listed, each with the SHA-256 and the same size in the converted branch's tree (datasets.md section 3, step 5).
pub fn converted_files(listed: &[Converted], tree: &[TreeEntry], not: &mut Vec<NotOffered>) -> SourceView {
    let mut files: Vec<HubDataFile> = Vec::new();
    for c in listed {
        let entry = tree.iter().find(|e| e.path == c.path);
        let checked = match entry {
            None => Err(NotOffered { path: formats::shown_path(&c.path), size: c.size, reason: formats::NO_PUBLISHED_SUM.into() }),
            Some(e) if e.size != c.size => Err(NotOffered { path: formats::shown_path(&c.path), size: c.size, reason: formats::TWO_LISTINGS.into() }),
            Some(e) => classify_converted(e),
        };
        match checked {
            Ok(f) if !files.iter().any(|x| x.path == f.path) => files.push(f),
            Ok(_) => {}
            Err(n) => not.push(n),
        }
    }
    let total_bytes = files.iter().map(|f| f.size).sum();
    SourceView { files, total_bytes }
}

impl HubDatasets {
    /// `POST /api/training/hub/preview {repo}`: the preview, kept for the download.
    pub async fn preview(&self, input: &str) -> Result<Arc<Preview>, Error> {
        let repo = dataset_id(input)?;
        let hub = &self.lm.hub;
        let (revision, card) = listing::info(hub, &repo).await?;
        let (entries, listing_cut) = listing::tree(hub, &repo, &revision).await?;
        let readme = hub.get_text(&format!("/datasets/{repo}/resolve/{revision}/README.md"), README_CAP).await.ok().flatten().map(|(t, cut)| Readme { text: clean_text(&t), cut });
        let mut viewer = Viewer { client: &self.viewer, repo: &repo, calls: 0 };
        let look = viewer.look().await;
        let mut not = Vec::new();
        let repo_view = repo_files(&entries, &mut not);
        let parquet_files = if look.converted.is_empty() {
            None
        } else {
            match listing::tree(hub, &repo, PARQUET_REV).await {
                Ok((tree, _)) => Some(converted_files(&look.converted, &tree, &mut not)),
                Err(Error::Limited { text, wait_s, bucket }) => return Err(Error::Limited { text, wait_s, bucket }),
                Err(_) => Some(converted_files(&look.converted, &[], &mut not)),
            }
        };
        let not_offered_count = u32::try_from(not.len()).unwrap_or(u32::MAX);
        not.truncate(MAX_NOT_OFFERED);
        let columns: Vec<String> = look.view.features.iter().map(|f| f.name.clone()).collect();
        let free_bytes = self.lm.models_free_mb().await.map(|m| m * MB);
        let token_set = self.lm.hub.token().await.is_some();
        let gated_text = (card.gated != "no").then(|| gated_words(&repo, token_set));
        let preview = Preview {
            preview_id: new_id(),
            url: super::dataset_url(&repo),
            repo,
            revision,
            gated_text,
            card,
            readme,
            viewer: look.view,
            first_rows: look.rows,
            rows_reason: look.rows_reason,
            repo_files: repo_view,
            parquet_files,
            not_offered: not,
            not_offered_count,
            listing_cut,
            mapping_guess: guess(&columns),
            free_bytes,
            models_dir: self.lm.models_dir().display().to_string(),
            viewer_calls: u32::try_from(look.calls).unwrap_or(u32::MAX),
        };
        Ok(self.previews.put(preview))
    }

    /// `POST /api/training/hub/preview/rows {previewId, config, split}`: one `/first-rows` call for a split the preview listed.
    pub async fn preview_rows(&self, preview_id: &str, config: &str, split: &str) -> Result<Result<RowsView, ViewerView>, Error> {
        let p = self.previews.get(preview_id).ok_or_else(|| Error::Missing("this preview has expired: look at it again".into()))?;
        if !p.viewer.splits.iter().any(|s| s.config == config && s.split == split) {
            return Err(Error::Bad("the preview lists no such split".into()));
        }
        let mut viewer = Viewer { client: &self.viewer, repo: &p.repo, calls: 0 };
        match viewer.first_rows(config, split).await {
            Ok(r) => Ok(Ok(r)),
            Err(crate::local_models::hub::HubError::Limited { bucket, wait_s }) => {
                Err(Error::Limited { text: crate::local_models::hub::HubError::Limited { bucket: bucket.clone(), wait_s }.to_string(), wait_s, bucket })
            }
            Err(e) => {
                let mut v = p.viewer.clone();
                let (state, reason, retry) = super::viewer::refusal_words(&e);
                (v.state, v.reason, v.retry_after_s) = (state.into(), Some(reason), retry);
                Ok(Err(v))
            }
        }
    }
}
