//! The walk over `<config>` and `<data>` (backup.md sections 3 and 4): what goes in, and what stays out and why. No link is followed.

use std::collections::BTreeSet;
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use kagent_core::platform::open_flags::{O_NOFOLLOW, O_NONBLOCK};

use super::manifest::{Left, Lists};
use super::outside;
use super::stores::{class, why, Class};
use crate::paths::Paths;

/// The file whose keys are taken out of a backup without keys.
pub const PROVIDERS: &str = "config/providers.json";

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    File,
    Db,
    Link(String),
}

/// One thing to put in. `path` is its name in the archive.
#[derive(Debug, Clone)]
pub struct Item {
    pub path: String,
    pub from: PathBuf,
    pub kind: Kind,
    /// It holds keys: read in memory only, never copied to the disk on its way.
    pub secret: bool,
    pub size: u64,
    pub mode: u32,
    /// Seconds since 1970.
    pub mtime: u64,
}

#[derive(Default)]
pub struct Found {
    pub items: Vec<Item>,
    pub lists: Lists,
    /// The models folder as it is set: named in the report, not read.
    pub models: String,
    /// The folder of the time tracker's day files, when one is set.
    pub worklog: Option<PathBuf>,
    /// That folder lies inside KAgent's own two: how many day files of it went in with them.
    pub worklog_inside: Option<usize>,
    unknown: BTreeSet<String>,
    with_keys: bool,
}

/// Open a file of the owner to read: never through a link, never waiting on a pipe.
pub fn open(path: &Path) -> std::io::Result<std::fs::File> {
    let f = std::fs::OpenOptions::new().read(true).custom_flags(O_NOFOLLOW | O_NONBLOCK).open(path)?;
    if !f.metadata()?.is_file() {
        return Err(std::io::Error::other("not a plain file any more"));
    }
    Ok(f)
}

/// The access token of the API: a restored KAgent makes its own, so it is in no backup.
const TOKEN: &str = "config/token";

pub fn collect(paths: &Paths, with_keys: bool) -> Found {
    let mut found = Found { with_keys, ..Found::default() };
    for (area, root) in [("config", &paths.config), ("data", &paths.data)] {
        // The folder itself may be reached through a link (a home on another disk); nothing below it is.
        match std::fs::canonicalize(root) {
            Ok(real) => found.folder(area, &real, &roots(paths)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => found.lists.unreadable.push(Left::new(area, &e.to_string())),
        }
    }
    found.models = outside::models_folder(&paths.config);
    found.worklog = outside::worklog_folder(&paths.config);
    if let Some(why) = outside::settings_problem(&paths.config) {
        found.lists.unreadable.push(Left::new("config/settings.json", &why));
    }
    if let Some(folder) = found.worklog.clone() {
        found.worklog_inside = outside::day_files(&folder, &roots(paths), &mut found.items, &mut found.lists);
    }
    found.lists.unknown = std::mem::take(&mut found.unknown).into_iter().collect();
    found
}

fn roots(paths: &Paths) -> Vec<PathBuf> {
    [&paths.config, &paths.data].into_iter().filter_map(|p| std::fs::canonicalize(p).ok()).collect()
}

impl Found {
    pub fn with_keys(&self) -> bool {
        self.with_keys
    }

    fn folder(&mut self, at: &str, dir: &Path, roots: &[PathBuf]) {
        let entries = match std::fs::read_dir(dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => return self.lists.unreadable.push(Left::new(at, &e.to_string())),
        };
        let mut names: Vec<_> = Vec::new();
        for e in entries {
            match e {
                Ok(e) => names.push(e.file_name()),
                Err(e) => self.lists.unreadable.push(Left::new(at, &e.to_string())),
            }
        }
        names.sort();
        for name in names {
            let from = dir.join(&name);
            // The same test as restore's (`restore.rs` `names`): a name restore would refuse never goes in, or one such file would
            // make a backup that is "made and checked" and cannot be restored at all.
            let Some(name) = name.to_str().filter(|n| !n.contains(char::is_control)) else {
                self.lists.unreadable.push(Left::new(&format!("{at}/{}", name.to_string_lossy().escape_debug()), "its name cannot be stored"));
                continue;
            };
            self.entry(format!("{at}/{name}"), from, roots);
        }
    }

    fn entry(&mut self, path: String, from: PathBuf, roots: &[PathBuf]) {
        let meta = match std::fs::symlink_metadata(&from) {
            Ok(m) => m,
            // Deleted while the folder was read.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => return self.lists.unreadable.push(Left::new(&path, &e.to_string())),
        };
        let kind = meta.file_type();
        let judged = class(&path, (!kind.is_dir()).then_some(meta.len()));
        match judged {
            Some(Class::Key) if self.with_keys && path != TOKEN => {}
            Some(c @ (Class::Key | Class::Fetch | Class::Drop)) => {
                if c == Class::Fetch {
                    self.lists.fetch_again.push(path.clone());
                }
                return self.lists.left_out.push(Left::new(&path, why(c)));
            }
            None => {
                // The first name on the way that nobody listed, once for all that is in it.
                let ends = path.match_indices('/').map(|(i, _)| i).skip(1).chain([path.len()]);
                self.unknown.extend(ends.map(|i| &path[..i]).find(|p| class(p, None).is_none()).map(String::from));
            }
            _ => {}
        }
        if kind.is_dir() {
            return self.folder(&path, &from, roots);
        }
        if kind.is_symlink() {
            return self.link(path, from, &meta, roots);
        }
        if !kind.is_file() {
            return self.lists.left_out.push(Left::new(&path, "not a file: a socket, a pipe or a device"));
        }
        let db = judged == Some(Class::Db) || (judged.is_none() && is_sqlite(&from));
        let secret = judged == Some(Class::Key) || (self.with_keys && path == PROVIDERS);
        self.items.push(Item { path, from, secret, kind: if db { Kind::Db } else { Kind::File }, size: meta.len(), mode: meta.permissions().mode() & 0o777, mtime: meta.mtime().max(0) as u64 });
    }

    fn link(&mut self, path: String, from: PathBuf, meta: &std::fs::Metadata, roots: &[PathBuf]) {
        let target = match std::fs::read_link(&from).map(|t| t.to_str().map(String::from)) {
            Ok(Some(t)) => t,
            Ok(None) => return self.lists.unreadable.push(Left::new(&path, "the name it links to cannot be stored")),
            Err(e) => return self.lists.unreadable.push(Left::new(&path, &e.to_string())),
        };
        let inside = std::fs::canonicalize(&from).is_ok_and(|real| roots.iter().any(|r| real.starts_with(r)));
        if !inside {
            let said = Left::new(&path, &format!("a link to {target}: what it links to is not in the backup"));
            // A whole store of KAgent behind a link is data that is missing; a linked skill belongs to another tool.
            if path.split('/').count() == 2 {
                self.lists.unreadable.push(said);
            } else {
                self.lists.links_out.push(said);
            }
        }
        self.items.push(Item { path, from, secret: false, kind: Kind::Link(target), size: 0, mode: 0o777, mtime: meta.mtime().max(0) as u64 });
    }
}

fn is_sqlite(path: &Path) -> bool {
    let mut head = [0u8; 16];
    open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && &head == b"SQLite format 3\0"
}
