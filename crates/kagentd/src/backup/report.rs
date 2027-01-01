//! What the command says (backup.md sections 1 and 3).

use std::collections::BTreeMap;
use std::path::Path;

use chrono::{DateTime, Local, Utc};

use super::collect::{Found, Kind};
use super::manifest::{Left, Lists};
use super::restore::Restored;
use super::keys::Returned;
use super::make::Made;
use crate::paths::Paths;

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
    if m.manifest.head.with_keys {
        out += "Your keys are in it, encrypted with your passphrase.\n";
    }
    out += "Also not in it: ";
    if !m.manifest.head.with_keys {
        out += "keys kept in the desktop keyring, ";
    }
    out += "model files, sign-ins in KAgent's own browser, screenshots, the full text of old large tool results, and uncommitted work of running coders.\n";
    if !m.manifest.head.with_keys {
        out += "After a restore the keys are entered again.\n";
    }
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

/// A path as one word of a shell.
fn word(p: &Path) -> String {
    format!("'{}'", p.display().to_string().replace('\'', "'\\''"))
}

pub fn restored(r: &Restored, paths: &Paths) -> String {
    let (head, l) = (&r.manifest.head, &r.manifest.lists);
    let mut out = format!("Restored into {}: {} files, as they were on {} in KAgent {} ({})\n", r.into.display(), r.manifest.files.len(), at(head.created_at), head.version, head.commit);
    out += &lines("Was not in the backup, although it should have been:", &l.unreadable);
    let keys: Vec<String> = l.left_out.iter().filter(|l| l.why.starts_with("a key")).map(|l| l.path.clone()).chain(l.blanked.iter().map(|b| format!("the keys in {b}"))).collect();
    out += &names("Not in the backup, to be entered or made again:", &keys);
    out += &names("To be downloaded again:", &l.fetch_again);
    if !r.links.is_empty() {
        let links: Vec<Left> = r.links.iter().map(|(from, to)| Left::new(from, to)).collect();
        out += &lines("Links, and where they lead. Look at them if the backup is not your own:", &links);
    }
    out += if head.with_keys { "Starts that wait in the queue or for a trigger start in the restored copy too.\n\n" } else { "Keys from the desktop keyring are not in it either. Starts that wait in the queue or for a trigger do not start in a restored copy.\n\n" };
    out += &format!("To look at it, while your KAgent keeps running:\n  KAGENT_HOME={} KAGENT_PORT=7979 kagentd serve\n", word(&r.into));
    out += "A restored copy has the same tasks, triggers and Telegram pairing. Do not let two KAgents work at once: stop it when you have looked.\n\n";
    out += "To put it in place, with KAgent stopped (the folders of now are renamed, not deleted):\n  systemctl --user stop kagentd\n";
    let old = format!("before-{}", Utc::now().format("%Y%m%dT%H%M%SZ"));
    for (area, live) in [("config", &paths.config), ("data", &paths.data)] {
        let aside = live.with_file_name(format!("{}.{old}", live.file_name().unwrap_or_default().to_string_lossy()));
        if live.exists() {
            out += &format!("  mv -T {} {}\n", word(live), word(&aside));
        }
        out += &format!("  mv -T {} {}\n", word(&r.into.join(area)), word(live));
    }
    out += "  systemctl --user start kagentd\n";
    out += "Old changes can be undone only when the data lies where it lay before.\n";
    out
}

pub fn returned(r: &Returned) -> String {
    let mut out = String::new();
    if r.nowhere {
        out += "There is no desktop keyring for this KAgent, so these keys of the backup were not put back:\n";
    }
    out += &names("Not put into the keyring:", &r.left);
    out += &names("Put into the keyring:", &r.put);
    if r.same > 0 {
        out += &format!("{} keys were in the keyring already\n", r.same);
    }
    for f in &r.failed {
        out += &format!("Could not be put back: {f}\n");
    }
    out
}
