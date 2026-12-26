//! The dataset viewer (datasets.md section 3, step 4; facts F46 to F52): validity, splits, sizes, features, the converted Parquet list and
//! the first rows, each answer read up to 2 MB through the viewer's own client (no token, ever). A 401, 404, 422, 500 or 501 makes the
//! viewer's state `none` with the reason in KAgent's words, a 503 `pending` with its wait; nothing is retried by itself, and a viewer
//! failure never fails the preview. Everything it answers is untrusted data. The shapes are from documentation, not recorded.

use serde_json::Value;

use super::cells::{clean_cut, escaped};
use super::types::{Cell, Feature, RowsView, SplitView, ViewerView};
use crate::local_models::hub::client::{urlencode, VIEWER_CAP};
use crate::local_models::hub::{Hub, HubError};

/// At most this many viewer calls for one preview (U10).
pub const MAX_CALLS: usize = 7;
/// What the preview shows of the first rows.
pub const SHOWN_ROWS: usize = 5;
pub const SHOWN_COLUMNS: usize = 20;
pub const SHOWN_CHARS: usize = 2000;
/// Bounds of the lists read from the viewer.
const MAX_SPLITS: usize = 100;
const MAX_FEATURES: usize = 200;
const MAX_PARQUET: usize = 1000;

/// A file of the viewer's converted Parquet list (F49): its path in the converted branch and its size. Its `url` is never used: KAgent
/// builds the resolver address itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Converted {
    pub path: String,
    pub size: u64,
}

/// What the viewer gave for one preview.
#[derive(Debug, Clone)]
pub struct Look {
    pub view: ViewerView,
    pub rows: Option<RowsView>,
    /// Why there are no first rows, when the viewer answered otherwise.
    pub rows_reason: Option<String>,
    pub converted: Vec<Converted>,
    pub calls: usize,
}

/// A refusal of the viewer in words: `(state, reason, retry after)`.
pub fn refusal_words(e: &HubError) -> (&'static str, String, Option<u64>) {
    match e {
        HubError::Busy { retry_after_s } => ("pending", "the viewer has not prepared this dataset yet: try again later".into(), *retry_after_s),
        HubError::Limited { wait_s, .. } => ("pending", e.to_string(), *wait_s),
        HubError::Unauthorized { .. } => ("none", "the viewer has no answer without a token (a gated, private or missing dataset); the files are listed below".into(), None),
        HubError::NotFound => ("none", "the viewer has no answer for this dataset; the files are listed below".into(), None),
        HubError::Status(501) => ("none", "the viewer cannot show this dataset (no data files it reads); the files are listed below".into(), None),
        HubError::Status(500) => ("none", "the viewer could not read this dataset; the files are listed below".into(), None),
        HubError::TooLarge(_) => ("none", "the viewer's answer is larger than 2 MB: it is not read".into(), None),
        HubError::Status(c) => ("none", format!("the viewer answered {c}; the files are listed below"), None),
        other => ("none", format!("the viewer could not be asked: {other}"), None),
    }
}

/// The viewer's client and the calls of one preview, counted.
pub struct Viewer<'a> {
    pub client: &'a Hub,
    pub repo: &'a str,
    pub calls: usize,
}

impl Viewer<'_> {
    async fn get(&mut self, endpoint: &str, params: &[(&str, &str)]) -> Result<Value, HubError> {
        if self.calls >= MAX_CALLS {
            return Err(HubError::Net("the preview asked the viewer enough".into()));
        }
        self.calls += 1;
        let mut url = format!("{}/{endpoint}?dataset={}", self.client.base, urlencode(self.repo));
        for (k, v) in params {
            url.push_str(&format!("&{k}={}", urlencode(v)));
        }
        self.client.get_json_capped(&url, VIEWER_CAP).await.map(|j| j.value)
    }

    /// The first rows of one split (F52), as the preview shows them.
    pub async fn first_rows(&mut self, config: &str, split: &str) -> Result<RowsView, HubError> {
        let v = self.get("first-rows", &[("config", config), ("split", split)]).await?;
        Ok(rows_view(config, split, &v))
    }

    /// The six calls of a preview, in order; the first refusal ends the viewer's part (the files are still listed).
    pub async fn look(&mut self) -> Look {
        let none = |state: &str, reason: String, retry: Option<u64>| ViewerView { state: state.into(), reason: Some(reason), retry_after_s: retry, splits: Vec::new(), features: Vec::new(), partial: false };
        let mut out = Look { view: none("ok", String::new(), None), rows: None, rows_reason: None, converted: Vec::new(), calls: 0 };
        out.view.reason = None;
        let fail = |out: &mut Look, e: &HubError| {
            let (state, reason, retry) = refusal_words(e);
            out.view.state = state.into();
            out.view.reason = Some(reason);
            out.view.retry_after_s = retry;
        };
        match self.get("is-valid", &[]).await {
            Ok(v) if v.get("preview").and_then(Value::as_bool) == Some(false) && v.get("viewer").and_then(Value::as_bool) == Some(false) => {
                out.view = none("none", "the viewer cannot show this dataset; the files are listed below".into(), None);
                out.calls = self.calls;
                return out;
            }
            Ok(_) => {}
            Err(e) => {
                fail(&mut out, &e);
                out.calls = self.calls;
                return out;
            }
        }
        match self.get("splits", &[]).await {
            Ok(v) => out.view.splits = splits(&v),
            Err(e) => {
                fail(&mut out, &e);
                out.calls = self.calls;
                return out;
            }
        }
        if let Ok(v) = self.get("size", &[]).await {
            out.view.partial = v.get("partial").and_then(Value::as_bool).unwrap_or(false);
            sizes(&mut out.view.splits, &v);
        }
        let first = out.view.splits.first().map(|s| s.config.clone());
        if let Some(config) = &first {
            if let Ok(v) = self.get("info", &[("config", config)]).await {
                out.view.features = features(v.get("dataset_info").and_then(|i| i.get("features")));
            }
        }
        if let Ok(v) = self.get("parquet", &[]).await {
            out.converted = converted(&v);
        }
        // The first split of the first config, or `train` of that config when it has one.
        let pick = first.and_then(|c| out.view.splits.iter().filter(|s| s.config == c).find(|s| s.split == "train").or_else(|| out.view.splits.first()).cloned());
        if let Some(s) = pick {
            match self.first_rows(&s.config, &s.split).await {
                Ok(r) => {
                    if out.view.features.is_empty() {
                        out.view.features = r.columns.iter().map(|c| Feature { name: c.clone(), kind: String::new() }).collect();
                    }
                    out.rows = Some(r);
                }
                Err(e) => out.rows_reason = Some(refusal_words(&e).1),
            }
        }
        out.calls = self.calls;
        out
    }
}

fn text(v: Option<&Value>, max: usize) -> Option<String> {
    v.and_then(Value::as_str).map(|s| clean_cut(s, max))
}

/// `/splits` (F48): config and split of each, cleaned and cut.
pub fn splits(v: &Value) -> Vec<SplitView> {
    let items = v.get("splits").and_then(Value::as_array).cloned().unwrap_or_default();
    items
        .iter()
        .filter_map(|s| Some(SplitView { config: text(s.get("config"), 200)?, split: text(s.get("split"), 200)?, rows: None, bytes_parquet: None, columns: None }))
        .take(MAX_SPLITS)
        .collect()
}

/// `/size` (F50): rows, Parquet bytes and columns of each split that `/splits` named.
pub fn sizes(splits: &mut [SplitView], v: &Value) {
    let items = v.get("size").and_then(|s| s.get("splits")).and_then(Value::as_array).cloned().unwrap_or_default();
    for s in splits.iter_mut() {
        let Some(found) = items.iter().find(|i| text(i.get("config"), 200).as_deref() == Some(&s.config) && text(i.get("split"), 200).as_deref() == Some(&s.split)) else { continue };
        s.rows = found.get("num_rows").and_then(Value::as_u64);
        s.bytes_parquet = found.get("num_bytes_parquet_files").and_then(Value::as_u64);
        s.columns = found.get("num_columns").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok());
    }
}

/// The kind of a feature as text: `dtype`, else `_type`, else compact JSON; cut at 60.
fn kind(v: &Value) -> String {
    let raw = v.get("dtype").and_then(Value::as_str).or_else(|| v.get("_type").and_then(Value::as_str)).map(str::to_string).unwrap_or_else(|| v.to_string());
    clean_cut(&raw, 60)
}

/// Features as `/info` gives them (a map of name to type) or as `/first-rows` gives them (a list of `{name, type}`).
pub fn features(v: Option<&Value>) -> Vec<Feature> {
    match v {
        Some(Value::Object(map)) => map.iter().take(MAX_FEATURES).map(|(n, t)| Feature { name: clean_cut(n, 200), kind: kind(t) }).collect(),
        Some(Value::Array(items)) => items.iter().filter_map(|f| Some(Feature { name: text(f.get("name"), 200)?, kind: f.get("type").map(kind).unwrap_or_default() })).take(MAX_FEATURES).collect(),
        _ => Vec::new(),
    }
}

/// `/parquet` (F49): `<config>/<split>/<filename>` and the size of each file.
pub fn converted(v: &Value) -> Vec<Converted> {
    let items = v.get("parquet_files").and_then(Value::as_array).cloned().unwrap_or_default();
    items
        .iter()
        .filter_map(|f| {
            let part = |k: &str| f.get(k).and_then(Value::as_str);
            Some(Converted { path: format!("{}/{}/{}", part("config")?, part("split")?, part("filename")?), size: f.get("size").and_then(Value::as_u64)? })
        })
        .take(MAX_PARQUET)
        .collect()
}

/// One cell as the preview shows it: a string as it is, anything else as compact JSON; hidden characters escaped; cut at 2000 characters.
pub fn cell(v: &Value) -> Cell {
    let raw = match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    let (text, cut) = escaped(&raw, SHOWN_CHARS);
    Cell { text, cut }
}

/// `/first-rows` (F52) as the preview shows it: at most 5 rows of 20 columns; the column names cut and escaped.
pub fn rows_view(config: &str, split: &str, v: &Value) -> RowsView {
    let names: Vec<String> = match v.get("features").and_then(Value::as_array) {
        Some(items) => items.iter().filter_map(|f| f.get("name").and_then(Value::as_str).map(str::to_string)).collect(),
        None => Vec::new(),
    };
    let all_rows = v.get("rows").and_then(Value::as_array).cloned().unwrap_or_default();
    let shown: Vec<&String> = names.iter().take(SHOWN_COLUMNS).collect();
    let rows = all_rows
        .iter()
        .take(SHOWN_ROWS)
        .map(|r| {
            let row = r.get("row").unwrap_or(&Value::Null);
            shown.iter().map(|n| cell(row.get(n.as_str()).unwrap_or(&Value::Null))).collect()
        })
        .collect();
    let truncated = v.get("truncated").and_then(Value::as_bool).unwrap_or(false) || all_rows.len() > SHOWN_ROWS || names.len() > SHOWN_COLUMNS;
    RowsView { config: clean_cut(config, 200), split: clean_cut(split, 200), columns: shown.iter().map(|n| escaped(n, 200).0).collect(), rows, truncated }
}
