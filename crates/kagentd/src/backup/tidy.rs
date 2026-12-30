//! Which backups stay (backup.md section 6): the newest 7, and the newest of each of the last 4 weeks and 6 months that have one.

use std::collections::BTreeSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Datelike, NaiveDateTime, Utc};

use super::check;
use super::locked::looks_locked;
use super::source::Source;

const NEWEST: usize = 7;
const WEEKS: usize = 4;
const MONTHS: usize = 6;
const STAMP: &str = "%Y%m%dT%H%M%SZ";

pub fn name_of(at: DateTime<Utc>, keys: bool) -> String {
    if keys { format!("kagent-keys-{}.tar.gz.gpg", at.format(STAMP)) } else { format!("kagent-{}.tar.gz", at.format(STAMP)) }
}

/// Whether a backup is one with keys, by its name.
pub fn has_keys(file: &Path) -> bool {
    file.extension().is_some_and(|e| e == "gpg")
}

/// The time in a backup's name; `None` for any other name.
pub fn time_of(name: &str) -> Option<DateTime<Utc>> {
    let stamp = name.strip_prefix("kagent-keys-").and_then(|n| n.strip_suffix(".tar.gz.gpg")).or_else(|| name.strip_prefix("kagent-")?.strip_suffix(".tar.gz"))?;
    let at = NaiveDateTime::parse_from_str(stamp, STAMP).ok()?.and_utc();
    [false, true].iter().any(|k| name_of(at, *k) == name).then_some(at)
}

/// The files of `dir` with a backup's name that are plain files of this user, newest first.
pub fn backups(dir: &Path) -> std::io::Result<Vec<(DateTime<Utc>, PathBuf)>> {
    let uid = kagent_core::sandbox::grants::uid();
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let Some(at) = e.file_name().to_str().and_then(time_of) else { continue };
        if e.path().symlink_metadata().is_ok_and(|m| m.is_file() && m.uid() == uid) {
            out.push((at, e.path()));
        }
    }
    out.sort_by(|a, b| b.cmp(a));
    Ok(out)
}

/// The times that stay. `times`: newest first.
pub fn stays(times: &[DateTime<Utc>]) -> BTreeSet<DateTime<Utc>> {
    let mut out: BTreeSet<_> = times.iter().take(NEWEST).copied().collect();
    let week = |t: &DateTime<Utc>| (t.iso_week().year(), t.iso_week().week());
    let month = |t: &DateTime<Utc>| (t.year(), t.month());
    out.extend(first_of_each(times, week, WEEKS));
    out.extend(first_of_each(times, month, MONTHS));
    out
}

fn first_of_each<K: PartialEq>(times: &[DateTime<Utc>], key: impl Fn(&DateTime<Utc>) -> K, most: usize) -> Vec<DateTime<Utc>> {
    let mut seen: Vec<(K, DateTime<Utc>)> = Vec::new();
    for t in times {
        if seen.len() == most {
            break;
        }
        if seen.last().is_none_or(|(k, _)| *k != key(t)) {
            seen.push((key(t), *t));
        }
    }
    seen.into_iter().map(|(_, t)| t).collect()
}

/// Whether the file is what its name says: the first entry of a backup, or, with keys, a file that `gpg` locked with a passphrase.
fn is_ours(file: &Path) -> bool {
    if has_keys(file) { looks_locked(file) } else { Source::new(file, None).and_then(|mut s| check::head(&mut s)).is_ok() }
}

/// Remove what the rule does not keep; `new` always stays. Backups with and without keys are counted apart, and only those like `new` are
/// looked at. What was removed, and what could not be.
pub fn tidy(dir: &Path, new: &Path) -> (Vec<PathBuf>, Vec<String>) {
    let all = match backups(dir) {
        Ok(a) => a,
        Err(e) => return (Vec::new(), vec![format!("the old backups were not looked at: {e}")]),
    };
    // Only a file that says it is a backup of KAgent counts, for what stays as for what goes.
    let real: Vec<_> = all.into_iter().filter(|(_, p)| has_keys(p) == has_keys(new) && (p == new || is_ours(p))).collect();
    let keep = stays(&real.iter().map(|(t, _)| *t).collect::<Vec<_>>());
    let (mut gone, mut failed) = (Vec::new(), Vec::new());
    for (_, p) in real.into_iter().filter(|(t, p)| !keep.contains(t) && p != new) {
        match std::fs::remove_file(&p) {
            Ok(()) => gone.push(p),
            Err(e) => failed.push(format!("{} could not be removed: {e}", p.display())),
        }
    }
    (gone, failed)
}
