//! Training datasets from the Hugging Face Hub (datasets.md, security work): the listing and what may be downloaded (`listing`,
//! `formats`), the cleaning and the display of untrusted text (`cells`). Everything from the Hub and the viewer is data, never
//! instructions; the download and the preview execute, import, unpickle or unpack nothing of a dataset. The rows' Rust code is compiled and
//! run later by the validator, only in the strict sandbox (datasets.md sections 1 and 8).

pub mod cells;
pub mod download;
pub mod formats;
pub mod http;
pub mod items;
pub mod listing;
pub mod parquet;
pub mod prepare;
pub mod preview;
pub mod remove;
pub mod restart;
pub mod types;
pub mod viewer;

#[cfg(test)]
mod tests_listing;
#[cfg(test)]
mod tests_move;
#[cfg(test)]
mod tests_budget;
#[cfg(test)]
mod tests_download;
#[cfg(test)]
mod tests_guarded;
#[cfg(test)]
mod tests_http;
#[cfg(test)]
mod tests_prepare;
#[cfg(test)]
mod tests_preview;
#[cfg(test)]
mod tests_remove;
#[cfg(test)]
mod tests_restart;
#[cfg(test)]
mod tests_strict;

use std::path::Path;
use std::sync::{Arc, Mutex, Weak};

use crate::local_models::hub::Hub;
use crate::local_models::download_url::DATASET_GROUP;
use crate::local_models::LocalModels;
use crate::training::Training;

use crate::local_models::hub::HubError;

pub const GB: u64 = 1024 * 1024 * 1024;
/// The path of the Hub's dataset API (U5).
pub const API_PATH: &str = "/api/datasets";
/// The converted branch as one path segment (F2, U2).
pub const PARQUET_REV: &str = "refs%2Fconvert%2Fparquet";
/// At most this many not-offered files are shown (the count is kept).
pub const MAX_NOT_OFFERED: usize = 200;
/// The README is read up to this, cut and not refused.
pub const README_CAP: usize = 64 * 1024;
/// A licence file is fetched up to this size.
pub const LICENCE_CAP: u64 = 1024 * 1024;
/// The files of one dataset: at most this many bytes in all.
pub const MAX_TOTAL: u64 = 20 * GB;
/// The card warns above this many bytes chosen.
pub const WARN_TOTAL: u64 = 2 * GB;
/// The tree: at most this many pages and entries (datasets.md section 3).
pub const MAX_PAGES: usize = 10;
pub const MAX_ENTRIES: usize = 10_000;
/// The largest file KAgent takes (datasets.md section 4).
pub const MAX_FILE: u64 = 5 * GB;

/// What a call of this feature answers instead of its result; the route maps each to its status (datasets.md section 10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// 400
    Bad(String),
    /// 404
    Missing(String),
    /// 409
    Conflict(String),
    /// 429: the text, the seconds to wait and the bucket when the header said.
    Limited { text: String, wait_s: Option<u64>, bucket: Option<String> },
    /// 502
    Upstream(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Bad(t) | Self::Missing(t) | Self::Conflict(t) | Self::Upstream(t) | Self::Limited { text: t, .. } => f.write_str(t),
        }
    }
}

impl Error {
    /// A refusal of the Hub in KAgent's own words for the dataset `repo` (never the Hub's body; never a token).
    pub fn of_hub(repo: &str, e: HubError) -> Self {
        match e {
            HubError::NotFound => Self::Missing(format!("the Hub has no dataset {repo}, or it is private (the Hub answers the same for both)")),
            HubError::Unauthorized { token_set } => Self::Conflict(gated_words(repo, token_set)),
            HubError::Limited { bucket, wait_s } => Self::Limited { text: HubError::Limited { bucket: bucket.clone(), wait_s }.to_string(), wait_s, bucket },
            other => Self::Upstream(other.to_string()),
        }
    }
}

/// The sentence of a gated or private dataset (datasets.md section 10), with the dataset's address as text.
pub fn gated_words(repo: &str, token_set: bool) -> String {
    if token_set {
        format!("the Hub refused the token for {repo}: accept the dataset's terms on the site with that account")
    } else {
        format!("{repo} is gated or private: accept its terms on {} in your browser, then paste a Hugging Face token in Settings -> Models -> Download models", dataset_url(repo))
    }
}

/// The dataset's page, built by KAgent from a checked id (the only address the page may link to).
pub fn dataset_url(repo: &str) -> String {
    format!("https://huggingface.co/datasets/{repo}")
}

/// The dataset id of what the owner typed: `author/name`, or the dataset's address on the Hub; else the sentence (the input cut and cleaned).
pub fn dataset_id(input: &str) -> Result<String, Error> {
    let t = input.trim();
    let rest = ["https://huggingface.co/datasets/", "http://huggingface.co/datasets/", "https://hf.co/datasets/", "huggingface.co/datasets/"].iter().find_map(|p| t.strip_prefix(p));
    let id = match rest {
        Some(r) => {
            let mut parts = r.split(['/', '?', '#']);
            format!("{}/{}", parts.next().unwrap_or(""), parts.next().unwrap_or(""))
        }
        None => t.to_string(),
    };
    if crate::local_models::hub::repo::valid_repo_id(&id) {
        return Ok(id);
    }
    Err(Error::Bad(format!("\"{}\" is not a dataset id (author/name)", cells::escaped(t, 100).0)))
}

/// The datasets of the Hub: the Hub client of the local models (the owner's token goes to `huggingface.co` only), the viewer's own client
/// (no token, ever), the previews in memory, the training registry the rows go to, and the downloaded items (`items.rs`).
pub struct HubDatasets {
    pub lm: Arc<LocalModels>,
    pub viewer: Hub,
    pub previews: preview::Previews,
    pub training: Arc<Training>,
    /// One writer of the items' state file at a time.
    pub(crate) write: Mutex<()>,
    /// Whether a place is protected (`code_source::protected`): the models folder of a download must not be one (a test sets its own).
    pub protected: fn(&Path) -> bool,
    /// The sandbox of the Parquet reader (a test sets a fake one).
    pub helper: parquet::Helper,
    pub caps: prepare::Caps,
}

impl HubDatasets {
    pub fn new(lm: Arc<LocalModels>, viewer: Hub, training: Arc<Training>) -> Arc<Self> {
        let helper = parquet::Helper::sandboxed(training.clone());
        Arc::new(Self { lm, viewer, previews: preview::Previews::default(), training, write: Mutex::new(()), protected: crate::training::code_source::protected, helper, caps: prepare::Caps::default() })
    }

    /// At start: the items a stop left stuck are put right (`restart.rs`), then the done hook of the downloader for the group
    /// `training-dataset` is set (as OCR sets its own): a finished file is marked in its item.
    pub fn connect(self: &Arc<Self>) {
        self.put_right();
        let me: Weak<Self> = Arc::downgrade(self);
        self.lm.set_done_hook(Arc::new(move |row| {
            if let (Some(ds), true) = (me.upgrade(), row.repo == DATASET_GROUP) {
                tokio::spawn(async move { ds.file_done(row).await });
            }
        }));
    }
}
