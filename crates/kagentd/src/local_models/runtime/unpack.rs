//! The guarded unpack of a llama.cpp archive (local-models.md section 13E.6). The system `tar` lists the archive first and every line is
//! checked before anything is written: plain files, the one top folder and links whose target is a bare name the same archive holds
//! (ending at a plain file within 3 links); nothing else. Then the archive is unpacked into a fresh private folder and the tree is
//! checked again without following a link, because a listing could lie. Any refusal removes the whole folder.

use std::collections::BTreeMap;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use super::detect::shown;
use super::archive::Archive;

pub const MAX_ENTRIES: usize = 500;
pub const MAX_BYTES: u64 = 3 * 1024 * 1024 * 1024;
/// The most links followed from a link to its plain file (2 are observed: `libggml.so -> libggml.so.1 -> libggml.so.1.3.0`).
pub const MAX_HOPS: usize = 3;
const LIST_TIMEOUT: Duration = Duration::from_secs(60);
const UNPACK_TIMEOUT: Duration = Duration::from_secs(600);

/// One entry of a build's folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// A plain file of this many bytes.
    File(u64),
    /// A symbolic link to this bare name.
    Link(String),
}

/// What may be a name in a build's folder: `A-Z a-z 0-9 . _ + -`, not `.` or `..`, at most 255 bytes.
pub fn plain_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 255 && n != "." && n != ".." && n.bytes().all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
}

/// The first `n` whitespace-separated fields skipped: what is left of the line.
fn after_fields(line: &str, n: usize) -> &str {
    let mut rest = line.trim_start();
    for _ in 0..n {
        match rest.find(char::is_whitespace) {
            Some(i) => rest = rest[i..].trim_start(),
            None => return "",
        }
    }
    rest
}

fn refuse(what: &str, name: &str) -> String {
    format!("the archive has {what} ({}): it is refused", shown(name, 80))
}

/// Every link of `entries` ends at a plain file of `entries` within `MAX_HOPS` links.
fn check_links(entries: &BTreeMap<String, Kind>) -> Result<(), String> {
    for (name, kind) in entries {
        let mut at = kind;
        let mut hops = 0;
        while let Kind::Link(target) = at {
            hops += 1;
            if hops > MAX_HOPS {
                return Err(refuse(&format!("a chain of links longer than {MAX_HOPS} or a loop"), name));
            }
            at = entries.get(target).ok_or_else(|| refuse("a link to a name it does not hold", name))?;
        }
    }
    Ok(())
}

/// The listing of `tar -tvz` (GNU tar's long format) checked against section 13E.6; the entries under `top/`, by name.
pub fn check_listing(listing: &str, top: &str) -> Result<BTreeMap<String, Kind>, String> {
    let mut entries = BTreeMap::new();
    let (mut lines, mut bytes, mut tops) = (0usize, 0u64, 0usize);
    for line in listing.lines().filter(|l| !l.trim().is_empty()) {
        lines += 1;
        if lines > MAX_ENTRIES {
            return Err(format!("the archive has more than {MAX_ENTRIES} entries: it is refused"));
        }
        let mode: Vec<char> = line.chars().take(10).collect();
        let rest = after_fields(line, 5);
        let kind = mode.first().copied().unwrap_or('?');
        match kind {
            '-' | 'd' | 'l' => {}
            'h' => return Err(refuse("a hard link", rest)),
            'c' | 'b' => return Err(refuse("a device", rest)),
            'p' => return Err(refuse("a FIFO", rest)),
            _ => return Err(refuse("a special file", rest)),
        }
        if mode.len() < 10 || matches!(mode[3], 's' | 'S') || matches!(mode[6], 's' | 'S') || matches!(mode[9], 't' | 'T') {
            return Err(refuse("a setuid, setgid or sticky entry", rest));
        }
        let (name, target) = match (kind, rest.split_once(" -> ")) {
            ('l', Some((n, t))) => (n, Some(t)),
            ('l', None) => return Err(refuse("a link without a target", rest)),
            _ => (rest, None),
        };
        if name.starts_with('/') {
            return Err(refuse("an absolute path", name));
        }
        let parts: Vec<&str> = name.trim_end_matches('/').split('/').collect();
        if parts.contains(&"..") {
            return Err(refuse("a path with ..", name));
        }
        if parts[0] != top {
            return Err(refuse(&format!("an entry outside {top}/"), name));
        }
        if kind == 'd' {
            if parts.len() != 1 {
                return Err(refuse("a folder inside its top folder", name));
            }
            tops += 1;
            if tops > 1 {
                return Err(refuse("its top folder twice", name));
            }
            continue;
        }
        let [_, file] = parts.as_slice() else { return Err(refuse("an entry that is not directly in its top folder", name)) };
        if !plain_name(file) {
            return Err(refuse("an entry with an unusual name", name));
        }
        let entry = match target {
            Some(t) if t.starts_with('/') => return Err(refuse("a link to an absolute path", name)),
            Some(t) if !plain_name(t) => return Err(refuse("a link outside its folder", name)),
            Some(t) => Kind::Link(t.to_string()),
            None => {
                let size: u64 = after_fields(line, 2).split_whitespace().next().and_then(|s| s.parse().ok()).ok_or_else(|| refuse("an entry without a size", name))?;
                bytes = bytes.saturating_add(size);
                Kind::File(size)
            }
        };
        if entries.insert(file.to_string(), entry).is_some() {
            return Err(refuse("the same name twice", name));
        }
    }
    if bytes > MAX_BYTES {
        return Err(format!("the archive unpacks to more than {} GiB: it is refused", MAX_BYTES >> 30));
    }
    if !entries.values().any(|k| matches!(k, Kind::File(_))) {
        return Err("the archive holds no file: it is refused".into());
    }
    check_links(&entries)?;
    Ok(entries)
}

/// The folder `dir` as it is, without following a link: the folder and every entry owned by `uid` (the owner: a file of another user
/// refuses the build, local-models.md section 13E.1), every entry a plain file without setuid, setgid or sticky bit and writable by
/// nobody but its owner, or an allowed link (`check_links`); no folder, at most `2 x MAX_ENTRIES` entries and `MAX_BYTES`. `uid` is a
/// parameter so a test can stand in for a foreign owner (a test cannot chown without root).
pub fn read_tree(dir: &Path, uid: u32) -> Result<BTreeMap<String, Kind>, String> {
    let mut out = BTreeMap::new();
    let mut bytes = 0u64;
    let own = std::fs::symlink_metadata(dir).map_err(|e| format!("{} could not be read ({e})", dir.display()))?;
    if own.uid() != uid {
        return Err(format!("the build folder belongs to another user (uid {}): it is refused", own.uid()));
    }
    for e in std::fs::read_dir(dir).map_err(|e| format!("{} could not be read ({e})", dir.display()))? {
        let e = e.map_err(|e| e.to_string())?;
        let name = e.file_name().into_string().map_err(|_| "the build holds a name that is not UTF-8: it is refused".to_string())?;
        if !plain_name(&name) {
            return Err(format!("the build holds an unusual name ({}): it is refused", shown(&name, 80)));
        }
        let meta = std::fs::symlink_metadata(e.path()).map_err(|e| e.to_string())?;
        let ft = meta.file_type();
        if meta.uid() != uid {
            return Err(format!("the build holds {name}, which belongs to another user (uid {}): it is refused", meta.uid()));
        }
        let kind = if ft.is_symlink() {
            let t = std::fs::read_link(e.path()).map_err(|e| e.to_string())?;
            let t = t.to_str().filter(|t| plain_name(t)).ok_or_else(|| format!("the build holds a link {name} that leaves its folder: it is refused"))?;
            Kind::Link(t.to_string())
        } else if ft.is_file() {
            if meta.mode() & 0o7000 != 0 {
                return Err(format!("the build holds a setuid, setgid or sticky file ({name}): it is refused"));
            }
            if meta.mode() & 0o022 != 0 {
                return Err(format!("the build holds {name}, which its group or other users can write: it is refused"));
            }
            bytes = bytes.saturating_add(meta.len());
            Kind::File(meta.len())
        } else {
            return Err(format!("the build holds a folder or a special file ({name}): it is refused"));
        };
        out.insert(name, kind);
        if out.len() > 2 * MAX_ENTRIES || bytes > MAX_BYTES {
            return Err("the build is larger than allowed: it is refused".into());
        }
    }
    check_links(&out)?;
    Ok(out)
}

/// After unpacking: every plain file gets `mode & 0o755` (never through a link), then the folder must hold exactly `expected`.
pub fn check_unpacked(dir: &Path, expected: &BTreeMap<String, Kind>, uid: u32) -> Result<(), String> {
    for (name, kind) in expected {
        let p = dir.join(name);
        let meta = std::fs::symlink_metadata(&p).map_err(|_| format!("{name} of the listing was not unpacked: the archive is refused"))?;
        if matches!(kind, Kind::File(_)) && meta.file_type().is_file() {
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(meta.mode() & 0o755)).map_err(|e| e.to_string())?;
        }
    }
    let got = read_tree(dir, uid)?;
    if &got != expected {
        let odd = got.iter().find(|(n, k)| expected.get(*n) != Some(k)).map(|(n, _)| n.clone()).or_else(|| expected.keys().find(|n| !got.contains_key(*n)).cloned()).unwrap_or_default();
        return Err(format!("what was unpacked is not what the archive listed ({}): it is refused", shown(&odd, 80)));
    }
    Ok(())
}

/// The room an unpack needs beyond the files themselves (the folder entries, the file system's own slack).
pub const MARGIN_BYTES: u64 = 256 * 1024 * 1024;

/// The start of the refusal for too little room.
pub const NO_ROOM: &str = "there is not enough room on the disk";

/// Whether `free_mb` can hold `bytes` and the margin; the words of the refusal name both numbers.
pub fn room_for(bytes: u64, free_mb: Option<u64>) -> Result<(), String> {
    let need = bytes.saturating_add(MARGIN_BYTES).div_ceil(1024 * 1024);
    match free_mb {
        Some(free) if free < need => Err(format!("{NO_ROOM}: the archives unpack to about {} MB (with a margin of {} MB) and {free} MB is free; nothing was unpacked", bytes.div_ceil(1024 * 1024), MARGIN_BYTES >> 20)),
        _ => Ok(()),
    }
}

/// Every archive listed and checked first, then the room on the disk, then each extracted: the archive is only ever read through its
/// open file (`Archive::run_tar`).
async fn unpack_into(tar: &Path, archives: &[(Archive, String)], dest: &Path, free_mb: Option<u64>) -> Result<(), String> {
    let mut all: BTreeMap<String, Kind> = BTreeMap::new();
    for (archive, top) in archives {
        let args: Vec<OsString> = vec!["-tvz".into()];
        let listing = archive.run_tar(tar, &args, LIST_TIMEOUT, 1024 * 1024).await.map_err(|e| format!("the archive could not be listed: {e}"))?;
        let entries = check_listing(&String::from_utf8_lossy(&listing), top)?;
        for name in entries.keys() {
            if all.contains_key(name) {
                return Err(refuse("a name the build already holds", name));
            }
        }
        all.extend(entries);
        if all.len() > 2 * MAX_ENTRIES {
            return Err("the archives have too many entries together: they are refused".into());
        }
    }
    let bytes = all.values().fold(0u64, |t, k| t.saturating_add(if let Kind::File(n) = k { *n } else { 0 }));
    let free = match free_mb {
        Some(v) => Some(v),
        None => crate::local_models::library::free_mb_at(dest).await,
    };
    room_for(bytes, free)?;
    for (archive, _) in archives {
        let args: Vec<OsString> = vec!["-xz".into(), "-C".into(), dest.into(), "--strip-components=1".into(), "--no-same-owner".into(), "--no-same-permissions".into()];
        archive.run_tar(tar, &args, UNPACK_TIMEOUT, 1024 * 1024).await.map_err(|e| format!("the archive could not be unpacked: {e}"))?;
    }
    let (dest, expected) = (dest.to_path_buf(), all);
    let uid = kagent_core::sandbox::grants::uid();
    tokio::task::spawn_blocking(move || check_unpacked(&dest, &expected, uid)).await.map_err(|e| e.to_string())?
}

/// Remove what is at `p` without following a link.
pub fn remove_any(p: &Path) {
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => {
            let _ = std::fs::remove_dir_all(p);
        }
        Ok(_) => {
            let _ = std::fs::remove_file(p);
        }
        Err(_) => {}
    }
}

/// Unpack `archives` (each open, with its top folder), in order, into the fresh private folder `dest` (0700; whatever was there is
/// removed first). `free_mb` stands in for the disk's free space (a test's). Any refusal removes `dest`: a refused archive leaves nothing.
pub async fn unpack(archives: &[(Archive, String)], dest: &Path, free_mb: Option<u64>) -> Result<(), String> {
    let tar = match kagent_core::platform::trusted::find("tar") {
        kagent_core::platform::trusted::Found::Trusted(t) => t,
        kagent_core::platform::trusted::Found::Untrusted(why) => return Err(format!("the system's tar is not used: {why}")),
        kagent_core::platform::trusted::Found::Missing => return Err("the program `tar` is not installed: install it from your distribution, then press Refresh".into()),
    };
    remove_any(dest);
    std::fs::DirBuilder::new().mode(0o700).create(dest).map_err(|e| format!("{} could not be made ({e})", dest.display()))?;
    let done = unpack_into(&tar, archives, dest, free_mb).await;
    if done.is_err() {
        remove_any(dest);
    }
    done
}

#[cfg(test)]
#[path = "tests_unpack.rs"]
mod tests;
