//! `kagentd backup` (docs/specs/backup.md): one checked file with everything KAgent stores that cannot be made or fetched again. It reads the
//! files itself and never calls the daemon.

mod check;
mod collect;
mod folder;
mod manifest;
mod report;
mod restore;
mod snapshot;
mod stores;
mod tidy;
mod write;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{DateTime, Utc};

use crate::paths::Paths;
use folder::Folder;
use manifest::{Head, Manifest, FORMAT};
use snapshot::Stop;

/// The exit codes (backup.md section 1).
const GOOD: i32 = 0;
const FAILED: i32 = 1;
const WRONG_USE: i32 = 2;
const NOT_ALL: i32 = 3;

const USAGE: &str = "usage: kagentd backup [--to DIR] [--dry-run]     make a backup, check it, remove old ones\n       kagentd backup list [--to DIR]         the backups of a folder\n       kagentd backup verify FILE             read a backup and compare it with its list\n       kagentd backup restore FILE --into DIR unpack a backup into a new or empty folder";

#[derive(Debug, PartialEq)]
enum Asked {
    Make { to: Option<PathBuf>, dry_run: bool },
    List { to: Option<PathBuf> },
    Verify(PathBuf),
    Restore { file: PathBuf, into: PathBuf },
}

fn parse(args: &[String]) -> Result<Asked, String> {
    let (mut to, mut into, mut dry_run, mut words) = (None, None, false, Vec::new());
    let mut rest = args.iter();
    while let Some(a) = rest.next() {
        match a.as_str() {
            "--to" => to = Some(PathBuf::from(rest.next().filter(|d| !d.is_empty()).ok_or("--to needs a folder")?)),
            "--into" => into = Some(PathBuf::from(rest.next().filter(|d| !d.is_empty()).ok_or("--into needs a folder")?)),
            "--dry-run" => dry_run = true,
            "--with-keys" => return Err("--with-keys is not built yet: a backup has no keys in it".into()),
            a if a.starts_with('-') => return Err(format!("unknown option {a}")),
            a => words.push(a),
        }
    }
    if let (["restore", file], false, None, Some(into)) = (words.as_slice(), dry_run, &to, &into) {
        return Ok(Asked::Restore { file: file.into(), into: into.clone() });
    }
    if words.first() == Some(&"restore") {
        return Err("restore needs a file and --into with a new or empty folder".into());
    }
    if into.is_some() {
        return Err("--into belongs to restore".into());
    }
    match (words.as_slice(), dry_run, &to) {
        ([], ..) => Ok(Asked::Make { to, dry_run }),
        (["list"], false, _) => Ok(Asked::List { to }),
        (["verify", file], false, None) => Ok(Asked::Verify(file.into())),
        _ => Err("this is not a command of backup".into()),
    }
}

/// `kagentd backup ...`; the exit code.
pub fn main(args: &[String]) -> i32 {
    let asked = match parse(args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}\n{USAGE}");
            return WRONG_USE;
        }
    };
    let stopped = stop_on_signals();
    let stop = Stop(stopped);
    let paths = Paths::resolve();
    match asked {
        Asked::Make { to, dry_run: true } => dry_run(&paths, to),
        Asked::Make { to, .. } => match make(&paths, to.unwrap_or_else(|| folder::default_dir(&paths)), Utc::now(), &stop) {
            Ok(made) => {
                print!("{}", report::made(&made));
                if made.manifest.lists.unreadable.is_empty() { GOOD } else { NOT_ALL }
            }
            Err(e) => {
                eprintln!("no backup was made: {e}");
                FAILED
            }
        },
        Asked::List { to } => list(&to.unwrap_or_else(|| folder::default_dir(&paths))),
        Asked::Restore { file, into } => match restore::restore(&paths, &file, &into, &stop) {
            Ok(done) => {
                print!("{}", report::restored(&done, &paths));
                GOOD
            }
            Err(e) => {
                eprintln!("nothing was restored: {}", report::plain(&e));
                FAILED
            }
        },
        Asked::Verify(file) => match check::verify(&file, &stop) {
            Ok(m) => {
                println!("good: {} files, made {} by KAgent {} ({})", m.files.len(), report::at(m.head.created_at), m.head.version, m.head.commit);
                GOOD
            }
            Err(why) => {
                eprintln!("not good: {}\n  {}", file.display(), why.iter().map(|w| report::plain(w)).collect::<Vec<_>>().join("\n  "));
                FAILED
            }
        },
    }
}

/// Ctrl+C or a TERM ends the work at the next step, which then cleans up; a second one ends the program.
fn stop_on_signals() -> &'static AtomicBool {
    static STOPPED: AtomicBool = AtomicBool::new(false);
    std::thread::spawn(|| {
        use tokio::signal::unix::{signal, SignalKind};
        let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
        rt.block_on(async {
            let (Ok(mut int), Ok(mut term)) = (signal(SignalKind::interrupt()), signal(SignalKind::terminate())) else { return };
            loop {
                tokio::select! { _ = int.recv() => {}, _ = term.recv() => {} }
                if STOPPED.swap(true, Ordering::Relaxed) {
                    std::process::exit(FAILED);
                }
            }
        });
    });
    &STOPPED
}

pub struct Made {
    pub file: PathBuf,
    pub bytes: u64,
    pub manifest: Manifest,
    /// What the check of the audit log's chain said.
    pub audit: Result<usize, String>,
    pub removed: Vec<PathBuf>,
    pub warnings: Vec<String>,
    pub same_disk: bool,
}

/// Make one backup in `dir`, check it, and tidy. An error leaves nothing behind.
fn make(paths: &Paths, dir: PathBuf, now: DateTime<Utc>, stop: &Stop) -> Result<Made, String> {
    if !paths.config.is_dir() && !paths.data.is_dir() {
        return Err(format!("KAgent has stored nothing here ({})", paths.data.display()));
    }
    let folder = Folder::open(&dir, paths)?;
    let found = collect::collect(paths);
    folder::room(&folder.dir, found.items.iter().map(|i| i.size).sum())?;
    // One name a second: a second run in the same one takes the next.
    let now = (0..5).map(|s| now + chrono::Duration::seconds(s)).find(|t| !folder.dir.join(tidy::name_of(*t)).exists()).ok_or("the folder has backups of these seconds already")?;
    let now = chrono::SubsecRound::trunc_subsecs(now, 0);
    let head = Head { format: FORMAT, version: env!("CARGO_PKG_VERSION").into(), commit: crate::build_info::COMMIT.into(), created_at: now, with_keys: false };
    let name = tidy::name_of(now);
    let work = folder.work()?;
    let partial = folder.partial(&name)?;
    let file = partial.file.try_clone().map_err(|e| e.to_string())?;
    let written = write::write(file, &head, found, &work.path, stop).map_err(|e| e.to_string())?;
    let read = check::verify(&partial.path, stop).map_err(|why| format!("the file was read back and is not good: {}", why.join("; ")))?;
    if read != written {
        return Err("the file was read back and its list is not the one that was written".into());
    }
    let audit = check::audit_chain(&partial.path, &work.path);
    let file = partial.finish(&folder, &name)?;
    drop(work);
    let (removed, warnings) = tidy::tidy(&folder.dir, &file);
    let bytes = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
    Ok(Made { bytes, manifest: written, audit, removed, warnings, same_disk: folder.same_disk(paths), file })
}

fn dry_run(paths: &Paths, to: Option<PathBuf>) -> i32 {
    let dir = to.unwrap_or_else(|| folder::default_dir(paths));
    if let Err(e) = folder::allowed(&dir, paths) {
        eprintln!("{e}");
        return FAILED;
    }
    print!("{}", report::would(&collect::collect(paths), &dir));
    GOOD
}

fn list(dir: &Path) -> i32 {
    match tidy::backups(dir) {
        Ok(all) if all.is_empty() => println!("no backups in {}", dir.display()),
        Ok(all) => {
            for (_, p) in all {
                let size = report::size(std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0));
                match check::head(&p) {
                    Ok(h) => println!("{}  {size:>9}  KAgent {} ({})  {}", report::at(h.created_at), h.version, h.commit, p.display()),
                    Err(e) => println!("not usable  {size:>9}  {}: {e}", p.display()),
                }
            }
            println!("The time and the version are read from each file. To check a whole one: kagentd backup verify FILE");
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => println!("no backups in {}", dir.display()),
        Err(e) => {
            eprintln!("{}: {e}", dir.display());
            return FAILED;
        }
    }
    GOOD
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_live;
#[cfg(test)]
mod tests_restore;
