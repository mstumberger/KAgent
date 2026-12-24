//! An item left `preparing` or `downloading` when the daemon stopped is put right at start (datasets.md section 9, security work): a
//! preparation cut off becomes `needsPrepare` and its partial rows files go (only inside the item's folder as made, no link followed); a
//! download whose files are all in place becomes `needsPrepare`; one with a file whose download row is gone becomes `failed` with a sentence,
//! so Remove and Prepare work again. The reader's leftover work folders (`<data>/training/work/ds-*`) go too.

use std::path::{Path, PathBuf};

use super::download::rows_name;
use super::items::{FileKind, HubItem, ItemState};
use super::remove::real_folders;
use super::HubDatasets;

pub const INTERRUPTED: &str = "the preparation was cut off when KAgent stopped: press Prepare";
pub const ALL_THERE: &str = "every file was downloaded when KAgent stopped: press Prepare to make the rows";
pub const ROW_GONE: &str = "the download of a file was lost when KAgent stopped: remove the dataset and download it again";

impl HubDatasets {
    /// At start, before the done hook is set: every stuck item is made usable again.
    pub(crate) fn put_right(&self) {
        let rows = self.lm.download_rows();
        let mut cut_off = Vec::new();
        let _ = self.change(|items| {
            for i in items.iter_mut() {
                let lost = i.files.iter().any(|f| !f.done && !rows.iter().any(|r| r.id == f.download_id));
                match i.state {
                    ItemState::Preparing => {
                        (i.state, i.error) = (ItemState::NeedsPrepare, Some(INTERRUPTED.into()));
                        cut_off.push(i.clone());
                    }
                    ItemState::Downloading if i.files.iter().all(|f| f.done) => (i.state, i.error) = (ItemState::NeedsPrepare, Some(ALL_THERE.into())),
                    ItemState::Downloading if lost => (i.state, i.error) = (ItemState::Failed, Some(ROW_GONE.into())),
                    _ => {}
                }
            }
        });
        for item in &cut_off {
            remove_parts(item);
        }
        self.sweep_work();
    }

    /// The Parquet reader's work folders an earlier run left: real folders named `ds-*` of `<data>/training/work` (a link is left alone).
    fn sweep_work(&self) {
        let Ok(rd) = std::fs::read_dir(self.training.store.root.join("work")) else { return };
        for e in rd.flatten() {
            let ours = e.file_name().to_string_lossy().starts_with("ds-");
            if ours && std::fs::symlink_metadata(e.path()).is_ok_and(|m| m.file_type().is_dir()) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
}

/// The partial rows files of `item` (`rows/<name>.jsonl.part`), only when the item's folder is still the one made at start and every folder on
/// the way is real; a link is removed as a link, never followed.
fn remove_parts(item: &HubItem) {
    let top = PathBuf::from(&item.folder);
    if !std::fs::canonicalize(&top).is_ok_and(|c| c == top) {
        return;
    }
    for f in item.files.iter().filter(|f| f.kind == FileKind::Data) {
        let rel = format!("{}.part", rows_name(&f.path));
        let rel = Path::new(&rel);
        let p = top.join(rel);
        if real_folders(&top, rel) && std::fs::symlink_metadata(&p).is_ok_and(|m| !m.file_type().is_dir()) {
            let _ = std::fs::remove_file(&p);
        }
    }
}
