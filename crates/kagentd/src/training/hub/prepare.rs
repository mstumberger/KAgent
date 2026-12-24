//! The rows of a downloaded dataset (datasets.md section 7, security work): every data file of the item read with bounds (JSON Lines and JSON
//! in the daemon with the registry's bounded reader, Parquet through the sandboxed reader of `parquet.rs`), the mapped columns written as
//! `rows/<path with / replaced by __>.jsonl` with the registry's field names, every string cleaned, then the registry's own inspection. What a
//! dataset holds is data: nothing of it is executed here and nothing of it reaches a prompt; the validator later compiles and runs the rows'
//! Rust code, only in the strict sandbox (datasets.md section 8).

use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Map, Value};

use super::cells::clean_text;
use super::download::rows_name;
use super::items::{FileKind, HubItem, ItemState};
use super::types::{Format, Mapping};
use super::{formats, Error, HubDatasets};
use crate::training::dataset_rows::{each_object_in, MAX_LINE, MAX_LINES};
use crate::training::datasets::HubOrigin;

/// The bounds of a preparation: rows in all, bytes written in all (tests lower them).
#[derive(Debug, Clone, Copy)]
pub struct Caps {
    pub rows: usize,
    pub bytes: u64,
}

impl Default for Caps {
    fn default() -> Self {
        Self { rows: MAX_LINES, bytes: super::GB }
    }
}

/// What the files gave: rows written, rows dropped, and whether a budget stopped it (and which).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Tally {
    pub written: u64,
    pub dropped: u64,
    pub bytes: u64,
    pub stopped: bool,
    /// The budget that stopped it, in words: `ROW_BUDGET` or `BYTE_BUDGET`.
    pub cut: Option<&'static str>,
}

pub const ROW_BUDGET: &str = "the row budget";
pub const BYTE_BUDGET: &str = "the byte budget";

impl Tally {
    /// Stopped by `budget` (the first budget reached is the one said).
    pub fn stop(&mut self, budget: &'static str) {
        self.stopped = true;
        self.cut.get_or_insert(budget);
    }
}

/// One row with the registry's field names, or `None` when a mapped cell is missing (a required one), not a string, or above 256 KB.
pub fn mapped(obj: &Map<String, Value>, m: &Mapping) -> Option<Map<String, Value>> {
    let mut out = Map::new();
    for (key, column) in m.pairs() {
        let required = key == "instruction" || key == "solution";
        match obj.get(column) {
            Some(Value::String(s)) if s.len() <= MAX_LINE => {
                out.insert(key.to_string(), Value::String(clean_text(s)));
            }
            None | Some(Value::Null) if !required => {}
            _ => return None,
        }
    }
    Some(out)
}

/// A rows file written through a `.part` beside it, put in place by a rename when it is complete.
pub struct RowsOut {
    part: PathBuf,
    dest: PathBuf,
    w: BufWriter<std::fs::File>,
}

impl RowsOut {
    /// `rows/` must be a real folder (no link); the `.part` is made new (a name that is there is removed first, as a name: never followed).
    pub fn create(folder: &Path, data_path: &str) -> std::io::Result<Self> {
        let rows = folder.join("rows");
        if !std::fs::symlink_metadata(&rows).is_ok_and(|m| m.file_type().is_dir()) {
            return Err(std::io::Error::other("the rows folder is not a folder"));
        }
        let dest = folder.join(rows_name(data_path));
        let part = PathBuf::from(format!("{}.part", dest.display()));
        let _ = std::fs::remove_file(&part);
        let f = std::fs::OpenOptions::new().write(true).create_new(true).open(&part)?;
        Ok(Self { part, dest, w: BufWriter::new(f) })
    }

    /// Write one row, when the caps allow; false when a cap is reached (the row is not written).
    pub fn row(&mut self, row: &Map<String, Value>, t: &mut Tally, caps: Caps) -> std::io::Result<bool> {
        let line = serde_json::to_string(row).unwrap_or_default();
        if t.written as usize >= caps.rows {
            t.stop(ROW_BUDGET);
            return Ok(false);
        }
        if t.bytes + line.len() as u64 + 1 > caps.bytes {
            t.stop(BYTE_BUDGET);
            return Ok(false);
        }
        self.w.write_all(line.as_bytes())?;
        self.w.write_all(b"\n")?;
        t.written += 1;
        t.bytes += line.len() as u64 + 1;
        Ok(true)
    }

    pub fn finish(self) -> std::io::Result<()> {
        let f = self.w.into_inner().map_err(|e| e.into_error())?;
        f.sync_all()?;
        std::fs::rename(&self.part, &self.dest)
    }
}

/// One JSON Lines or JSON file, opened by the models folder's guard (`admit`), into its rows file, read with the registry's bounds.
pub fn json_file(mut file: std::fs::File, folder: &Path, data_path: &str, json: bool, m: &Mapping, t: &mut Tally, caps: Caps) -> Result<(), String> {
    let mut out = RowsOut::create(folder, data_path).map_err(|e| format!("the rows of {} cannot be written ({e})", formats::shown_path(data_path)))?;
    let mut failed = None;
    each_object_in(&mut file, json, |v| {
        if t.stopped {
            return false;
        }
        match v.as_ref().and_then(Value::as_object).and_then(|o| mapped(o, m)) {
            Some(row) => match out.row(&row, t, caps) {
                Ok(go) => go,
                Err(e) => {
                    failed = Some(e.to_string());
                    false
                }
            },
            None => {
                t.dropped += 1;
                true
            }
        }
    })
    .map_err(|e| format!("{} cannot be read ({e})", formats::shown_path(data_path)))?;
    // The reader stops after `MAX_LINES` lines: reaching the cap of rows is said as a stop.
    if t.written as usize >= caps.rows {
        t.stop(ROW_BUDGET);
    }
    if let Some(e) = failed {
        return Err(format!("the rows of {} cannot be written ({e})", formats::shown_path(data_path)));
    }
    out.finish().map_err(|e| format!("the rows of {} cannot be written ({e})", formats::shown_path(data_path)))
}

/// The item's note when a budget stopped the preparation: the daemon's own count of rows, never a helper's.
pub fn cut_words(n: u64, budget: &str) -> String {
    format!("prepared the first {n} rows (cut at {budget})")
}

impl HubDatasets {
    /// Every file is in place and checked: the rows are made now, off the async executor for the reading. A Parquet item without a way to
    /// read it waits for Prepare with the reason.
    pub(crate) async fn after_download(self: &Arc<Self>, key: &str) {
        let _ = self.prepare_item(key).await;
    }

    /// `POST .../datasets/{key}/prepare`: only from `NeedsPrepare` or `Failed` with every file done. The change to `Preparing` is the lock:
    /// made under the state file's lock before any work, so a second click (or a Remove) meets `Preparing` and is refused.
    pub async fn prepare(self: &Arc<Self>, key: &str) -> Result<(), Error> {
        // The rows are written into the models folder: not during a Move or a migration.
        if let Some(why) = self.lm.models_busy() {
            return Err(Error::Conflict(why));
        }
        let started = self.change(|items| {
            let i = items.iter_mut().find(|i| i.key == key)?;
            let may = matches!(i.state, ItemState::NeedsPrepare | ItemState::Failed) && i.files.iter().all(|f| f.done);
            if may {
                (i.state, i.error) = (ItemState::Preparing, None);
            }
            Some(may)
        })?;
        match started {
            None => return Err(Error::Missing(format!("no downloaded dataset {key}"))),
            Some(false) => return Err(Error::Conflict("the rows are made only after every file is downloaded".into())),
            Some(true) => {}
        }
        let me = self.clone();
        let key = key.to_string();
        tokio::spawn(async move { me.prepare_item(&key).await });
        Ok(())
    }

    fn set(&self, key: &str, f: impl FnOnce(&mut HubItem)) {
        let _ = self.change(|items| {
            if let Some(i) = items.iter_mut().find(|i| i.key == key) {
                f(i);
            }
        });
    }

    /// The preparation of an item already set to `Preparing` (by `prepare`, or by the last file's done hook).
    async fn prepare_item(self: &Arc<Self>, key: &str) -> Option<()> {
        let item = self.item(key)?;
        let data: Vec<_> = item.files.iter().filter(|f| f.kind == FileKind::Data).cloned().collect();
        let folder = PathBuf::from(&item.folder);
        // The Parquet reader needs the environment and the sandbox; asked first, so nothing is half made.
        if data.iter().any(|f| formats::format_of(&f.path) == Ok(Format::Parquet)) {
            if let Err(why) = self.parquet_ready().await {
                self.set(key, |i| (i.state, i.error) = (ItemState::NeedsPrepare, Some(why)));
                return Some(());
            }
        }
        let mut t = Tally::default();
        for f in &data {
            if t.stopped {
                break;
            }
            let input = folder.join(&f.rel);
            let done = match formats::format_of(&f.path) {
                Ok(Format::Parquet) => self.parquet_file(&input, &folder, &f.path, &item.mapping, &mut t).await,
                Ok(kind) => {
                    // On the blocking pool: the guard's walk, then the reading (up to 5 GB) and the writing.
                    let root = self.lm.models_root().map_err(|u| u.to_string());
                    let (folder, path, mapping, caps, mut tally) = (folder.clone(), f.path.clone(), item.mapping.clone(), self.caps, t);
                    let read = move || {
                        let file = root.and_then(|root| root.admit(&input, kagent_core::models_folder::Want::File).map(|a| a.handle).map_err(|r| r.to_string())).map_err(|e| format!("{}: {e}", formats::shown_path(&path)))?;
                        json_file(file, &folder, &path, kind == Format::Json, &mapping, &mut tally, caps).map(|()| tally)
                    };
                    match tokio::task::spawn_blocking(read).await {
                        Ok(Ok(after)) => {
                            t = after;
                            Ok(())
                        }
                        Ok(Err(e)) => Err(e),
                        Err(e) => Err(format!("the reading stopped ({e})")),
                    }
                }
                Err(why) => Err(format!("{}: {why}", formats::shown_path(&f.path))),
            };
            if let Err(why) = done {
                self.set(key, |i| (i.state, i.error) = (ItemState::Failed, Some(why)));
                return Some(());
            }
        }
        let origin = HubOrigin { repo: item.repo.clone(), revision: item.revision.clone(), source: item.source.word().to_string(), key: item.key.clone() };
        let rows_dir = folder.join("rows").display().to_string();
        match self.training.add_hub_dataset(&rows_dir, item.licence.as_deref(), origin) {
            Ok(d) => self.set(key, |i| {
                i.state = ItemState::Ready;
                i.rows = Some(d.rows);
                i.dropped = Some(u32::try_from(t.dropped + t.written.saturating_sub(u64::from(d.rows))).unwrap_or(u32::MAX));
                i.dataset_id = Some(d.id);
                i.note = t.stopped.then(|| cut_words(t.written, t.cut.unwrap_or(ROW_BUDGET)));
            }),
            Err(e) => {
                let why = crate::training::hub::download::words(&e).to_string();
                self.set(key, |i| (i.state, i.error) = (ItemState::Failed, Some(why)));
            }
        }
        Some(())
    }
}
