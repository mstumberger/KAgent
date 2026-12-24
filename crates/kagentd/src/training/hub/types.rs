//! The types of a dataset from the Hub (datasets.md; the plan's section 3.2). What goes to the page is `camelCase`; what comes from the
//! page or is stored is also `deny_unknown_fields`. Every string in them that came from the Hub or the viewer is data, never instructions.

use serde::{Deserialize, Serialize};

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
