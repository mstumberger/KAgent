//! What lies outside `<config>` and `<data>` (backup.md section 3.3): the day files of the time tracker, which go in, and the models folder,
//! which is only named. Both are found through `settings.json`, read as a file: the command never calls the daemon.

use std::ffi::OsString;
use std::io::Read;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::collect::{open, Item, Kind};
use super::manifest::{Left, Lists};

/// The folder of the day files in an archive, beside `config/` and `data/`.
pub const AREA: &str = "worklog";
/// The most of `settings.json` that is read.
const SETTINGS_BYTES: u64 = 16 << 20;
/// The names the tracker gives a month's folder (time-tracker.md section 12.4).
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

fn settings(config: &Path) -> Option<Value> {
    let mut text = Vec::new();
    open(&config.join("settings.json")).ok()?.take(SETTINGS_BYTES).read_to_end(&mut text).ok()?;
    serde_json::from_slice(&text).ok()
}

/// `~/x` under the home folder.
fn resolved(text: &str) -> Option<PathBuf> {
    match text.strip_prefix("~/") {
        Some(rest) => dirs::home_dir().map(|h| h.join(rest)),
        None => Some(text.into()),
    }
}

/// The setting `tracker.worklog.folder` of the settings in `config`, as it is written; none when it is not set.
pub fn worklog_setting(config: &Path) -> Option<String> {
    let all = settings(config)?;
    let folder = all["tracker"]["worklog"]["folder"].as_str()?.trim();
    (folder.starts_with('/') || folder.starts_with("~/")).then(|| folder.to_string())
}

/// The folder of the day files; none when it is not set.
pub fn worklog_folder(config: &Path) -> Option<PathBuf> {
    resolved(&worklog_setting(config)?)
}

/// The models folder as the owner set it (`models.dir`), or its default (models-folder.md section 1). It is named, never read.
pub fn models_folder(config: &Path) -> String {
    let set = settings(config).and_then(|all| all["models"]["dir"].as_str().map(|d| d.trim().to_string()));
    set.filter(|d| !d.is_empty()).unwrap_or_else(|| "~/models".into())
}

/// `DATE.json`, the name of a day file.
fn day_file(name: &str) -> bool {
    name.strip_suffix(".json").is_some_and(|d| d.len() == 10 && chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok())
}

/// Whether `path` is a day file's name in an archive: `worklog/<one folder>/DATE.json` and nothing else.
pub fn is_day_path(path: &str) -> bool {
    let mut names = path.split('/');
    names.next() == Some(AREA) && names.next().is_some_and(|m| !m.is_empty()) && names.next().is_some_and(day_file) && names.next().is_none()
}

fn names_in(dir: &Path) -> std::io::Result<Vec<OsString>> {
    let mut names = std::fs::read_dir(dir)?.map(|e| e.map(|e| e.file_name())).collect::<std::io::Result<Vec<_>>>()?;
    names.sort();
    Ok(names)
}

/// The day files of `folder`: `DATE.json` in a folder directly under it, which is where the tracker reads them. The folder is the owner's and
/// can hold anything else (it can be a whole home folder), so nothing but that shape is taken, and no link is followed below the folder itself.
pub fn day_files(folder: &Path, roots: &[PathBuf], items: &mut Vec<Item>, lists: &mut Lists) {
    let real = match std::fs::canonicalize(folder) {
        Ok(r) => r,
        Err(e) => return lists.unreadable.push(Left::new(AREA, &format!("the folder of the time files, {}: {e}", folder.display()))),
    };
    // Inside the two folders it is walked with them.
    if roots.iter().any(|r| real.starts_with(r)) {
        return;
    }
    let months = match names_in(&real) {
        Ok(m) => m,
        Err(e) => return lists.unreadable.push(Left::new(AREA, &format!("the folder of the time files, {}: {e}", folder.display()))),
    };
    for month in months {
        let dir = real.join(&month);
        let Ok(meta) = std::fs::symlink_metadata(&dir) else { continue };
        // A folder with a month's name is the tracker's; any other is judged by what is found in it.
        let known = month.to_str().is_some_and(|m| MONTHS.contains(&m));
        let at = format!("{AREA}/{}", month.to_string_lossy().escape_debug());
        if meta.file_type().is_symlink() {
            if known {
                lists.links_out.push(Left::new(&at, "a link: the time files behind it are not in the backup"));
            }
            continue;
        }
        if !meta.is_dir() {
            continue;
        }
        let days = match names_in(&dir) {
            Ok(d) => d,
            Err(e) => {
                if known {
                    lists.unreadable.push(Left::new(&at, &e.to_string()));
                }
                continue;
            }
        };
        for day in days {
            let Some(name) = day.to_str().filter(|n| day_file(n)) else { continue };
            let Some(month) = month.to_str().filter(|m| !m.contains(char::is_control)) else {
                lists.unreadable.push(Left::new(&at, "its name cannot be stored"));
                break;
            };
            let (path, from) = (format!("{AREA}/{month}/{name}"), dir.join(name));
            match std::fs::symlink_metadata(&from) {
                Ok(m) if m.is_file() => items.push(Item { path, from, kind: Kind::File, secret: false, size: m.len(), mode: m.permissions().mode() & 0o777, mtime: m.mtime().max(0) as u64 }),
                Ok(m) if m.file_type().is_symlink() => lists.links_out.push(Left::new(&path, "a link: the time file behind it is not in the backup")),
                Ok(_) => lists.left_out.push(Left::new(&path, "not a file: a folder, a socket, a pipe or a device")),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => lists.unreadable.push(Left::new(&path, &e.to_string())),
            }
        }
    }
}
