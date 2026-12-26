//! The types of a dataset from the Hub (datasets.md; the plan's section 3.2). What goes to the page is `camelCase`; what comes from the
//! page or is stored is also `deny_unknown_fields`. Every string in them that came from the Hub or the viewer is data, never instructions.

use serde::{Deserialize, Serialize};

/// Where the files come from: the repository's own files at the pinned commit, or the viewer's converted Parquet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    Repo,
    Parquet,
}

impl Source {
    pub fn word(self) -> &'static str {
        match self {
            Self::Repo => "repo",
            Self::Parquet => "parquet",
        }
    }
}

/// The formats KAgent reads (datasets.md section 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Format {
    Parquet,
    Jsonl,
    Json,
}

/// A file that may be downloaded: exactly one of `sha256` (an LFS file) and `blob` (a small file) is set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HubDataFile {
    pub path: String,
    pub size: u64,
    pub sha256: Option<String>,
    pub blob: Option<String>,
    pub format: Format,
    /// Only for converted files, from `<config>/<split>/<n>.parquet` (F45, F49).
    pub config: Option<String>,
    pub split: Option<String>,
}

/// A listed file that is not offered, with the first reason that applies. `path` is shown escaped and cut (it may be hostile).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotOffered {
    pub path: String,
    pub size: u64,
    pub reason: String,
}

/// The card's fields as the info call gives them (`cardData`, F24, F28): author-written, cut at 200 characters, lists at 20, cleaned.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardFacts {
    pub pretty_name: Option<String>,
    pub licence: Vec<String>,
    pub licence_name: Option<String>,
    pub licence_link: Option<String>,
    pub languages: Vec<String>,
    pub tasks: Vec<String>,
    pub size_categories: Vec<String>,
    pub tags: Vec<String>,
    /// `no`, `auto` or `manual`.
    pub gated: String,
    pub private: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SplitView {
    pub config: String,
    pub split: String,
    pub rows: Option<u64>,
    pub bytes_parquet: Option<u64>,
    pub columns: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Feature {
    pub name: String,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cell {
    pub text: String,
    pub cut: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RowsView {
    pub config: String,
    pub split: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
    pub truncated: bool,
}

/// What the viewer said: `ok`, `none` (no answer, with the reason in words) or `pending` (try again after `retryAfterS`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewerView {
    pub state: String,
    pub reason: Option<String>,
    pub retry_after_s: Option<u64>,
    pub splits: Vec<SplitView>,
    pub features: Vec<Feature>,
    /// The sizes are lower bounds (F50).
    pub partial: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceView {
    pub files: Vec<HubDataFile>,
    pub total_bytes: u64,
}

/// The README text of the commit, cut at 64 KB.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Readme {
    pub text: String,
    pub cut: bool,
}

/// The column names a row's fields come from (1 to 200 characters, no control character).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Mapping {
    pub instruction: String,
    pub solution: String,
    #[serde(default)]
    pub tests: Option<String>,
    #[serde(default)]
    pub explanation: Option<String>,
}

impl Mapping {
    /// Why a column name is refused, if one is.
    pub fn problem(&self) -> Option<String> {
        let names = [Some(&self.instruction), Some(&self.solution), self.tests.as_ref(), self.explanation.as_ref()];
        for n in names.into_iter().flatten() {
            let len = n.chars().count();
            if !(1..=200).contains(&len) || n.chars().any(char::is_control) || n.chars().any(super::cells::hidden) {
                return Some("a column name has 1 to 200 characters and no control character".into());
            }
        }
        None
    }

    /// The `(key in the row, column)` pairs, in the order of the example format.
    pub fn pairs(&self) -> Vec<(&'static str, &str)> {
        let mut out = vec![("instruction", self.instruction.as_str()), ("solution", self.solution.as_str())];
        if let Some(t) = &self.tests {
            out.push(("tests", t));
        }
        if let Some(e) = &self.explanation {
            out.push(("explanation", e));
        }
        out
    }
}

/// A preview (datasets.md section 3): what the owner sees before the click, kept 30 minutes for the download to be checked against.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub preview_id: String,
    /// The dataset's page, built by KAgent from the checked id (the only link the page shows).
    pub url: String,
    pub repo: String,
    /// The commit the info call named: every file of a repository download is fetched at it.
    pub revision: String,
    /// The gated sentence, said before anything else when the card is gated.
    pub gated_text: Option<String>,
    pub card: CardFacts,
    pub readme: Option<Readme>,
    pub viewer: ViewerView,
    pub first_rows: Option<RowsView>,
    pub rows_reason: Option<String>,
    pub repo_files: SourceView,
    pub parquet_files: Option<SourceView>,
    pub not_offered: Vec<NotOffered>,
    pub not_offered_count: u32,
    /// The tree had more than 10 pages or 10 000 entries: the rest is not listed.
    pub listing_cut: bool,
    pub mapping_guess: Mapping,
    pub free_bytes: Option<u64>,
    pub models_dir: String,
    pub viewer_calls: u32,
}
