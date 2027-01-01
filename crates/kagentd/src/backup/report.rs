//! What the command says (backup.md sections 1 and 3).

use std::collections::BTreeMap;
use std::path::Path;

use chrono::{DateTime, Local, Utc};

use super::collect::{Found, Kind};
use super::manifest::{Left, Lists};
use super::Made;

pub fn at(t: DateTime<Utc>) -> String {
    t.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string()
}

pub fn size(bytes: u64) -> String {
    match bytes {
        b if b < 1 << 10 => format!("{b} B"),
        b if b < 1 << 20 => format!("{} KB", b >> 10),
        b if b < 1 << 30 => format!("{:.1} MB", b as f64 / (1u64 << 20) as f64),
        b => format!("{:.1} GB", b as f64 / (1u64 << 30) as f64),
    }
}

/// A name from the disk or from an archive, with nothing a terminal would act on.
pub fn plain(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { '?' } else { c }).collect()
}

fn lines(title: &str, left: &[Left]) -> String {
    if left.is_empty() {
        return String::new();
    }
    let shown: String = left.iter().take(20).map(|l| format!("  {}: {}\n", plain(&l.path), plain(&l.why))).collect();
    let more = if left.len() > 20 { format!("  and {} more, all in the backup's list\n", left.len() - 20) } else { String::new() };
    format!("{title}\n{shown}{more}")
}

fn names(title: &str, names: &[String]) -> String {
    if names.is_empty() { String::new() } else { format!("{title} {}\n", plain(&names.join(", "))) }
}

fn about(lists: &Lists) -> String {
    let keys: Vec<String> = lists.left_out.iter().filter(|l| l.why.starts_with("a key")).map(|l| l.path.clone()).chain(lists.blanked.iter().map(|b| format!("the keys in {b}"))).collect();
    let mut out = lines("NOT in it, although it should be:", &lists.unreadable);
    out += &names("Keys left out:", &keys);
    out += &names("Can be downloaded again, left out:", &lists.fetch_again);
    out += &lines("Links to other places:", &lists.links_out);
    out += &names("Not known to this command, so put in to be safe:", &lists.unknown);
    out
}

pub fn made(m: &Made) -> String {
    let l = &m.manifest.lists;
    let mut out = format!("Backup made and checked: {}\n{} files, {}\n", m.file.display(), m.manifest.files.len(), size(m.bytes));
    out += &about(l);
    if let Err(e) = &m.audit {
        out += &format!("Warning: the audit log in it is not one unbroken chain ({e}). `kagentd audit verify` says whether the live one is.\n");
    }
    for w in &m.warnings {
        out += &format!("Warning: {w}\n");
    }
    for r in &m.removed {
        out += &format!("Removed the old backup {}\n", r.display());
    }
    out += "Also not in it: keys kept in the desktop keyring, model files, sign-ins in KAgent's own browser, screenshots, the full text of old large tool results, and uncommitted work of running coders. After a restore the keys are entered again.\n";
    out += "It contains your conversations. Keep it as private as your home folder.\n";
    if m.same_disk {
        out += "This backup is on the same disk as KAgent. It does not help when the disk fails: use --to with another disk.\n";
    }
    out
}

/// `--dry-run`: by entry of the two folders.
pub fn would(found: &Found, dir: &Path) -> String {
    let mut by: BTreeMap<String, (usize, u64)> = BTreeMap::new();
    for i in &found.items {
        let e = by.entry(i.path.split('/').take(2).collect::<Vec<_>>().join("/")).or_default();
        *e = (e.0 + 1, e.1 + i.size);
    }
    let mut out = format!("would write to {}\n", dir.display());
    for (name, (n, bytes)) in &by {
        out += &format!("  {:>9}  {name}{}\n", size(*bytes), if *n > 1 { format!(" ({n} files)") } else { String::new() });
    }
    let dbs = found.items.iter().filter(|i| i.kind == Kind::Db).count();
    out += &format!("{} files, {dbs} of them databases, whose newest rows are not in the sizes above\n", found.items.len());
    out + &about(&found.lists) + "nothing was written; this was a dry run\n"
}
