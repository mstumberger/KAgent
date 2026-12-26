//! The downloaded datasets (datasets.md section 9): the state file `<data>/training/hub-datasets.json` (`{schemaVersion: 1, items}`, written
//! whole to a temporary name and renamed), each item's manifest `kagent-dataset.json` (every relative path KAgent writes in the item's folder:
//! the only list Remove deletes from), and the view of the items with their downloads.

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::types::{Mapping, Source};
use super::{Error, HubDatasets};
use crate::local_models::download::DownloadRow;

pub const MANIFEST: &str = "kagent-dataset.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemState {
    Downloading,
    Preparing,
    NeedsPrepare,
    Ready,
    Failed,
    Cancelled,
}

/// What a downloaded file is: a data file (under `raw/`), the card or a licence file (copied beside the rows, under `rows/`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FileKind {
    Data,
    Card,
    Licence,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ItemFile {
    /// The path in the repository (or the converted branch).
    pub path: String,
    /// Where it is written, relative to the item's folder.
    pub rel: String,
    pub kind: FileKind,
    pub size: u64,
    pub sha256: Option<String>,
    pub blob: Option<String>,
    pub download_id: String,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HubItem {
    pub key: String,
    pub repo: String,
    /// The commit the preview resolved.
    pub revision: String,
    pub source: Source,
    /// The item's folder as it was made (canonical): Remove deletes nothing when it is not this folder any more.
    pub folder: String,
    pub files: Vec<ItemFile>,
    pub mapping: Mapping,
    pub card_licence: Vec<String>,
    /// The owner's statement of the licence (the registry's rule 1).
    pub licence: Option<String>,
    pub state: ItemState,
    pub error: Option<String>,
    pub rows: Option<u32>,
    pub dropped: Option<u32>,
    pub dataset_id: Option<String>,
    /// A word on a ready item: "stopped at <n> rows (enough for any run)".
    #[serde(default)]
    pub note: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StateFile {
    schema_version: u32,
    items: Vec<HubItem>,
}

/// The manifest of an item's folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub schema_version: u32,
    /// Files KAgent writes, relative to the item's folder.
    pub paths: Vec<String>,
    /// Folders KAgent makes, relative to the item's folder.
    pub folders: Vec<String>,
}

/// Whether `rel` is a plain relative path: normal parts only, no `..`, not absolute, not empty.
pub fn plain_rel(rel: &str) -> bool {
    let p = Path::new(rel);
    !rel.is_empty() && !p.is_absolute() && p.components().all(|c| matches!(c, Component::Normal(_)))
}

/// Write the manifest into `folder`: a new file (`create_new` is O_EXCL: never over a name that is there, never through a link), 0600.
pub fn write_manifest(folder: &Path, m: &Manifest) -> std::io::Result<()> {
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(folder.join(MANIFEST))?;
    f.write_all(serde_json::to_string_pretty(m).unwrap_or_default().as_bytes())?;
    f.sync_all()
}

pub fn read_manifest(folder: &Path) -> Option<Manifest> {
    let meta = std::fs::symlink_metadata(folder.join(MANIFEST)).ok()?;
    if !meta.is_file() || meta.len() > 4 * 1024 * 1024 {
        return None;
    }
    serde_json::from_str(&std::fs::read_to_string(folder.join(MANIFEST)).ok()?).ok().filter(|m: &Manifest| m.schema_version == 1)
}

impl HubDatasets {
    fn state_file(&self) -> std::path::PathBuf {
        self.training.store.root.join("hub-datasets.json")
    }

    /// The items as the state file holds them (none when it does not read).
    pub fn items(&self) -> Vec<HubItem> {
        std::fs::read_to_string(self.state_file()).ok().and_then(|t| serde_json::from_str::<StateFile>(&t).ok()).filter(|s| s.schema_version == 1).map(|s| s.items).unwrap_or_default()
    }

    pub fn item(&self, key: &str) -> Option<HubItem> {
        self.items().into_iter().find(|i| i.key == key)
    }

    /// Change the items under the one lock, and write them.
    pub fn change<T>(&self, f: impl FnOnce(&mut Vec<HubItem>) -> T) -> Result<T, Error> {
        let _one = self.write.lock().unwrap_or_else(|e| e.into_inner());
        let mut items = self.items();
        let out = f(&mut items);
        let text = serde_json::to_string_pretty(&StateFile { schema_version: 1, items }).unwrap_or_default();
        crate::training::store::write_atomic(&self.state_file(), &text).map_err(|e| Error::Upstream(format!("the list of downloaded datasets could not be saved ({e})")))?;
        Ok(out)
    }

    /// One item with its files' downloads: `doneBytes` and the row's state; a failed row makes the item `failed` with the row's words while it
    /// is downloading (Resume of that file continues it).
    pub fn item_view(item: &HubItem, rows: &[DownloadRow]) -> Value {
        let mut state = item.state;
        let mut error = item.error.clone();
        let files: Vec<Value> = item
            .files
            .iter()
            .map(|f| {
                let row = rows.iter().find(|r| r.id == f.download_id);
                if let (ItemState::Downloading, Some(r)) = (item.state, row) {
                    if r.state == crate::local_models::download::DlState::Failed {
                        state = ItemState::Failed;
                        error = error.clone().or_else(|| r.error.clone());
                    }
                }
                let done_bytes = if f.done { f.size } else { row.map_or(0, |r| r.done_bytes) };
                let file_state = if f.done { json!("done") } else { row.map_or(json!("gone"), |r| json!(r.state)) };
                json!({"path": f.path, "kind": f.kind, "size": f.size, "doneBytes": done_bytes, "state": file_state, "downloadId": f.download_id})
            })
            .collect();
        let mut v = serde_json::to_value(item).unwrap_or_default();
        v["files"] = json!(files);
        v["state"] = json!(state);
        v["error"] = json!(error);
        v
    }
}
