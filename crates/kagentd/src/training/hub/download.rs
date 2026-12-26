//! The download of a dataset by the owner's click (datasets.md sections 4, 5 and 9, security work): the body checked again on the server
//! against the preview, the listing fetched again and compared, the models folder asked, the item's folder made new below
//! `<root>/kagent/datasets/` through the guard (no link on the way), the manifest written first, then the item, then one download row per file
//! through the downloader. The done hook marks the files; the last one starts the preparation.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use chrono::Utc;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::formats::{self, gb, shown_path};
use super::items::{write_manifest, FileKind, HubItem, ItemFile, ItemState, Manifest};
use super::listing::{self, TreeEntry};
use super::types::{HubDataFile, Mapping, Preview, Source};
use super::{Error, HubDatasets, GB, MAX_TOTAL, PARQUET_REV};
use crate::local_models::download::{download_id, MB};
use crate::local_models::download_url::{DatasetClick, PinnedFile, DATASET_GROUP};
use crate::local_models::hub::client::urlencode;
use crate::training::dataset_rows::MAX_FILES;

/// `POST /api/training/hub/datasets`: exactly these keys (`deny_unknown_fields`).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DownloadReq {
    pub preview_id: String,
    pub source: Source,
    pub files: Vec<String>,
    pub mapping: Mapping,
    pub licence_read: bool,
    #[serde(default)]
    pub licence: Option<String>,
}

/// What a start needs besides the data files: the card and a licence file of the commit, each with its checksum.
struct Extra {
    path: String,
    kind: FileKind,
    size: u64,
    sha256: Option<String>,
    blob: Option<String>,
}

/// A path the page sent, as an error shows it (it is the page's, so untrusted too).
fn said(path: &str) -> String {
    shown_path(path)
}

/// The rows file a data file becomes: `rows/<path with / replaced by __>.jsonl`.
pub fn rows_name(path: &str) -> String {
    let flat = path.replace('/', "__");
    let stem = flat.rsplit_once('.').map_or(flat.as_str(), |(s, _)| s).to_string();
    format!("rows/{stem}.jsonl")
}

/// The checks of the body against the preview (section 4): the files chosen are offered files of that source, 1 to 64, none twice, at most
/// 20 GB in all. The filter is refused here, not only hidden on the page.
pub fn chosen(p: &Preview, req: &DownloadReq) -> Result<Vec<HubDataFile>, Error> {
    if !req.licence_read {
        return Err(Error::Bad("tick that you have read the licence".into()));
    }
    if let Some(why) = req.mapping.problem() {
        return Err(Error::Bad(why));
    }
    let view = match req.source {
        Source::Repo => &p.repo_files,
        Source::Parquet => p.parquet_files.as_ref().ok_or_else(|| Error::Bad("this dataset has no converted Parquet to download".into()))?,
    };
    if req.files.is_empty() || req.files.len() > MAX_FILES {
        return Err(Error::Bad(format!("choose 1 to {MAX_FILES} files")));
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for path in &req.files {
        if !seen.insert(path.as_str()) {
            return Err(Error::Bad(format!("{} is chosen twice", said(path))));
        }
        // Checked again here, not only at the listing: a name that could leave the item's folder is never written.
        if formats::dest_rel(path).is_none() {
            return Err(Error::Bad(format!("{} is not offered: {}", said(path), formats::NOT_A_NAME)));
        }
        match view.files.iter().find(|f| f.path == *path) {
            Some(f) => out.push(f.clone()),
            None => {
                let shown = said(path);
                return Err(match p.not_offered.iter().find(|n| n.path == shown) {
                    Some(n) => Error::Bad(format!("{shown} is not offered: {}", n.reason)),
                    None => Error::Bad(format!("{shown} is not in the listing")),
                });
            }
        }
    }
    // Two files must not become one rows file (`a/b.jsonl` and `a__b.jsonl`, or `x.json` and `x.jsonl`): the second would overwrite the first.
    let mut names: std::collections::HashMap<String, &str> = std::collections::HashMap::new();
    for f in &out {
        if let Some(first) = names.insert(rows_name(&f.path), &f.path) {
            return Err(Error::Bad(format!("{} and {} would be prepared into the same rows file: choose one of them", said(first), said(&f.path))));
        }
    }
    let total: u64 = out.iter().map(|f| f.size).sum();
    if total > MAX_TOTAL {
        return Err(Error::Bad(format!("the files chosen are {} GB: KAgent takes at most 20 GB for one dataset", gb(total))));
    }
    Ok(out)
}

/// Whether the listing now holds `f` with the same size and hash.
fn same(f: &HubDataFile, now: &[TreeEntry]) -> bool {
    now.iter().any(|e| {
        let checked = formats::classify(e).ok();
        e.path == f.path && checked.is_some_and(|c| c.size == f.size && c.sha256 == f.sha256 && c.blob == f.blob)
    })
}

/// The card and a licence file of the commit's tree, with their checksums (section 6); a file without one is not fetched.
fn extras(tree: &[TreeEntry]) -> Vec<Extra> {
    let sum = |e: &TreeEntry| {
        let sha = e.sha256.clone().filter(|s| e.lfs && crate::local_models::blob::is_hex(s, 64));
        let blob = e.blob.clone().filter(|b| !e.lfs && (crate::local_models::blob::is_hex(b, 40) || crate::local_models::blob::is_hex(b, 64)));
        (sha.is_some() || blob.is_some()).then_some((sha, blob))
    };
    let mut out = Vec::new();
    if let Some(e) = tree.iter().find(|e| e.path == "README.md" && e.size <= super::LICENCE_CAP && !e.size_disagrees) {
        if let Some((sha256, blob)) = sum(e) {
            out.push(Extra { path: e.path.clone(), kind: FileKind::Card, size: e.size, sha256, blob });
        }
    }
    let mut licences: Vec<&TreeEntry> = tree.iter().filter(|e| formats::licence_file(&e.path, e.size) && !e.size_disagrees).collect();
    licences.sort_by(|a, b| a.path.cmp(&b.path));
    if let Some(e) = licences.into_iter().find(|e| sum(e).is_some()) {
        let (sha256, blob) = sum(e).unwrap_or_default();
        out.push(Extra { path: e.path.clone(), kind: FileKind::Licence, size: e.size, sha256, blob });
    }
    out
}

/// The words of a refusal of the downloader.
pub(crate) fn words(e: &crate::local_models::pull::Refusal) -> &str {
    use crate::local_models::pull::Refusal::*;
    match e {
        Invalid(t) | Conflict(t) | Missing(t) | Upstream(t) => t,
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

impl HubDatasets {
    /// The resolver address of `path` at `rev` (each part percent-encoded).
    fn resolver(&self, repo: &str, rev: &str, path: &str) -> String {
        let parts: Vec<String> = path.split('/').map(urlencode).collect();
        format!("{}/datasets/{repo}/resolve/{rev}/{}", self.lm.hub.base, parts.join("/"))
    }

    /// The owner's click on Download: every check before anything is written, then the folder, the manifest, the item and the rows.
    pub async fn start_files(self: &Arc<Self>, click: DatasetClick, req: DownloadReq) -> Result<HubItem, Error> {
        if let Some(why) = self.lm.models_busy() {
            return Err(Error::Conflict(why));
        }
        let p = self.previews.get(&req.preview_id).ok_or_else(|| Error::Missing("this preview has expired: look at it again".into()))?;
        let files = chosen(&p, &req)?;
        let root = self.lm.models_root_to_write().map_err(|u| Error::Conflict(u.to_string()))?;
        if (self.protected)(root.real()) || (self.protected)(root.path()) {
            return Err(Error::Conflict(format!("the models folder {} is a protected place: datasets are not put there", root.path().display())));
        }
        // The listing again, at the same revision: every chosen file as it was shown (section 3).
        let hub = &self.lm.hub;
        let (rev, commit_tree) = match req.source {
            Source::Repo => (p.revision.clone(), listing::tree(hub, &p.repo, &p.revision).await?.0),
            Source::Parquet => (PARQUET_REV.to_string(), listing::tree(hub, &p.repo, &p.revision).await?.0),
        };
        let now = if req.source == Source::Parquet { listing::tree(hub, &p.repo, PARQUET_REV).await?.0 } else { commit_tree.clone() };
        if let Some(f) = files.iter().find(|f| !same(f, &now)) {
            return Err(Error::Conflict(format!("the dataset changed on the Hub since you looked at it ({}): look at it again", shown_path(&f.path))));
        }
        let extra = extras(&commit_tree);
        let mut paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
        paths.sort();
        let rev12 = match req.source {
            Source::Repo => p.revision[..12].to_string(),
            Source::Parquet => {
                let listing: String = files.iter().map(|f| format!("{} {} {}\n", f.path, f.size, f.sha256.clone().unwrap_or_default())).collect();
                hex(&Sha256::digest(listing.as_bytes()))[..12].to_string()
            }
        };
        let key = format!("hd-{}", &hex(&Sha256::digest(format!("{}\0{}\0{}\0{}", p.repo, p.revision, req.source.word(), paths.join("\0")).as_bytes()))[..8]);
        if self.item(&key).is_some() {
            return Err(Error::Conflict("this dataset is already downloaded: remove it first".into()));
        }
        let (author, name) = p.repo.split_once('/').ok_or_else(|| Error::Bad("not a dataset id".into()))?;
        let rel = PathBuf::from("datasets").join(author).join(name).join(format!("{rev12}-{}", req.source.word()));
        let planned = root.real().join("kagent").join(&rel);
        if std::fs::symlink_metadata(&planned).is_ok() {
            return Err(Error::Conflict("this dataset is already downloaded: remove it first".into()));
        }
        let bytes: u64 = files.iter().map(|f| f.size).sum::<u64>() + extra.iter().map(|e| e.size).sum::<u64>();
        let need = bytes + bytes / 10 + GB;
        if let Some(free) = self.lm.models_free_mb().await {
            if free * MB < need {
                return Err(Error::Conflict(format!("not enough disk space: {free} MB are free in {} and {} MB are needed", root.path().display(), need.div_ceil(MB))));
            }
        }
        // The plan of every file, then the folders, made through the guard one level at a time from the root (no link on the way).
        let mut item_files: Vec<ItemFile> = files
            .iter()
            .map(|f| {
                let rel_dest = format!("raw/{}", f.path);
                ItemFile { path: f.path.clone(), rel: rel_dest, kind: FileKind::Data, size: f.size, sha256: f.sha256.clone(), blob: f.blob.clone(), download_id: String::new(), done: false }
            })
            .collect();
        for e in &extra {
            item_files.push(ItemFile { path: e.path.clone(), rel: format!("rows/{}", e.path), kind: e.kind, size: e.size, sha256: e.sha256.clone(), blob: e.blob.clone(), download_id: String::new(), done: false });
        }
        let mut folders: Vec<String> = vec!["raw".into(), "rows".into()];
        for f in &files {
            let mut at = PathBuf::from("raw");
            let parts: Vec<&str> = f.path.split('/').collect();
            for part in &parts[..parts.len() - 1] {
                at.push(part);
                let s = at.display().to_string();
                if !folders.contains(&s) {
                    folders.push(s);
                }
            }
        }
        let mut manifest_paths = vec![super::items::MANIFEST.to_string()];
        for f in &item_files {
            manifest_paths.push(f.rel.clone());
            manifest_paths.push(format!("{}.part", f.rel));
        }
        for f in &files {
            let out = rows_name(&f.path);
            manifest_paths.push(format!("{out}.part"));
            manifest_paths.push(out);
        }
        // Asked again right before the first write: a Move may have started during the calls to the Hub.
        if let Some(why) = self.lm.models_busy() {
            return Err(Error::Conflict(why));
        }
        let link = |e: kagent_core::models_folder::Refused| Error::Conflict(format!("{e}: nothing is written there"));
        let folder = root.own(&rel).map_err(link)?;
        for f in &folders {
            root.own(&rel.join(f)).map_err(link)?;
        }
        write_manifest(&folder, &Manifest { schema_version: 1, paths: manifest_paths, folders }).map_err(|e| Error::Conflict(format!("the manifest of {} could not be written ({e}): nothing is downloaded", folder.display())))?;
        let tag = format!("{}@{rev12}", p.repo);
        for f in item_files.iter_mut() {
            f.download_id = download_id(DATASET_GROUP, &format!("{tag}/{}", f.rel));
        }
        let item = HubItem {
            key: key.clone(),
            repo: p.repo.clone(),
            revision: p.revision.clone(),
            source: req.source,
            folder: folder.display().to_string(),
            files: item_files.clone(),
            mapping: req.mapping.clone(),
            card_licence: p.card.licence.clone(),
            licence: req.licence.clone(),
            state: ItemState::Downloading,
            error: None,
            rows: None,
            dropped: None,
            dataset_id: None,
            note: None,
            created_at: Utc::now(),
        };
        self.change(|items| items.push(item.clone()))?;
        for f in &item_files {
            let rev_of = if f.kind == FileKind::Data { rev.as_str() } else { p.revision.as_str() };
            let url = self.resolver(&p.repo, rev_of, &f.path);
            let file = format!("{tag}/{}", f.rel);
            let dest = folder.join(&f.rel);
            let pinned = PinnedFile { file: &file, url: &url, dest, size: f.size, sha256: f.sha256.as_deref(), blob: f.blob.as_deref() };
            if let Err(e) = self.lm.start_dataset_download(&click, pinned).await {
                let why = format!("{} could not be queued ({})", shown_path(&f.path), words(&e));
                self.cancel_rows(&item);
                self.change(|items| {
                    if let Some(i) = items.iter_mut().find(|i| i.key == key) {
                        (i.state, i.error) = (ItemState::Failed, Some(why.clone()));
                    }
                })?;
                return Err(Error::Conflict(why));
            }
        }
        Ok(item)
    }

    /// Cancel every download row of an item that is still in the list (a missing one is fine).
    pub fn cancel_rows(&self, item: &HubItem) {
        for f in item.files.iter().filter(|f| !f.done && !f.download_id.is_empty()) {
            let _ = self.lm.cancel_download(&f.download_id);
        }
    }

    /// `POST .../datasets/{key}/cancel`: every row stopped and its part file removed; the item `cancelled`. Refused during a Move or a
    /// migration (it removes part files in the models folder): no download runs then (a Move starts only when no row is going or waiting, and
    /// the transfer refuses during it), so the refusal leaves nothing running.
    pub fn cancel(&self, key: &str) -> Result<(), Error> {
        if let Some(why) = self.lm.models_busy() {
            return Err(Error::Conflict(why));
        }
        let item = self.item(key).ok_or_else(|| Error::Missing(format!("no downloaded dataset {key}")))?;
        if item.state == ItemState::Preparing {
            return Err(Error::Conflict("the rows are being prepared: wait until that ends".into()));
        }
        self.cancel_rows(&item);
        self.change(|items| {
            if let Some(i) = items.iter_mut().find(|i| i.key == key) {
                i.state = ItemState::Cancelled;
            }
        })
    }

    /// The done hook: a file of an item is in place and checked. The last one starts the preparation.
    pub(crate) async fn file_done(self: &Arc<Self>, row: crate::local_models::download::DownloadRow) {
        let all = self.change(|items| {
            let item = items.iter_mut().find(|i| i.files.iter().any(|f| f.download_id == row.id))?;
            if let Some(f) = item.files.iter_mut().find(|f| f.download_id == row.id) {
                f.done = true;
            }
            let all = item.state == ItemState::Downloading && item.files.iter().all(|f| f.done);
            // The lock of the preparation is taken here, under the state file's lock (as `prepare` takes it).
            if all {
                (item.state, item.error) = (ItemState::Preparing, None);
            }
            all.then(|| item.key.clone())
        });
        if let Ok(Some(key)) = all {
            self.after_download(&key).await;
        }
    }
}
