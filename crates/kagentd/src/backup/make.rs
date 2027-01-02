//! Making one backup (backup.md section 4): lock, room, write, read back, rename, tidy.

use std::path::PathBuf;

use chrono::{DateTime, Utc};

use super::folder::{self, Folder};
use super::keys::{self, Ring};
use super::locked::Lock;
use super::manifest::{self, Head, Left, Manifest};
use super::snapshot::Stop;
use super::source::Source;
use super::{check, collect, tidy, write};
use crate::paths::Paths;

pub struct Made {
    pub file: PathBuf,
    pub bytes: u64,
    pub manifest: Manifest,
    /// What the check of the audit log's chain said.
    pub audit: Result<usize, String>,
    pub removed: Vec<PathBuf>,
    pub warnings: Vec<String>,
    pub same_disk: bool,
    /// The models folder as it is set, and the folder of the time files when one is set: both named in the report.
    pub models: String,
    pub worklog: Option<PathBuf>,
    /// The folder of the time files lies inside KAgent's own: how many day files went in with them.
    pub worklog_inside: Option<usize>,
}

/// Make one backup in `dir`, check it, and tidy. With `lock` it holds the keys too, those of `ring` as well, and is encrypted; without, `ring` is
/// asked only for the names of its entries. An error leaves nothing behind.
pub fn make(paths: &Paths, dir: PathBuf, now: DateTime<Utc>, lock: Option<&Lock>, ring: &mut dyn Ring, stop: &Stop) -> Result<Made, String> {
    if !paths.config.is_dir() && !paths.data.is_dir() {
        return Err(format!("KAgent has stored nothing here ({})", paths.data.display()));
    }
    let folder = Folder::open(&dir, paths)?;
    let mut found = collect::collect(paths, lock.is_some());
    let (models, worklog, worklog_inside) = (found.models.clone(), found.worklog.clone(), found.worklog_inside);
    let mut ring_text = None;
    if lock.is_some() {
        match ring.all()? {
            Some(all) => ring_text = Some(serde_json::to_vec(&all).map_err(|e| e.to_string())?),
            None if crate::secrets::all::uses_keyring() => found.lists.unreadable.push(Left::new(keys::FILE, "no desktop keyring answered: keys that are kept there are not in this backup")),
            None => {}
        }
    } else if let Ok(Some(names)) = ring.names() {
        // What the owner enters again after a restore. A keyring that does not answer is no fault of a backup without keys.
        found.lists.keyring = names.iter().map(|(kind, id)| keys::named(kind, id)).collect();
    }
    folder::room(&folder.dir, found.items.iter().map(|i| i.size).sum())?;
    // One name a second: a second run in the same one takes the next.
    let free = |t: &DateTime<Utc>| !folder.dir.join(tidy::name_of(*t, lock.is_some())).exists();
    let now = (0..5).map(|s| now + chrono::Duration::seconds(s)).find(free).ok_or("the folder has backups of these seconds already")?;
    let now = chrono::SubsecRound::trunc_subsecs(now, 0);
    let head = Head { format: manifest::format_of(found.items.iter().map(|i| i.path.as_str())), version: env!("CARGO_PKG_VERSION").into(), commit: crate::build_info::COMMIT.into(), created_at: now, with_keys: lock.is_some() };
    let name = tidy::name_of(now, lock.is_some());
    let work = folder.work()?;
    let partial = folder.partial(&name)?;
    let file = partial.file.try_clone().map_err(|e| e.to_string())?;
    let written = match lock {
        Some(l) => l.seal(file).and_then(|to| {
            let (list, to) = write::write(to, &head, found, ring_text, &work.path, stop)?;
            to.finish().map(|()| list)
        }),
        None => write::write(file, &head, found, None, &work.path, stop).map(|(list, _)| list),
    };
    let written = written.and_then(|w| partial.file.sync_all().map(|()| w)).map_err(|e| e.to_string())?;
    let mut source = Source::new(&partial.path, lock)?;
    let read = check::verify(&mut source, stop).map_err(|why| format!("the file was read back and is not good: {}", why.join("; ")))?;
    if read != written {
        return Err("the file was read back and its list is not the one that was written".into());
    }
    let audit = check::audit_chain(&mut source, &work.path);
    let file = partial.finish(&folder, &name)?;
    drop(work);
    let (removed, warnings) = tidy::tidy(&folder.dir, &file);
    let bytes = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
    Ok(Made { bytes, manifest: written, audit, removed, warnings, same_disk: folder.same_disk(paths), file, models, worklog, worklog_inside })
}
