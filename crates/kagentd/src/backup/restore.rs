//! `kagentd backup restore` (backup.md section 7): a backup into an empty folder, never over KAgent's own. The file is untrusted input: its
//! shape, its names and its sums are judged before the first write, and every file is compared again while it is written.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};

use super::check;
use super::folder;
use super::keys::FILE as KEYS;
use super::locked::Lock;
use super::outside;
use super::manifest::{Entry, EntryKind, Manifest, HEAD, HEAD_BYTES, MANIFEST, MANIFEST_BYTES};
use super::snapshot::Stop;
use super::source::Source;
use super::write::hex;
use crate::paths::Paths;
use crate::secrets::all::Kept;

const MOST_ENTRIES: usize = 1_000_000;
/// The most of the keyring's part.
const KEYS_BYTES: u64 = 16 << 20;
/// The most of a name that is too long for the head of its entry and has one of its own.
const LONG_NAME: u64 = 16 << 10;

/// The name of each link and where it leads.
type Links = Vec<(String, String)>;

pub struct Restored {
    pub into: PathBuf,
    pub manifest: Manifest,
    pub links: Links,
    /// The entries of the keyring, in memory only.
    pub keys: Vec<Kept>,
}

/// Unpack `file` into `into`. An error leaves nothing of it there.
pub fn restore(paths: &Paths, file: &Path, into: &Path, lock: Option<&Lock>, stop: &Stop) -> Result<Restored, String> {
    folder::allowed(into, paths)?;
    let mut from = Source::new(file, lock).map_err(|e| format!("{}: {e}", file.display()))?;
    shape(&mut from, stop)?;
    let manifest = check::verify(&mut from, stop).map_err(|why| format!("the backup is not good, nothing was written: {}", why.join("; ")))?;
    names(&manifest)?;
    let target = Target::open(into)?;
    folder::room(&target.dir, manifest.files.iter().map(|f| f.size).fold(0, u64::saturating_add))?;
    let (links, keys) = unpack(&mut from, &manifest, &target.dir, stop).map_err(|e| format!("{e}; what was unpacked is removed"))?;
    Ok(Restored { into: target.keep(), manifest, links, keys })
}

/// The heads alone, before a name or a list is read into memory: kinds, number, and the size of what is kept in memory.
fn shape(file: &mut Source, stop: &Stop) -> Result<(), String> {
    let mut a = file.archive()?;
    let damaged = |e: std::io::Error| format!("the file is damaged, or it is not a backup of KAgent: {e}");
    for (i, entry) in a.entries().map_err(damaged)?.raw(true).enumerate() {
        stop.check().map_err(|e| e.to_string())?;
        let entry = entry.map_err(damaged)?;
        if i >= MOST_ENTRIES * 2 {
            return Err(format!("it has more than {MOST_ENTRIES} entries"));
        }
        let name = entry.path_bytes();
        let most = match entry.header().entry_type() {
            tar::EntryType::Regular if name.as_ref() == HEAD.as_bytes() => HEAD_BYTES,
            tar::EntryType::Regular if name.as_ref() == MANIFEST.as_bytes() => MANIFEST_BYTES,
            tar::EntryType::Regular => u64::MAX,
            tar::EntryType::Symlink => 0,
            tar::EntryType::GNULongName | tar::EntryType::GNULongLink => LONG_NAME,
            other => return Err(format!("it has an entry of a kind KAgent does not write ({other:?})")),
        };
        if entry.size() > most {
            return Err("an entry is larger than it may be".into());
        }
    }
    Ok(())
}

/// Every path stands under `config/` or `data/` or is a day file under `worklog/`, once, and nothing lies below a file or a link.
pub(super) fn names(manifest: &Manifest) -> Result<(), String> {
    let files = &manifest.files;
    if files.len() > MOST_ENTRIES {
        return Err(format!("it has more than {MOST_ENTRIES} entries"));
    }
    let mut all = HashSet::new();
    for f in files {
        if f.path == KEYS && f.kind == EntryKind::File && f.size <= KEYS_BYTES && manifest.head.with_keys {
            all.insert(Path::new(KEYS));
            continue;
        }
        let path = Path::new(&f.path);
        let plain = path.components().all(|c| matches!(c, Component::Normal(_))) && path.components().collect::<PathBuf>().as_os_str() == path.as_os_str() && !f.path.contains(char::is_control);
        // The two folders, and beside them the day files of the time tracker, which have one shape (section 3.3).
        let place = (path.components().count() > 1 && (path.starts_with("config") || path.starts_with("data"))) || (manifest.head.format >= 2 && f.kind == EntryKind::File && outside::is_day_path(&f.path));
        if !plain || !place {
            return Err(format!("it has a name that no backup of KAgent has: {:?}", f.path));
        }
        if !all.insert(path) {
            return Err(format!("{} stands in it twice", f.path));
        }
    }
    match files.iter().find(|f| Path::new(&f.path).ancestors().skip(1).any(|a| all.contains(a))) {
        Some(f) => Err(format!("{} lies in something that is no folder", f.path)),
        None => Ok(()),
    }
}

/// The folder it goes to, emptied again unless it is kept.
struct Target {
    dir: PathBuf,
    made: bool,
    kept: bool,
}

impl Target {
    fn open(into: &Path) -> Result<Self, String> {
        let said = |e: std::io::Error| format!("{}: {e}", into.display());
        let made = match std::fs::symlink_metadata(into) {
            Ok(_) => false,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                std::fs::DirBuilder::new().mode(0o700).create(into).map_err(said)?;
                true
            }
            Err(e) => return Err(said(e)),
        };
        let dir = std::fs::canonicalize(into).map_err(said)?;
        let meta = std::fs::metadata(&dir).map_err(said)?;
        if !meta.is_dir() || std::fs::read_dir(&dir).map_err(said)?.next().is_some() {
            return Err(format!("{} is not an empty folder: choose a new one", into.display()));
        }
        if meta.uid() != kagent_core::sandbox::grants::uid() || meta.permissions().mode() & 0o022 != 0 {
            return Err(format!("{} belongs to another user, or others can write in it: choose a new folder", into.display()));
        }
        let it = Self { dir, made, kept: false };
        // An empty folder of the owner that others could look into.
        std::fs::set_permissions(&it.dir, std::fs::Permissions::from_mode(0o700)).map_err(said)?;
        Ok(it)
    }

    fn keep(mut self) -> PathBuf {
        self.kept = true;
        self.dir.clone()
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        if self.kept {
            return;
        }
        // Only what this run makes: the folder was empty, and it writes these three names.
        for area in ["config", "data", outside::AREA] {
            let _ = std::fs::remove_dir_all(self.dir.join(area));
        }
        if self.made {
            let _ = std::fs::remove_dir(&self.dir);
        }
    }
}

fn folders(dir: &Path) -> std::io::Result<()> {
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)
}

/// The files, then the links: while a file is written there is no link in the folder.
fn unpack(from: &mut Source, manifest: &Manifest, into: &Path, stop: &Stop) -> Result<(Links, Vec<Kept>), String> {
    let mut left: HashMap<&str, &Entry> = manifest.files.iter().map(|f| (f.path.as_str(), f)).collect();
    for area in ["config", "data"] {
        folders(&into.join(area)).map_err(|e| format!("{area}: {e}"))?;
    }
    let (mut links, mut keys) = (Vec::new(), Vec::new());
    let mut a = from.archive()?;
    for entry in a.entries().map_err(|e| e.to_string())? {
        stop.check().map_err(|e| e.to_string())?;
        let mut entry = entry.map_err(|e| e.to_string())?;
        let name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        if name == HEAD || name == MANIFEST {
            continue;
        }
        let changed = || format!("{name}: the file changed while it was read");
        let known = left.remove(name.as_str()).ok_or_else(changed)?;
        if let (EntryKind::Link, Some(to)) = (known.kind, &known.target) {
            links.push((name, to.clone()));
            continue;
        }
        if name == KEYS {
            // Never written to the disk.
            let mut text = Vec::new();
            entry.take(KEYS_BYTES).read_to_end(&mut text).map_err(|e| e.to_string())?;
            if hex(Sha256::digest(&text)) != known.sha256 {
                return Err(changed());
            }
            keys = serde_json::from_slice(&text).map_err(|_| "the keys in it cannot be read".to_string())?;
            continue;
        }
        let at = into.join(&name);
        let said = |e: std::io::Error| format!("{name}: {e}");
        folders(at.parent().expect("a name under one of the three folders")).map_err(said)?;
        let mode = if known.mode & 0o100 == 0 { 0o600 } else { 0o700 };
        let mut out = std::fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&at).map_err(said)?;
        let (mut sum, mut size, mut buf) = (Sha256::new(), 0u64, vec![0u8; 64 << 10]);
        loop {
            stop.check().map_err(said)?;
            let n = entry.read(&mut buf).map_err(said)?;
            if n == 0 {
                break;
            }
            size += n as u64;
            if size > known.size {
                return Err(changed());
            }
            sum.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(said)?;
        }
        if size != known.size || hex(sum.finalize()) != known.sha256 {
            return Err(changed());
        }
        if let Ok(t) = entry.header().mtime() {
            let _ = SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(t)).map(|t| out.set_modified(t));
        }
    }
    if let Some(name) = left.keys().next() {
        return Err(format!("{name}: the file changed while it was read"));
    }
    for (name, to) in &links {
        let at = into.join(name);
        folders(at.parent().expect("a name under one of the three folders")).and_then(|()| std::os::unix::fs::symlink(to, &at)).map_err(|e| format!("{name}: {e}"))?;
    }
    Ok((links, keys))
}
