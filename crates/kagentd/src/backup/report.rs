//! What the command says (backup.md sections 1 and 3).

use std::collections::BTreeMap;
use std::path::Path;

use chrono::{DateTime, Local, Utc};

use super::collect::{Found, Kind};
use super::manifest::{Left, Lists};
use super::outside;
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

/// The lines of a list that is cut.
const SHOWN: usize = 20;

/// One line each: the first `most`, then how many there are besides and `rest`, where they all stand.
fn lines(title: &str, left: &[Left], most: usize, rest: &str) -> String {
    if left.is_empty() {
        return String::new();
    }
    let shown: String = left.iter().take(most).map(|l| format!("  {}: {}\n", plain(&l.path), plain(&l.why))).collect();
    let more = if left.len() > most { format!("  and {} more{rest}\n", left.len() - most) } else { String::new() };
    format!("{title}\n{shown}{more}")
}

const IN_LIST: &str = ", all in the backup's list";
/// Why an entry that holds a key stays out (`stores::why`).
const A_KEY: &str = "a key";

fn names(title: &str, names: &[String]) -> String {
    if names.is_empty() { String::new() } else { format!("{title} {}\n", plain(&names.join(", "))) }
}

/// The keys a backup without keys leaves out. A mailbox watch's mark of where its password was kept is left out with them and
/// is no key: nothing is to be entered again for it (the watch writes it anew when it reads its password).
fn keys(lists: &Lists) -> Vec<String> {
    let mark = |path: &str| path.strip_prefix("config/mail-watch-").is_some_and(|rest| rest.ends_with("-kept.secret") && !rest.contains('/'));
    let key = |l: &&Left| l.why.starts_with(A_KEY) && !mark(&l.path);
    lists.left_out.iter().filter(key).map(|l| l.path.clone()).chain(lists.blanked.iter().map(|b| format!("the keys in {b}"))).collect()
}

fn about(lists: &Lists) -> String {
    let keys = keys(lists);
    let mut out = lines("NOT in it, although it should be:", &lists.unreadable, SHOWN, IN_LIST);
    out += &names("Keys left out:", &keys);
    out += &names("Can be downloaded again, left out:", &lists.fetch_again);
    out += &lines("Links to other places:", &lists.links_out, SHOWN, IN_LIST);
    out += &names("Deleted while the backup was made, so not in it:", &lists.vanished);
    out += &names("Not known to this command, so put in to be safe:", &lists.unknown);
    out
}

fn day_files(n: usize) -> String {
    if n == 1 { "1 day file".into() } else { format!("{n} day files") }
}

/// The day files of the time tracker (section 3.3): how many of which folder, said only when a folder is set.
fn time_files(paths: impl Iterator<Item = impl AsRef<str>>, folder: Option<&Path>, inside: Option<usize>) -> String {
    let Some(folder) = folder else { return String::new() };
    if let Some(n) = inside {
        return format!("Time files: {} of {}, which lies inside KAgent's own folders: what a backup takes of those folders is in it.\n", day_files(n), plain(&folder.display().to_string()));
    }
    let n = paths.filter(|p| outside::is_day_path(p.as_ref())).count();
    format!("Time files: {} of {} (a folder, then DATE.json). Nothing else of that folder is in a backup.\n", day_files(n), plain(&folder.display().to_string()))
}

/// What is outside KAgent's folders and in no backup; the models folder by its path.
fn also_not(models: &str, with_keys: bool) -> String {
    let keyring = if with_keys { "" } else { "keys kept in the desktop keyring, " };
    format!("Also not in it: {keyring}the model files (the models folder {}), sign-ins in KAgent's own browser, screenshots, the full text of old large tool results, and uncommitted work of running coders.\n", plain(models))
}

pub fn made(m: &Made) -> String {
    let l = &m.manifest.lists;
    let mut out = format!("Backup made and checked: {}\n{} files, {}\n", m.file.display(), m.manifest.files.len(), size(m.bytes));
    out += &about(l);
    out += &time_files(m.manifest.files.iter().map(|f| &f.path), m.worklog.as_deref(), m.worklog_inside);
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
    out += &also_not(&m.models, m.manifest.head.with_keys);
    if !m.manifest.head.with_keys {
        out += &if l.keyring.is_empty() { "After a restore the keys are entered again.\n".to_string() } else { names("After a restore these keys of the desktop keyring are entered again:", &l.keyring) };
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
    out += &about(&found.lists);
    out += &time_files(found.items.iter().map(|i| &i.path), found.worklog.as_deref(), found.worklog_inside);
    // What `about` does not name: made again by itself, or no file at all.
    let dropped: Vec<Left> = found.lists.left_out.iter().filter(|l| !l.why.starts_with(A_KEY) && !found.lists.fetch_again.contains(&l.path)).cloned().collect();
    out += &lines("Left out:", &dropped, SHOWN, "");
    out + &also_not(&found.models, found.with_keys()) + "nothing was written; this was a dry run\n"
}

/// A path as one word of a shell.
fn word(p: &Path) -> String {
    format!("'{}'", p.display().to_string().replace('\'', "'\\''"))
}

pub fn restored(r: &Restored, paths: &Paths) -> String {
    let (head, l) = (&r.manifest.head, &r.manifest.lists);
    let mut out = format!("Restored into {}: {} files, as they were on {} in KAgent {} ({})\n", r.into.display(), r.manifest.files.len(), at(head.created_at), head.version, head.commit);
    out += &lines("Was not in the backup, although it should have been:", &l.unreadable, SHOWN, IN_LIST);
    let keys = keys(l);
    out += &names("Not in the backup, to be entered or made again:", &keys);
    out += &names("To be downloaded again:", &l.fetch_again);
    if !r.links.is_empty() {
        let links: Vec<Left> = r.links.iter().map(|(from, to)| Left::new(from, to)).collect();
        // Every one of them (section 7): one that is not shown could lead KAgent to write elsewhere.
        out += &lines("Links, and where they lead. Look at them if the backup is not your own:", &links, usize::MAX, "");
    }
    out += &time_files_back(r);
    if head.with_keys {
        out += "Starts that wait in the queue or for a trigger start in the restored copy too.\n\n";
    } else {
        out += &if l.keyring.is_empty() { "Keys from the desktop keyring are not in it either.\n".to_string() } else { names("Keys of the desktop keyring, not in the backup, to be entered again:", &l.keyring) };
        out += "Starts that wait in the queue or for a trigger do not start in a restored copy.\n\n";
    }
    out += &format!("To look at it, while your KAgent keeps running:\n  KAGENT_HOME={} KAGENT_PORT=7979 kagentd serve\n", word(&r.into));
    out += "A restored copy has the same tasks, triggers and Telegram pairing. Do not let two KAgents work at once: stop it when you have looked.\n";
    if let Some(folder) = outside::worklog_folder(&r.into.join("config")) {
        // The restored settings name a folder outside the copy: a KAgent started on the copy tracks time into it.
        out += &format!("Its settings name {} for the time files, outside the copy: a KAgent started on the copy writes there, into the files your KAgent writes too.\n", plain(&folder.display().to_string()));
    }
    out += "\n";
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

/// Where the day files of the time tracker are now, and how they get back into the owner's folder: the restore wrote nothing there.
fn time_files_back(r: &Restored) -> String {
    let n = r.manifest.files.iter().filter(|f| outside::is_day_path(&f.path)).count();
    if n == 0 {
        return String::new();
    }
    let at = r.into.join(outside::AREA);
    let mut out = format!("Time files: {} in {}. Nothing was written into the folder they came from.\n", day_files(n), at.display());
    // The setting of the backup, so text that is not the owner's when the backup is not.
    match outside::worklog_folder(&r.into.join("config")) {
        Some(folder) => out += &format!("The restored setting tracker.worklog.folder names {}. To copy them there, replacing no file that is there:\n  mkdir -p {} && cp -rn {}/. {}/\n", plain(&folder.display().to_string()), plain(&word(&folder)), word(&at), plain(&word(&folder))),
        None => out += "The restored settings name no folder for them (tracker.worklog.folder).\n",
    }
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
